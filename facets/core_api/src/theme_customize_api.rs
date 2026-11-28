//! Theme edits: an organization adjusts its active theme's tokens without forking the theme
//! plugin (docs/architecture/customization.md, "Theme edits").
//!
//! | Route | Does |
//! |---|---|
//! | `GET /api/ui/customize/theme` | the active theme's tokens, the draft, the published edit and its history |
//! | `PUT /api/ui/customize/theme/draft` | check and keep a draft (`{ "document": {…} }`) |
//! | `DELETE /api/ui/customize/theme/draft` | throw the draft away |
//! | `POST /api/ui/customize/theme/preview` | the theme as `GET /api/ui/theme` would answer it with `document` |
//! | `POST /api/ui/customize/theme/publish` | publish the draft as a new version (`{ "reason"? }`) |
//! | `POST /api/ui/customize/theme/revert` | publish an earlier version again; version 0 is the theme unedited |
//!
//! All need the kernel permission `ui.customize`. The edit belongs to the active theme (or the
//! built-in default, stored under `_builtin`); switching theme keeps each theme's edit. A
//! refused document answers 422 with `{ "errors": [{ "path", "message" }] }`.

use std::net::SocketAddr;

use aether_web::api::theme::default_theme;
use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use surrealdb::types::{SurrealValue, ToSql};

use aether_core::access::identity::{IdentityError, identify, with_retry_after};
use aether_core::org_admin::has_permission;
use aether_core::plugin_manager::theme_overrides::{self, BUILTIN_KEY, Problem};
use aether_core::roles::permission::UI_CUSTOMIZE;
use aether_core::state::{AppState, Db};

use crate::theme_api::{Override, org_session, organization_theme};

/// Versions listed by `GET /api/ui/customize/theme`.
const HISTORY: usize = 50;
/// Longest reason kept with a publish or revert.
const MAX_REASON: usize = 500;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/customize/theme", get(read))
        .route(
            "/api/ui/customize/theme/draft",
            put(save_draft).delete(discard_draft),
        )
        .route("/api/ui/customize/theme/preview", post(preview))
        .route("/api/ui/customize/theme/publish", post(publish))
        .route("/api/ui/customize/theme/revert", post(revert))
}

/// Who is editing and where.
struct Editor {
    org_db: String,
    user_id: String,
    request_id: String,
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn database_error(context: &str, error: impl std::fmt::Display) -> Response {
    log::error!("theme edit: {context}: {error}");
    failure(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

fn refused(problems: Vec<Problem>) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({ "errors": problems })),
    )
        .into_response()
}

/// The signed-in member of the request's organization, if they hold `ui.customize`.
async fn editor(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    uri: &Uri,
) -> Result<Editor, Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = match identify(state, headers, peer_ip, uri).await {
        Ok(identity) => identity,
        Err(error) => {
            if matches!(error, IdentityError::Database(_) | IdentityError::Audit(_)) {
                log::error!("theme edit identity: {error}");
            }
            let (status, message) = error.http();
            return Err(with_retry_after(failure(status, message)));
        }
    };
    let Some(session) = identity.session.as_ref().filter(|_| !identity.foreign_user) else {
        return Err(failure(StatusCode::UNAUTHORIZED, "not authenticated"));
    };
    let user_id = format!(
        "{}:{}",
        session.user.id.table.as_str(),
        session.user.id.key.to_sql()
    );
    let allowed = has_permission(
        &state.fresh_session(),
        &state.namespace,
        &identity.org_db,
        &user_id,
        session.user.is_super_user,
        UI_CUSTOMIZE,
    )
    .await;
    match allowed {
        Ok(true) => Ok(Editor {
            org_db: identity.org_db.clone(),
            user_id,
            request_id: identity.audit.request_id.clone(),
        }),
        Ok(false) => Err(failure(
            StatusCode::FORBIDDEN,
            "the ui.customize permission is required",
        )),
        Err(error) => Err(database_error("permission check", error)),
    }
}

