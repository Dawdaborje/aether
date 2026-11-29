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

use aether_core::export::job::{can_download, download_headers, find};
use aether_core::state::AppState;
use aether_storage::{MediaKey, StorageError};

use crate::ui_member::{database_error, failure, member};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/ui/exports/{job}", get(download))
}

async fn download(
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
    let now = chrono::Utc::now();
    // `member.user_id` and the job's `user` (the caller's `Actor::User` id) are both `table:key`.
    if !can_download(&row, &member.user_id, now) {
        return not_found();
    }
    let (plugin, key) = (row["plugin"].as_str().unwrap_or_default(), row["storage_key"].as_str().unwrap_or_default());
    let Ok(full) = MediaKey::parse(&format!("plugins/{plugin}/{key}")) else {
        return not_found();
    };
    let media = match state.org_media(&member.org_db) {
        Ok(media) => media,
        Err(error) => {
            log::error!("export download: storage in `{}`: {error}", member.org_db);
            return failure(StatusCode::SERVICE_UNAVAILABLE, "storage is unavailable");
        }
    };
    let bytes = match media.get(&full).await {
        Ok(bytes) => bytes,
        Err(StorageError::NotFound(_)) => return not_found(),
        Err(error) => {
            log::error!("export download: storage in `{}`: {error}", member.org_db);
            return failure(StatusCode::SERVICE_UNAVAILABLE, "storage is unavailable");
        }
    };
    let (content_type, filename) = download_headers(&row, now);
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")).unwrap_or(HeaderValue::from_static("attachment"));
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, HeaderValue::from_static("private, no-store")),
        ],
        bytes,
    )
        .into_response()
}
