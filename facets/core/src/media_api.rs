//! Upload and download of the files that `image` and `file` fields hold.
//!
//! * `POST /api/media?name=<file name>`: the request body is the file's bytes. The server
//!   decides what the file is from its content, stores it in the organization's media
//!   storage under an unguessable key, and answers with the object a record keeps
//!   (`{ key, name, mime, size, sha256 }`; see `data_model::media`). A picture is first
//!   decoded, shrunk and stripped of its metadata (`media_image`), and a small copy is
//!   kept beside it.
//! * `GET /api/media/{*key}?name=<file name>`: the bytes back, to a signed-in member.
//!   `?thumb=1` asks for the small copy of a picture.
//! * `GET /api/media-text/{*key}?name=&language=&pages=`: the text the document parser finds in a file
//!   (`{ text, total_pages, pages: [{ page, text }], ocr_used, truncated, warnings, cached }`), for the
//!   viewer's "Extracted text". Same limits and the same kept results as `ocr::parse`; see `docs/architecture/ocr.md`.
//!
//! Only members of the organization may upload or read, and a key only ever resolves
//! inside the caller's own organization (the backend is prefixed per organization).
//! Reading is by key: an object's 128-bit random name is its capability, the same model a
//! record's own id gives a page. Files are never served as something a browser would run:
//! the type comes from the bytes, `nosniff` and a sandboxing CSP go with every response,
//! and anything that is not a picture is a download.

use std::net::SocketAddr;

use aether_storage::{MediaKey, StorageError};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use bytes::Bytes;
use rand::RngExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::access::audit::Actor;
use crate::access::identity::{Identity, IdentityError, identify, with_retry_after};
use crate::data_model::media::{self, MAX_MEDIA_BYTES};
use crate::media_cleanup::THUMB_SUFFIX;
use crate::media_image;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/media", post(upload))
        .route("/api/media/{*key}", get(download))
        .route("/api/media-text/{*key}", get(extracted_text))
}

