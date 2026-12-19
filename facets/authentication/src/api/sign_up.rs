//! Creating one's own account, joining with an invitation, deciding about requests, and deleting one's account.
//! The rules are in `aether_core::sign_up`.

use std::net::SocketAddr;

use aether_core::access::visitor::record_id_string;
use aether_core::access::{api_token, ip::client_ip, recent_mfa};
use aether_core::delete_account::{self, DeleteError};
use aether_core::sign_up::{self, Invited, SignUpError, Step};
use aether_core::start_ways;
use aether_core::state::AppState;
use axum::{
    Extension, Json,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::json;
use surrealdb::types::RecordId;

use super::magic_link::signed_in;
use crate::authz::AuthSession;

/// Invitation codes one person may try a minute, on the web and in the app together.
const JOIN_TRIES: u32 = 10;

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn refused(error: SignUpError) -> Response {
    let (status, message) = error.http();
    failure(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), &message)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartBody {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    invitation: Option<String>,
}

/// `POST /sign-up`: `{ "next": "code", "token" }`, `{ "next": "waiting" }` or `{ "next": "sign_in" }`.
pub async fn start(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<StartBody>,
) -> Response {
    let trusted = state.config.server.as_ref().map(|s| s.trusted_proxies.as_slice()).unwrap_or_default();
    let from = client_ip(&headers, peer.map(|Extension(ConnectInfo(address))| address.ip()), trusted);
    let request = sign_up::Request {
        name: &body.name,
        email: &body.email,
        password: &body.password,
        invitation: body.invitation.as_deref(),
        from,
    };
    match sign_up::start(&state, request).await {
        Ok(Step::Code { token }) => Json(json!({ "next": "code", "token": token })).into_response(),
        Ok(Step::Waiting) => Json(json!({ "next": "waiting" })).into_response(),
        Ok(Step::Ready) => Json(json!({ "next": "sign_in" })).into_response(),
        Err(error) => refused(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmBody {
    token: String,
    code: String,
}

/// `POST /sign-up/confirm`: the emailed code. Signs the person in, or says that an administrator decides.
pub async fn confirm(State(state): State<AppState>, jar: CookieJar, headers: HeaderMap, Json(body): Json<ConfirmBody>) -> Response {
    let account = match sign_up::confirm(&state, &body.token, &body.code).await {
        Ok(Some(account)) => account,
        Ok(None) => return Json(json!({ "next": "waiting" })).into_response(),
        Err(error) => return refused(error),
    };
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return refused(error.into()),
    };
    let user = RecordId::new("users", account.user_id.strip_prefix("users:").unwrap_or(&account.user_id));
    signed_in(&state, &core, jar, &headers, user, account.org_db, "sign_up", json!({ "next": "done" })).await.into_response()
}

/// `GET /start`: what a signed-in person can add: the cards and the invitations sent to their address.
pub async fn choices(State(state): State<AppState>, AuthSession(session): AuthSession) -> Response {
    let ways = start_ways::offered(&state, &sign_up::rules(&state).await).await;
    match sign_up::my_invitations(&state, &record_id_string(&session.user.id)).await {
        Ok(invitations) => Json(json!({ "ways": start_ways::cards(&ways), "invitations": invitations })).into_response(),
        Err(error) => refused(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinBody {
    Code(String),
    Invitation(String),
}

/// `POST /start/join` with `{ "code" }` or `{ "invitation" }` (one of those `GET /start` listed).
pub async fn join(State(state): State<AppState>, AuthSession(session): AuthSession, Json(body): Json<JoinBody>) -> Response {
    let user = record_id_string(&session.user.id);
    if !api_token::allow(&format!("join:{user}"), JOIN_TRIES) {
        return failure(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Wait a minute.");
    }
    let invited = match &body {
        JoinBody::Code(code) => Invited::Code(code),
        JoinBody::Invitation(id) => Invited::Listed(id),
    };
    match sign_up::join(&state, &user, invited).await {
        Ok(org) => Json(json!({ "organization": org })).into_response(),
        Err(error) => refused(error),
    }
}

// ---- For administrators ----

async fn decider(state: &AppState, session: &aether_orm::ValidSession) -> Result<(), Response> {
    match sign_up::decides(state, &session.user.id, session.user.is_super_user).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(failure(StatusCode::FORBIDDEN, "Only whoever sets sign-up may do that.")),
        Err(error) => Err(refused(error)),
    }
}

/// `GET /sign-up/requests`: the settings as stored, who waits for an answer, and whether this server can send email.
pub async fn requests(State(state): State<AppState>, AuthSession(session): AuthSession) -> Response {
    if let Err(response) = decider(&state, &session).await {
        return response;
    }
    let org = sign_up::sole_org(&state).unwrap_or_default();
    let email = aether_core::messaging::check_configured(&state, &org, "email").await.is_ok();
    let settings = match sign_up::stored(&state).await {
        Ok(settings) => settings,
        Err(error) => return refused(error.into()),
    };
    let apps = match start_ways::apps(&state).await {
        Ok(apps) => apps,
        Err(error) => return refused(error),
    };
    match sign_up::waiting(&state).await {
        Ok(requests) => Json(json!({
            "settings": settings,
            "requests": requests,
            "email_works": email,
            "apps": apps,
            "many_organizations": org.is_empty(),
        }))
        .into_response(),
        Err(error) => refused(error),
    }
}

#[derive(Debug, Deserialize)]
pub struct DecisionBody {
    accept: bool,
}

pub async fn decide(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<DecisionBody>,
) -> Response {
    if let Err(response) = decider(&state, &session).await {
        return response;
    }
    if let Err(response) = recent_mfa::check(&state, &headers, false).await {
        return response;
    }
    match sign_up::decide(&state, &id, body.accept).await {
        Ok(()) => {
            let verb = if body.accept { "accepted" } else { "declined" };
            log::info!("sign-up: {} {verb} request {id}", record_id_string(&session.user.id));
            Json(json!({ "ok": true })).into_response()
        }
        Err(error) => refused(error),
    }
}

// ---- Invitations, for whoever manages an organization's members ----

async fn member_manager(state: &AppState, session: &aether_orm::ValidSession, org: &str) -> Result<String, Response> {
    let user = record_id_string(&session.user.id);
    let permission = aether_core::roles::permission::MEMBERS_MANAGE;
    match aether_core::org_admin::has_permission(state.databases(), org, &user, permission).await {
        Ok(true) => Ok(user),
        Ok(false) => Err(failure(StatusCode::FORBIDDEN, "You cannot manage users in this organization.")),
        Err(error) => Err(refused(error.into())),
    }
}

pub async fn invitations(State(state): State<AppState>, AuthSession(session): AuthSession, Path(org): Path<String>) -> Response {
    if let Err(response) = member_manager(&state, &session, &org).await {
        return response;
    }
    let on = sign_up::rules(&state).await.join;
    match sign_up::invitations(&state, &org).await {
        Ok(list) => Json(json!({ "enabled": on, "invitations": list })).into_response(),
        Err(error) => refused(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InviteBody {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    role: Option<String>,
}

pub async fn invite(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<InviteBody>,
) -> Response {
    let user = match member_manager(&state, &session, &org).await {
        Ok(user) => user,
        Err(response) => return response,
    };
    // The same question as giving a member a role.
    if let Err(response) = recent_mfa::check(&state, &headers, false).await {
        return response;
    }
    match sign_up::invite(&state, &org, &user, body.email.as_deref(), body.role.as_deref()).await {
        Ok(made) => Json(json!({
            "code": made.code,
            "url": made.url,
            "email_sent": made.mail.as_ref().is_some_and(|m| m.email_sent),
            "email_error": made.mail.and_then(|m| m.email_error),
        }))
        .into_response(),
        Err(error) => refused(error),
    }
}

pub async fn revoke_invitation(State(state): State<AppState>, AuthSession(session): AuthSession, Path((org, id)): Path<(String, String)>) -> Response {
    if let Err(response) = member_manager(&state, &session, &org).await {
        return response;
    }
    match sign_up::revoke(&state, &org, &id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => refused(error),
    }
}

// ---- Leaving ----

#[derive(Debug, Deserialize)]
pub struct DeleteBody {
    #[serde(default)]
    password: String,
}

/// `POST /me/delete`: asks for the password (people who only sign in elsewhere have none) and a recent second factor.
pub async fn delete_me(State(state): State<AppState>, AuthSession(session): AuthSession, headers: HeaderMap, Json(body): Json<DeleteBody>) -> Response {
    let user = record_id_string(&session.user.id);
    if !api_token::allow(&format!("delete-account:{user}"), 5) {
        return failure(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Wait a minute.");
    }
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return refused(error.into()),
    };
    // Read here: a cached session may be older than the password.
    let stored = core
        .query("SELECT VALUE hashed_password FROM $user;")
        .bind(("user", session.user.id.clone()))
        .await
        .and_then(|response| response.check())
        .and_then(|mut response| response.take::<Vec<Option<String>>>(0));
    let stored = match stored {
        Ok(rows) => rows.into_iter().flatten().next(),
        Err(error) => return refused(error.into()),
    };
    if let Some(hashed) = stored
        && !aether_orm::verify_password(&body.password, &hashed).unwrap_or(false)
    {
        return failure(StatusCode::FORBIDDEN, "That password is not right.");
    }
    if let Err(response) = recent_mfa::check(&state, &headers, false).await {
        return response;
    }
    // The open sessions are dropped from the cache while the database still lists them.
    if let Err(error) = aether_core::session_cache::forget_user(&state.cache, &core, &user).await {
        return refused(error.into());
    }
    match delete_account::delete_account(&state, &session.user.id).await {
        Ok(()) => {}
        Err(DeleteError::Failed(error)) => {
            log::error!("deleting {user}: {error}");
            return failure(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Your account was not deleted.");
        }
        Err(error) => return failure(StatusCode::CONFLICT, &error.to_string()),
    }
    // The account is gone for its owner either way; what is left is for an administrator to finish.
    if let Err(error) = delete_account::leave_everywhere(&state, &session.user.id).await {
        log::error!("{user} deleted their account, but not everything about them was removed: {error}");
    }
    log::info!("{user} deleted their account");
    Json(json!({ "ok": true })).into_response()
}