/// The theme being edited: its key, label and tokens.
struct Base {
    key: String,
    label: String,
    tokens: Value,
    builtin: bool,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct ActiveRow {
    name: Option<String>,
    label: Option<String>,
    tokens: Option<Value>,
}

async fn base(org_db: &Db) -> Result<Base, Response> {
    let mut response = org_db
        .query(
            "SELECT active_theme.name AS name, active_theme.label AS label, \
                    active_theme.tokens AS tokens FROM ui_theme_config LIMIT 1;",
        )
        .await
        .and_then(|response| response.check())
        .map_err(|error| database_error("active theme", error))?;
    let rows: Vec<ActiveRow> = response
        .take(0)
        .map_err(|error| database_error("active theme", error))?;
    match rows.into_iter().next() {
        Some(ActiveRow {
            name: Some(name),
            label,
            tokens: Some(tokens),
        }) => Ok(Base {
            label: label.unwrap_or_else(|| name.clone()),
            key: name,
            tokens,
            builtin: false,
        }),
        _ => {
            let builtin = default_theme("organization");
            Ok(Base {
                key: BUILTIN_KEY.to_string(),
                label: builtin.label.clone(),
                tokens: json!(builtin.tokens),
                builtin: true,
            })
        }
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
struct OverrideRow {
    draft: Option<Value>,
    published: Option<Value>,
    version: Option<i64>,
    published_by: Option<String>,
    published_at: Option<String>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct VersionRow {
    version: i64,
    action: String,
    author: String,
    reason: Option<String>,
    date: Option<String>,
}

async fn current(org_db: &Db, key: &str) -> Result<Option<OverrideRow>, Response> {
    let mut response = org_db
        .query(
            "SELECT draft, published, version, published_by, <string> published_at AS published_at \
             FROM ui_theme_overrides WHERE theme = $theme LIMIT 1;",
        )
        .bind(("theme", key.to_string()))
        .await
        .and_then(|response| response.check())
        .map_err(|error| database_error("read edit", error))?;
    let rows: Vec<OverrideRow> = response
        .take(0)
        .map_err(|error| database_error("read edit", error))?;
    Ok(rows.into_iter().next())
}

async fn read(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let org_db = match org_session(state.databases(), &editor.org_db).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let base = match base(&org_db).await {
        Ok(base) => base,
        Err(response) => return response,
    };
    let row = match current(&org_db, &base.key).await {
        Ok(row) => row,
        Err(response) => return response,
    };
    let history = org_db
        .query(
            "SELECT version, action, author, reason, <string> date_created AS date \
             FROM ui_theme_override_versions WHERE theme = $theme ORDER BY version DESC LIMIT $limit;",
        )
        .bind(("theme", base.key.clone()))
        .bind(("limit", HISTORY as i64))
        .await
        .and_then(|response| response.check());
    let versions: Vec<VersionRow> = match history {
        Ok(mut response) => response.take(0).unwrap_or_default(),
        Err(error) => return database_error("history", error),
    };
    let (draft, published, version, published_by, published_at) = match row {
        Some(row) => (
            row.draft,
            row.published,
            row.version.unwrap_or(0),
            row.published_by,
            row.published_at,
        ),
        None => (None, None, 0, None, None),
    };
    Json(json!({
        "theme": base.key,
        "label": base.label,
        "builtin": base.builtin,
        "base": base.tokens,
        "groups": theme_overrides::GROUPS,
        "draft": draft,
        "published": published.unwrap_or_else(|| json!({})),
        "version": version,
        "published_by": published_by,
        "published_at": published_at,
        "versions": versions.into_iter().map(|row| json!({
            "version": row.version,
            "action": row.action,
            "author": row.author,
            "reason": row.reason,
            "date": row.date,
        })).collect::<Vec<_>>(),
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct DocumentBody {
    document: Value,
}

async fn save_draft(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<DocumentBody>,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let org_db = match org_session(state.databases(), &editor.org_db).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let base = match base(&org_db).await {
        Ok(base) => base,
        Err(response) => return response,
    };
    if let Err(problems) = theme_overrides::check(&body.document, &base.tokens) {
        return refused(problems);
    }
    let saved = org_db
        .query(
            "UPSERT type::record('ui_theme_overrides', $theme) \
             SET theme = $theme, draft = $draft, draft_by = $user;",
        )
        .bind(("theme", base.key.clone()))
        .bind(("draft", body.document))
        .bind(("user", editor.user_id.clone()))
        .await
        .and_then(|response| response.check());
    match saved {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(error) => database_error("save draft", error),
    }
}

async fn discard_draft(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let org_db = match org_session(state.databases(), &editor.org_db).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let base = match base(&org_db).await {
        Ok(base) => base,
        Err(response) => return response,
    };
    let cleared = org_db
        .query("UPDATE ui_theme_overrides SET draft = NONE, draft_by = NONE WHERE theme = $theme;")
        .bind(("theme", base.key))
        .await
        .and_then(|response| response.check());
    match cleared {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(error) => database_error("discard draft", error),
    }
}

async fn preview(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<DocumentBody>,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let org_db = match org_session(state.databases(), &editor.org_db).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let base = match base(&org_db).await {
        Ok(base) => base,
        Err(response) => return response,
    };
    if let Err(problems) = theme_overrides::check(&body.document, &base.tokens) {
        return refused(problems);
    }
    match organization_theme(
        &state,
        &editor.org_db,
        &editor.request_id,
        Override::Given(&body.document),
    )
    .await
    {
        Ok(Some(theme)) => Json(theme).into_response(),
        Ok(None) => Json(json!(default_theme("fallback"))).into_response(),
        Err(response) => response,
    }
}

#[derive(Debug, Default, Deserialize)]
struct PublishBody {
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RevertBody {
    version: i64,
    #[serde(default)]
    reason: Option<String>,
}

fn clean_reason(reason: Option<String>) -> Option<String> {
    reason
        .map(|text| text.trim().chars().take(MAX_REASON).collect::<String>())
        .filter(|text| !text.is_empty())
}

/// What a publish or revert writes.
struct Publication {
    document: Value,
    /// `publish`, `revert` or `reset`.
    action: &'static str,
    reason: Option<String>,
    /// Also drop the draft (a publish of it).
    clear_draft: bool,
}

/// Make the document the published edit of `base` as the next version, keep it in the history
/// and tell open pages to read the theme again.
async fn publish_document(
    state: &AppState,
    org_db: &Db,
    editor: &Editor,
    base: &Base,
    publication: Publication,
) -> Response {
    let Publication {
        document,
        action,
        reason,
        clear_draft,
    } = publication;
    let previous = match current(org_db, &base.key).await {
        Ok(row) => row.and_then(|row| row.version).unwrap_or(0),
        Err(response) => return response,
    };
    let version = previous + 1;
    let draft_clause = if clear_draft {
        ", draft = NONE, draft_by = NONE"
    } else {
        ""
    };
    let query = format!(
        "BEGIN TRANSACTION; \
         UPSERT type::record('ui_theme_overrides', $theme) SET theme = $theme, published = $document, \
             version = $version, published_by = $user, published_at = time::now(){draft_clause}; \
         CREATE ui_theme_override_versions SET theme = $theme, version = $version, document = $document, \
             action = $action, author = $user, reason = $reason; \
         COMMIT TRANSACTION;"
    );
    let written = org_db
        .query(query)
        .bind(("theme", base.key.clone()))
        .bind(("document", document))
        .bind(("version", version))
        .bind(("user", editor.user_id.clone()))
        .bind(("action", action.to_string()))
        .bind(("reason", reason.clone()))
        .await
        .and_then(|response| response.check());
    if let Err(error) = written {
        return database_error(action, error);
    }
    crate::plugins_changed(state, &editor.org_db);
    log::info!(
        "{} theme edit of `{}` in `{}`: {action} as version {version} by {}{}",
        editor.request_id,
        base.key,
        editor.org_db,
        editor.user_id,
        reason
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default()
    );
    Json(json!({ "ok": true, "version": version })).into_response()
}

async fn publish(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    body: Option<Json<PublishBody>>,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let body = body.map(|Json(body)| body).unwrap_or_default();
    let org_db = match org_session(state.databases(), &editor.org_db).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let base = match base(&org_db).await {
        Ok(base) => base,
        Err(response) => return response,
    };
    let Some(draft) = (match current(&org_db, &base.key).await {
        Ok(row) => row.and_then(|row| row.draft),
        Err(response) => return response,
    }) else {
        return failure(StatusCode::CONFLICT, "there is no draft to publish");
    };
    // Checked again: the theme may have changed since the draft was saved.
    if let Err(problems) = theme_overrides::check(&draft, &base.tokens) {
        return refused(problems);
    }
    let publication = Publication {
        document: draft,
        action: "publish",
        reason: clean_reason(body.reason),
        clear_draft: true,
    };
    publish_document(&state, &org_db, &editor, &base, publication).await
}

async fn revert(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<RevertBody>,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let org_db = match org_session(state.databases(), &editor.org_db).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let base = match base(&org_db).await {
        Ok(base) => base,
        Err(response) => return response,
    };
    let (document, action) = if body.version == 0 {
        (json!({}), "reset")
    } else {
        let found = org_db
            .query(
                "SELECT VALUE document FROM ui_theme_override_versions \
                 WHERE theme = $theme AND version = $version LIMIT 1;",
            )
            .bind(("theme", base.key.clone()))
            .bind(("version", body.version))
            .await
            .and_then(|response| response.check());
        let documents: Vec<Value> = match found {
            Ok(mut response) => response.take(0).unwrap_or_default(),
            Err(error) => return database_error("find version", error),
        };
        let Some(document) = documents.into_iter().next() else {
            return failure(StatusCode::NOT_FOUND, "no such version");
        };
        if let Err(problems) = theme_overrides::check(&document, &base.tokens) {
            return refused(problems);
        }
        (document, "revert")
    };
    let reason = clean_reason(body.reason)
        .or_else(|| (action == "revert").then(|| format!("back to version {}", body.version)));
    let publication = Publication {
        document,
        action,
        reason,
        clear_draft: false,
    };
    publish_document(&state, &org_db, &editor, &base, publication).await
}
