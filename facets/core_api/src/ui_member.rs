//! The signed-in member a per-person UI request is for (saved views, preferences), and the
//! kernel permissions they hold there.

use std::net::SocketAddr;

use axum::{
    Extension, Json,
    extract::ConnectInfo,
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use serde_json::json;
use surrealdb::types::ToSql;

use aether_core::access::identity::{IdentityError, identify, with_retry_after};
use aether_core::org_admin::has_permission;
use aether_core::state::AppState;

/// A member of the request's organization.
pub struct Member {
    pub org_db: String,
    /// `user:…`, the core user id.
    pub user_id: String,
    pub is_developer: bool,
    pub request_id: String,
}

pub fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

pub fn database_error(context: &str, error: impl std::fmt::Display) -> Response {
    log::error!("{context}: {error}");
    failure(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

/// The signed-in member of the organization the request is for, or the response to send.
pub async fn member(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    uri: &Uri,
) -> Result<Member, Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = match identify(state, headers, peer_ip, uri).await {
        Ok(identity) => identity,
        Err(error) => {
            if matches!(error, IdentityError::Database(_) | IdentityError::Audit(_)) {
                log::error!("ui member identity: {error}");
            }
            let (status, message) = error.http();
            return Err(with_retry_after(failure(status, message)));
        }
    };
    if identity.foreign_user {
        return Err(failure(StatusCode::FORBIDDEN, "not a member of this organization"));
    }
    let Some(session) = identity.session.as_ref() else {
        return Err(failure(StatusCode::UNAUTHORIZED, "not authenticated"));
    };
    Ok(Member {
        org_db: identity.org_db.clone(),
        user_id: format!(
            "{}:{}",
            session.user.id.table.as_str(),
            session.user.id.key.to_sql()
        ),
        is_developer: session.user.is_super_user,
        request_id: identity.audit.request_id.clone(),
    })
}

/// Whether `member` holds the kernel permission `permission` in their organization.
pub async fn holds(state: &AppState, member: &Member, permission: &str) -> Result<bool, Response> {
    has_permission(
        &state.fresh_session(),
        &state.namespace,
        &member.org_db,
        &member.user_id,
        member.is_developer,
        permission,
    )
    .await
    .map_err(|error| database_error("permission check", error))
}

/// The member's roles in their organization.
pub async fn roles(state: &AppState, member: &Member) -> Result<Vec<String>, Response> {
    let org = state
        .org(&member.org_db)
        .await
        .map_err(|error| database_error("roles: organization", error))?;
    aether_core::roles::roles_of_cached(&state.cache, &member.org_db, &org, &member.user_id)
        .await
        .map_err(|error| database_error("roles", error))
}
