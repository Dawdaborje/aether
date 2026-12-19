//! Who is trusted with the whole server: list, add, remove (`/api/ui/super-users`). Only for super users, and a change
//! asks for their second factor again, also from someone who never set one up.

use std::net::SocketAddr;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{delete, get},
};
use serde::Deserialize;
use serde_json::json;

use aether_core::access::{audit::record_plugin_call, identity::identify, recent_mfa};
use aether_core::application::settings_api::require_superuser;
use aether_core::session_cache;
use aether_core::state::AppState;
use aether_core::super_users::{self, SuperUserError};

const HISTORY: u32 = 50;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/super-users", get(list).post(add))
        .route("/api/ui/super-users/{user_id}", delete(remove))
}

#[derive(Debug, Deserialize)]
struct AddBody {
    /// Username or email of an account that exists.
    login: String,
}

async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match require_superuser(&state, &headers).await {
        Ok(_) => listed(&state).await,
        Err(refusal) => refusal.into_response(),
    }
}

async fn add(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<AddBody>,
) -> Response {
    let by = match allowed(&state, &headers).await {
        Ok(by) => by,
        Err(refusal) => return refusal,
    };
    match super_users::find(state.databases(), body.login.trim()).await {
        Ok(user_id) => change(&state, peer, &headers, &uri, &by, &user_id, true).await,
        Err(error) => refused(error),
    }
}

async fn remove(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(user_id): Path<String>,
) -> Response {
    match allowed(&state, &headers).await {
        Ok(by) => change(&state, peer, &headers, &uri, &by, &user_id, false).await,
        Err(refusal) => refusal,
    }
}

/// A super user who gave their second factor just now. Returns their user id.
async fn allowed(state: &AppState, headers: &HeaderMap) -> Result<String, Response> {
    let by = require_superuser(state, headers).await.map_err(IntoResponse::into_response)?;
    recent_mfa::check(state, headers, true).await?;
    Ok(by)
}

async fn change(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: &HeaderMap,
    uri: &Uri,
    by: &str,
    user_id: &str,
    on: bool,
) -> Response {
    // Before the change: it may be the caller who stops being a super user.
    let identity = identify(state, headers, peer.map(|Extension(ConnectInfo(address))| address.ip()), uri).await;
    match super_users::set(state.databases(), user_id, on, Some(by)).await {
        Ok(false) => return listed(state).await,
        Ok(true) => {}
        Err(error) => return refused(error),
    }
    let forgotten = match state.core().await {
        Ok(core) => session_cache::forget_user(&state.cache, &core, user_id).await,
        Err(error) => Err(error),
    };
    if let Err(error) = forgotten {
        log::error!("super user `{user_id}` changed, but their open sessions keep the old rights up to five minutes: {error}");
    }
    // The platform keeps the history (`super_user_changes`); the organization they are in sees it in its audit log too.
    if let Ok(identity) = identity {
        let function = format!("super_user:{}:{user_id}", if on { "add" } else { "remove" });
        let written = match state.org(&identity.org_db).await {
            Ok(org) => record_plugin_call(&org, &identity.audit, "kernel", &function, 200).await.map_err(|e| e.to_string()),
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = written {
            log::error!("audit entry `{function}` in `{}`: {error}", identity.org_db);
        }
    }
    listed(state).await
}

async fn listed(state: &AppState) -> Response {
    let databases = state.databases();
    match tokio::try_join!(super_users::list(databases), super_users::history(databases, HISTORY)) {
        Ok((super_users, history)) => Json(json!({ "super_users": super_users, "history": history })).into_response(),
        Err(error) => refused(error),
    }
}

fn refused(error: SuperUserError) -> Response {
    let (status, message) = match &error {
        SuperUserError::NotFound(_) => (StatusCode::NOT_FOUND, error.to_string()),
        SuperUserError::Ambiguous(_) | SuperUserError::Last => (StatusCode::CONFLICT, error.to_string()),
        SuperUserError::Database(error) => {
            log::error!("super users: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
        }
    };
    (status, Json(json!({ "error": message }))).into_response()
}