#[derive(Debug, Deserialize)]
struct NameQuery {
    #[serde(default)]
    name: Option<String>,
    /// `1` for a picture's small copy.
    #[serde(default)]
    thumb: Option<String>,
    /// A plugin that guards its files (`[media_guard]`): the file is guarded from the upload on, readable only by
    /// the uploader until the plugin registers it.
    #[serde(default)]
    guard: Option<String>,
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// The organization database of a signed-in member, or the response that refuses.
async fn member_org(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<String, Response> {
    member_identity(state, peer, headers, uri).await.map(|identity| identity.org_db)
}

/// Who is asking: a signed-in member of the organization, or the response that refuses.
async fn member_identity(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<Identity, Response> {
    let identity = caller_identity(state, peer, headers, uri).await?;
    require_member(&identity)?;
    Ok(identity)
}

/// Whoever is asking, member or visitor, or the response that refuses.
async fn caller_identity(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<Identity, Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    identify(state, headers, peer_ip, uri).await.map_err(|error| {
        if matches!(error, IdentityError::Database(_) | IdentityError::Audit(_)) {
            log::error!("media identity: {error}");
        }
        let (status, message) = error.http();
        with_retry_after(failure(status, message))
    })
}

fn require_member(identity: &Identity) -> Result<(), Response> {
    if identity.session.is_none() {
        return Err(failure(StatusCode::UNAUTHORIZED, "not authenticated"));
    }
    if identity.foreign_user {
        return Err(failure(
            StatusCode::FORBIDDEN,
            "not a member of this organization",
        ));
    }
    Ok(())
}

/// A file a plugin guards (`media::protect`) is served only when that plugin's `[media_guard]` function allows the
/// person asking. Files nobody guards stay open to every member, as ever. A guarded file whose plugin is gone or
/// switched off is not served.
async fn check_guard(state: &AppState, identity: &mut Identity, key: &str) -> Result<(), Response> {
    let base = key.strip_suffix(THUMB_SUFFIX).unwrap_or(key);
    let org = state.org(&identity.org_db).await.map_err(|error| {
        log::error!("media guard org: {error}");
        failure(StatusCode::INTERNAL_SERVER_ERROR, "storage is unavailable")
    })?;
    let guarded = crate::kernel::host::media_guard::guard_row(&org, base).await.map_err(|error| {
        log::error!("media guard lookup: {error}");
        failure(StatusCode::INTERNAL_SERVER_ERROR, "storage is unavailable")
    })?;
    let Some((plugin, pending_for)) = guarded else { return Ok(()) };
    // Uploaded for a plugin that has not registered it yet: the uploader may read it, nobody else.
    if let (Some(uploader), Some(me)) = (&pending_for, identity.actor.id())
        && uploader == me
    {
        return Ok(());
    }
    let refuse = || failure(StatusCode::FORBIDDEN, "you cannot read this file");
    let installed = crate::plugin_manager::installed::list_cached(&state.cache, &identity.org_db, &org)
        .await
        .map_err(|_| refuse())?;
    let Some(row) = installed.into_iter().find(|row| row.plugin_name == plugin && row.is_enabled) else {
        return Err(refuse());
    };
    let core = state.core().await.map_err(|_| refuse())?;
    let loaded = state.plugin_runtime.ensure_loaded(&core, &plugin, &row.version).await.map_err(|_| refuse())?;
    let Some(guard) = loaded.manifest.media_guard.clone() else { return Err(refuse()) };
    match crate::plugin_manager::api::run_as_caller(state, identity, &plugin, &guard.function, json!({ "key": base })).await {
        Ok(answer) if answer.get("allow").and_then(Value::as_bool) == Some(true) => Ok(()),
        _ => Err(refuse()),
    }
}

/// The plugin named by `?guard=`: installed here, switched on, and declaring a `[media_guard]`. For a visitor
/// (`visitor`), the plugin must also list `media::protect` in `public_capabilities`: that is how a public form opts in to
/// taking files from people without an account.
async fn guard_plugin(state: &AppState, identity: &Identity, plugin: &str, visitor: bool) -> Result<String, Response> {
    let refuse = || failure(StatusCode::BAD_REQUEST, "that plugin does not guard files");
    let org = state.org(&identity.org_db).await.map_err(|_| failure(StatusCode::INTERNAL_SERVER_ERROR, "storage is unavailable"))?;
    let installed = crate::plugin_manager::installed::list_cached(&state.cache, &identity.org_db, &org).await.map_err(|_| refuse())?;
    let Some(row) = installed.into_iter().find(|row| row.plugin_name == plugin && row.is_enabled) else {
        return Err(refuse());
    };
    let core = state.core().await.map_err(|_| refuse())?;
    let loaded = state.plugin_runtime.ensure_loaded(&core, plugin, &row.version).await.map_err(|_| refuse())?;
    if loaded.manifest.media_guard.is_none() {
        return Err(refuse());
    }
    let manifest = &loaded.manifest.plugin;
    let protect = "media::protect".to_string();
    if visitor && !(manifest.public_capabilities.contains(&protect) && manifest.capabilities.contains(&protect)) {
        return Err(failure(StatusCode::UNAUTHORIZED, "not authenticated"));
    }
    Ok(plugin.to_string())
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

async fn upload(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Query(query): Query<NameQuery>,
    body: Bytes,
) -> Response {
    let identity = match caller_identity(&state, peer, &headers, &uri).await {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    // A visitor (a public page, with its `aether_visitor` cookie) may upload only for a plugin that takes public files;
    // the file is then readable by that visitor alone until the plugin registers it.
    let visitor = matches!(identity.actor, Actor::Visitor(_)) && require_member(&identity).is_err();
    if !visitor && let Err(response) = require_member(&identity) {
        return response;
    }
    let org = identity.org_db.clone();
    let guard = match query.guard.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
        Some(plugin) => match guard_plugin(&state, &identity, plugin, visitor).await {
            Ok(plugin) => Some(plugin),
            Err(response) => return response,
        },
        None if visitor => return failure(StatusCode::UNAUTHORIZED, "not authenticated"),
        None => None,
    };
    if body.is_empty() {
        return failure(StatusCode::BAD_REQUEST, "the file is empty");
    }
    if body.len() > MAX_MEDIA_BYTES {
        return failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            &format!(
                "a file may be at most {} MB",
                MAX_MEDIA_BYTES / (1024 * 1024)
            ),
        );
    }
    let Some(kind) = media::sniff(&body) else {
        return failure(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "that kind of file is not allowed (pictures, PDF, Office documents, zip and plain text are)",
        );
    };

    // A picture is decoded, shrunk and rewritten without its metadata; the decoding is
    // the slow part, so it runs off the request's thread.
    let (body, kind, thumbnail) = if kind.is_image() {
        let source = body.clone();
        let done = tokio::task::spawn_blocking(move || media_image::process(&source, kind)).await;
        match done {
            Ok(Ok(done)) => (Bytes::from(done.bytes), done.kind, Some(done.thumbnail)),
            Ok(Err(reason)) => return failure(StatusCode::UNSUPPORTED_MEDIA_TYPE, &reason),
            Err(error) => {
                log::error!("media image task: {error}");
                return failure(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "could not read the picture",
                );
            }
        }
    } else {
        (body, kind, None)
    };

    let mut random = [0u8; 16];
    rand::rng().fill(&mut random);
    let now = chrono::Utc::now();
    let key = media::new_key(
        chrono::Datelike::year(&now),
        chrono::Datelike::month(&now),
        random,
        kind,
    );
    let name = media::clean_name(query.name.as_deref().unwrap_or("file"));
    let size = body.len();
    let sha256 = sha256_hex(&body);

    let backend = match state.org_media(&org) {
        Ok(backend) => backend,
        Err(error) => {
            log::error!("media backend for `{org}`: {error}");
            return failure(StatusCode::INTERNAL_SERVER_ERROR, "storage is unavailable");
        }
    };
    let media_key = match MediaKey::parse(&key) {
        Ok(key) => key,
        Err(error) => {
            log::error!("media key `{key}`: {error}");
            return failure(StatusCode::INTERNAL_SERVER_ERROR, "could not name the file");
        }
    };
    if let Err(error) = backend.put(&media_key, body).await {
        log::error!("media upload in `{org}`: {error}");
        return failure(StatusCode::INTERNAL_SERVER_ERROR, "storage is unavailable");
    }
    if let Some(thumbnail) = thumbnail {
        // The small copy is a convenience: without it the picture is shown at full size.
        match MediaKey::parse(&format!("{key}{THUMB_SUFFIX}")) {
            Ok(thumb_key) => {
                if let Err(error) = backend.put(&thumb_key, Bytes::from(thumbnail)).await {
                    log::warn!("media thumbnail in `{org}`: {error}");
                }
            }
            Err(error) => log::warn!("media thumbnail key `{key}`: {error}"),
        }
    }

    if let (Some(plugin), Some(uploader)) = (&guard, identity.actor.id()) {
        let guarded = match state.org(&org).await {
            Ok(db) => crate::kernel::host::media_guard::guard_pending(&db, &key, plugin, uploader).await.map_err(|e| e.to_string()),
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = guarded {
            log::error!("media guard at upload in `{org}`: {error}");
            let _ = backend.delete(&media_key).await;
            return failure(StatusCode::INTERNAL_SERVER_ERROR, "storage is unavailable");
        }
    }

    Json::<Value>(json!({
        "key": key,
        "name": name,
        "mime": kind.mime(),
        "size": size,
        "sha256": sha256,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct TextQuery {
    language: Option<String>,
    pages: Option<String>,
}

async fn extracted_text(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(key): Path<String>,
    Query(query): Query<TextQuery>,
) -> Response {
    let mut identity = match member_identity(&state, peer, &headers, &uri).await {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    let org = identity.org_db.clone();
    if !media::is_media_key(&key) || MediaKey::parse(&key).is_err() {
        return failure(StatusCode::NOT_FOUND, "not found");
    }
    if let Err(response) = check_guard(&state, &mut identity, &key).await {
        return response;
    }
    let mut options = aether_ocr::Options::default();
    if let Some(language) = query.language.filter(|l| !l.is_empty()) {
        options.language = language;
    }
    options.pages = query.pages.filter(|p| !p.is_empty());
    if let Err(message) = options.validate() {
        return failure(StatusCode::BAD_REQUEST, &message);
    }
    match crate::ocr_jobs::read_for_member(&state, &org, &key, &options).await {
        Ok(result) => {
            let pages: Vec<Value> = result["pages"]
                .as_array()
                .map(|list| list.iter().map(|p| json!({ "page": p["page"], "text": p["text"] })).collect())
                .unwrap_or_default();
            let mut body = result.clone();
            body["pages"] = Value::Array(pages);
            Json(body).into_response()
        }
        Err((status, message)) => failure(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY), &message),
    }
}

async fn download(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(key): Path<String>,
    Query(query): Query<NameQuery>,
) -> Response {
    let mut identity = match member_identity(&state, peer, &headers, &uri).await {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    let org = identity.org_db.clone();
    if !media::is_media_key(&key) {
        return failure(StatusCode::NOT_FOUND, "not found");
    }
    let Ok(media_key) = MediaKey::parse(&key) else {
        return failure(StatusCode::NOT_FOUND, "not found");
    };
    if let Err(response) = check_guard(&state, &mut identity, &key).await {
        return response;
    }
    let backend = match state.org_media(&org) {
        Ok(backend) => backend,
        Err(error) => {
            log::error!("media backend for `{org}`: {error}");
            return failure(StatusCode::INTERNAL_SERVER_ERROR, "storage is unavailable");
        }
    };
    // The small copy when asked for and there is one; the picture itself otherwise (files
    // made before thumbnails existed have none).
    let small = if query.thumb.as_deref() == Some("1") {
        match MediaKey::parse(&format!("{key}{THUMB_SUFFIX}")) {
            Ok(thumb_key) => backend.get(&thumb_key).await.ok(),
            Err(_) => None,
        }
    } else {
        None
    };
    let bytes = match small {
        Some(bytes) => bytes,
        None => match backend.get(&media_key).await {
            Ok(bytes) => bytes,
            Err(StorageError::NotFound(_)) => return failure(StatusCode::NOT_FOUND, "not found"),
            Err(error) => {
                log::error!("media download in `{org}`: {error}");
                return failure(StatusCode::INTERNAL_SERVER_ERROR, "storage is unavailable");
            }
        },
    };
    // The type is what the bytes are, whatever was claimed at upload.
    let Some(kind) = media::sniff(&bytes) else {
        return failure(StatusCode::NOT_FOUND, "not found");
    };
    let disposition = if kind.is_image() {
        "inline".to_string()
    } else {
        let name = media::clean_name(query.name.as_deref().unwrap_or("file"));
        format!("attachment; filename=\"{name}\"")
    };

    let mut response = Response::new(Body::from(bytes));
    let out = response.headers_mut();
    out.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind.mime()));
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        out.insert(header::CONTENT_DISPOSITION, value);
    }
    out.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    out.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; img-src 'self'; sandbox"),
    );
    // The key is never reused for different bytes.
    out.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_like_sha256() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
