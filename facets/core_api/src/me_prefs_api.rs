//! A person's own interface choices in an organization (folded sidebar, pinned pages, open
//! tabs, list columns), kept on the server so they follow the person to another device.
//!
//! | Route | Does |
//! |---|---|
//! | `GET /api/ui/me/prefs` | every key the person set: `{ "prefs": { key: value } }` |
//! | `PUT /api/ui/me/prefs/{key}` | `{ "value": … }` sets one; `null` removes it |
//!
//! Stored in the organization's `user_ui_prefs`. Organization-wide interface settings are a
//! different thing (`/api/ui/prefs`, `ui_prefs_api`).

use std::net::SocketAddr;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, put},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use surrealdb::types::SurrealValue;

use aether_core::state::AppState;

use crate::ui_member::{database_error, failure, member};

/// Most keys one person may keep in an organization.
pub const MAX_KEYS: i64 = 200;
/// Largest value, as JSON text.
pub const MAX_VALUE_BYTES: usize = 16 * 1024;
const MAX_KEY: usize = 100;
/// Keys the kernel uses for itself (see `views_api`); the web app cannot set them.
const RESERVED_PREFIX: &str = "views.imported.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/me/prefs", get(read_all))
        .route("/api/ui/me/prefs/{key}", put(write))
}

/// Letters, digits and `. _ - : /`, at most 100 characters.
fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '/'))
}

#[derive(Debug, Deserialize, SurrealValue)]
struct PrefRow {
    key: String,
    value: Option<Value>,
}

async fn read_all(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    let org = match state.org(&member.org_db).await {
        Ok(org) => org,
        Err(error) => return database_error("prefs: organization", error),
    };
    let read = org
        .query("SELECT key, value FROM user_ui_prefs WHERE user_id = $user;")
        .bind(("user", member.user_id.clone()))
        .await
        .and_then(|response| response.check());
    let rows: Vec<PrefRow> = match read {
        Ok(mut response) => match response.take(0) {
            Ok(rows) => rows,
            Err(error) => return database_error("prefs: read", error),
        },
        Err(error) => return database_error("prefs: read", error),
    };
    let prefs: Map<String, Value> = rows
        .into_iter()
        .filter(|row| !row.key.starts_with(RESERVED_PREFIX))
        .map(|row| (row.key, row.value.unwrap_or(Value::Null)))
        .collect();
    Json(json!({ "prefs": prefs })).into_response()
}

#[derive(Debug, Deserialize)]
struct WriteBody {
    #[serde(default)]
    value: Value,
}

async fn write(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(key): Path<String>,
    Json(body): Json<WriteBody>,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    if !is_key(&key) || key.starts_with(RESERVED_PREFIX) {
        return failure(StatusCode::BAD_REQUEST, "not a preference key");
    }
    let size = serde_json::to_string(&body.value).map(|text| text.len()).unwrap_or(usize::MAX);
    if size > MAX_VALUE_BYTES {
        return failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            &format!("a preference is at most {} KB", MAX_VALUE_BYTES / 1024),
        );
    }
    let org = match state.org(&member.org_db).await {
        Ok(org) => org,
        Err(error) => return database_error("prefs: organization", error),
    };
    if body.value.is_null() {
        return match org
            .query("DELETE user_ui_prefs WHERE user_id = $user AND key = $key;")
            .bind(("user", member.user_id.clone()))
            .bind(("key", key))
            .await
            .and_then(|response| response.check())
        {
            Ok(_) => Json(json!({ "ok": true })).into_response(),
            Err(error) => database_error("prefs: delete", error),
        };
    }
    // One query: refuse a new key past the limit, otherwise update or create.
    let written = org
        .query(
            "LET $existing = (SELECT VALUE id FROM user_ui_prefs WHERE user_id = $user AND key = $key LIMIT 1); \
             LET $count = (SELECT VALUE count() FROM user_ui_prefs WHERE user_id = $user GROUP ALL)[0] ?? 0; \
             IF array::len($existing) > 0 { \
                 UPDATE $existing[0] SET value = $value; RETURN 'ok'; \
             } ELSE IF $count >= $max { \
                 RETURN 'full'; \
             } ELSE { \
                 CREATE user_ui_prefs SET user_id = $user, key = $key, value = $value; RETURN 'ok'; \
             };",
        )
        .bind(("user", member.user_id.clone()))
        .bind(("key", key))
        .bind(("value", body.value))
        .bind(("max", MAX_KEYS))
        .await
        .and_then(|response| response.check());
    match written {
        Ok(mut response) => {
            let outcome: Option<String> = response.take(2).unwrap_or(None);
            if outcome.as_deref() == Some("full") {
                failure(StatusCode::CONFLICT, &format!("at most {MAX_KEYS} preferences"))
            } else {
                Json(json!({ "ok": true })).into_response()
            }
        }
        Err(error) => database_error("prefs: write", error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_short_plain_names() {
        for good in ["sidebar.collapsed", "list.columns:crm.deal", "pinned/apps"] {
            assert!(is_key(good), "{good}");
        }
        for bad in ["", "a b", "a;b", "é", &"k".repeat(MAX_KEY + 1)] {
            assert!(!is_key(bad), "{bad}");
        }
    }
}
