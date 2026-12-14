//! `GET /api/ui/exports/{job}`: the file of a finished export, for the member who asked for it.
//!
//! The job is looked up in the signed-in member's own organization, so a job of another organization
//! is never found. Anyone else's job, an unknown one, one not written yet and an expired one all get
//! the same 404, so a job id tells nobody else anything.

use std::net::SocketAddr;

use axum::{
    Extension, Router,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};

use aether_core::access::recent_mfa::RecentFactor;
use aether_core::export::job::{can_download, download_headers, find};
use aether_core::state::AppState;
use aether_storage::{MediaKey, StorageError};
use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::ui_member::{database_error, failure, member};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/ui/exports/{job}", get(download))
}

async fn download(
    _recent: RecentFactor,
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(job): Path<String>,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    let not_found = || failure(StatusCode::NOT_FOUND, "not found");
    let db = match state.org(&member.org_db).await {
        Ok(db) => db,
        Err(error) => return database_error("export download", error),
    };
    let row = match find(&db, &job).await {
        Ok(Some(row)) => row,
        Ok(None) => return not_found(),
        Err(error) => return database_error("export download", error),
    };
    let Some((full, content_type, disposition)) = decide(&row, &member.user_id, chrono::Utc::now()) else {
        return not_found();
    };
    let media = match state.org_media(&member.org_db) {
        Ok(media) => media,
        Err(error) => {
            log::error!("export download: storage in `{}`: {error}", member.org_db);
            return failure(StatusCode::SERVICE_UNAVAILABLE, "storage is unavailable");
        }
    };
    // shortcut: whole-file get, stream when aether_storage gets a streaming get
    let bytes = match media.get(&full).await {
        Ok(bytes) => bytes,
        Err(StorageError::NotFound(_)) => return not_found(),
        Err(error) => {
            log::error!("export download: storage in `{}`: {error}", member.org_db);
            return failure(StatusCode::SERVICE_UNAVAILABLE, "storage is unavailable");
        }
    };
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (header::CONTENT_DISPOSITION, HeaderValue::from_str(&disposition).unwrap_or(HeaderValue::from_static("attachment"))),
            (header::CACHE_CONTROL, HeaderValue::from_static("private, no-store")),
        ],
        bytes,
    )
        .into_response()
}

/// What `user` gets for the job `row` at `now`: the file's key, `Content-Type` and
/// `Content-Disposition`, or `None` for the 404. `user` and the job's `user` (the caller's
/// `Actor::User` id) are both `table:key`.
fn decide(row: &Value, user: &str, now: DateTime<Utc>) -> Option<(MediaKey, &'static str, String)> {
    if !can_download(row, user, now) {
        return None;
    }
    let (plugin, key) = (row["plugin"].as_str().unwrap_or_default(), row["storage_key"].as_str().unwrap_or_default());
    let full = MediaKey::parse(&format!("plugins/{plugin}/{key}")).ok()?;
    let (content_type, filename) = download_headers(row, now);
    Some((full, content_type, format!("attachment; filename=\"{filename}\"")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn job(expires: DateTime<Utc>) -> Value {
        json!({
            "user": "users:u1", "plugin": "notes", "status": "done", "model": "invoice", "format": "csv",
            "storage_key": "exports/invoice-1.csv", "expires_at": expires.to_rfc3339(),
        })
    }

    #[test]
    fn only_the_owner_gets_the_file_before_it_expires() {
        let now = Utc::now();
        let (key, content_type, disposition) = decide(&job(now + chrono::Duration::hours(1)), "users:u1", now).expect("the owner gets it");
        assert_eq!(key.to_string(), "plugins/notes/exports/invoice-1.csv");
        assert_eq!(content_type, "text/csv; charset=utf-8");
        assert_eq!(disposition, format!("attachment; filename=\"invoice-{}.csv\"", now.format("%Y-%m-%d")));
        assert!(decide(&job(now + chrono::Duration::hours(1)), "users:u2", now).is_none(), "another member: 404");
        assert!(decide(&job(now - chrono::Duration::seconds(1)), "users:u1", now).is_none(), "expired: 404");
    }
}
