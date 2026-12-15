//! A person's second factor: set it up on the profile page, see its state, remove it. And [`require`], which the places that
//! hand out a login to the native app (the connect page, device-code approval) call to ask for a code when the
//! organization's policy `auth.mfa.policy` (`off`, `optional`, `required`) says so.
//! See `docs/architecture/auth_hardening.md`.
//!
//! shortcut: the web login itself does not ask for a factor (the proposal's `pending` sessions); only a login for the app
//! does. Add the session state in `create_session` when the web needs it too.

use std::net::SocketAddr;

use aether_core::access::audit::{Actor, record_plugin_call};
use aether_core::access::identity::{Identity, identify};
use aether_core::access::mfa::{self, Need, Refused};
use aether_core::access::nexus_store::unix_now;
use aether_core::access::recent_mfa;
use aether_core::application::settings::SettingsError;
use aether_core::state::AppState;
use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;

const ISSUER: &str = "Aether";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/auth/mfa/status", get(status))
        .route("/api/auth/mfa/enroll", post(enroll))
        .route("/api/auth/mfa/confirm", post(confirm))
        .route("/api/auth/mfa/remove", post(remove))
        .route("/api/auth/mfa/step-up", post(step_up))
        .route("/api/auth/mfa/forget-devices", post(forget_devices))
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn database(error: impl std::fmt::Display) -> Response {
    log::error!("mfa: {error}");
    failure(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

/// The signed-in person (a browser session, not a token) and their request context.
async fn person(state: &AppState, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: &HeaderMap, uri: &Uri) -> Result<(Identity, String), Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = identify(state, headers, peer_ip, uri).await.map_err(|error| {
        let (status, message) = error.http();
        failure(status, message)
    })?;
    match (&identity.actor, &identity.session) {
        (Actor::User(user), Some(_)) => {
            let user = user.clone();
            Ok((identity, user))
        }
        _ => Err(failure(StatusCode::UNAUTHORIZED, "sign in first")),
    }
}

/// One row in the audit trail for a factor event. A trail that cannot be written is logged, and does not stop the person
/// from being told the result.
pub(crate) async fn audit(state: &AppState, identity: &Identity, function: &str, status: StatusCode) {
    match state.org(&identity.org_db).await {
        Ok(org) => {
            if let Err(error) = record_plugin_call(&org, &identity.audit, "kernel", function, status.as_u16()).await {
                log::error!("mfa: audit row for {function} was not written: {error}");
            }
        }
        Err(error) => log::error!("mfa: audit row for {function} was not written: {error}"),
    }
}

/// The policy as it applies to this person: `off`, `optional` (the default) or `required`. A policy that cannot be
/// read is an error, so nothing is let through on it.
pub(crate) async fn policy(state: &AppState, org_db: &str, user: &str) -> Result<Option<String>, SettingsError> {
    aether_core::access::mfa_policy::mfa_policy_for(state, org_db, user).await
}

/// Why a login for the app was not given for want of a second factor.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The organization requires a factor and this person has none.
    Enroll,
    /// A code is needed and none was sent.
    Code,
    Wrong,
    Locked,
    /// Their only factor is a passkey: the step-up dialog asks for it.
    Passkey,
}

impl Refusal {
    pub(crate) fn message(&self) -> &'static str {
        match self {
            Self::Enroll => "your organization requires a second factor: set one up in your profile first",
            Self::Code => "enter the code from your authenticator app",
            Self::Wrong => "that code is not right",
            Self::Locked => "too many wrong codes: try again in a few minutes",
            Self::Passkey => "confirm it is you with your passkey",
        }
    }

    /// What the page does next, in one word.
    pub(crate) fn next(&self) -> &'static str {
        match self {
            Self::Enroll => "enroll",
            Self::Code | Self::Wrong => "code",
            Self::Locked => "wait",
            Self::Passkey => "passkey",
        }
    }
}

fn recent(identity: &Identity) -> bool {
    let at = identity.session.as_ref().and_then(|session| session.mfa_at_unix);
    recent_mfa::is_recent(at, recent_mfa::RECENT_MFA_SECS, unix_now() as i64)
}

/// Is a second factor needed for this person now, and if so is `code` it? `Ok` when nothing is needed or the code passed.
pub(crate) async fn require(state: &AppState, identity: &Identity, user: &str, code: Option<&str>) -> Result<Result<(), Refusal>, String> {
    let core = state.core().await.map_err(|e| e.to_string())?;
    let app = mfa::factor(&core, user).await.map_err(|e| e.to_string())?.is_some_and(|f| f.confirmed);
    let enrolled = mfa::enrolled(&core, user).await.map_err(|e| e.to_string())?;
    let policy = policy(state, &identity.org_db, user).await.map_err(|e| e.to_string())?;
    let refusal = match mfa::step_up(policy.as_deref(), enrolled) {
        Need::Nothing => return Ok(Ok(())),
        Need::Enroll => Refusal::Enroll,
        // Just given in this browser (a passkey cannot be typed into this form).
        Need::Code if recent(identity) => return Ok(Ok(())),
        Need::Code => match code.map(str::trim).filter(|c| !c.is_empty()) {
            None if !app => Refusal::Passkey,
            None => Refusal::Code,
            Some(code) => {
                let secrets = state.secrets().map_err(|e| e.to_string())?;
                match mfa::verify(&core, secrets, user, code, unix_now()).await.map_err(|e| e.to_string())? {
                    Ok(()) => {
                        audit(state, identity, "mfa:verify", StatusCode::OK).await;
                        return Ok(Ok(()));
                    }
                    Err(Refused::Locked) => Refusal::Locked,
                    Err(_) => Refusal::Wrong,
                }
            }
        },
    };
    audit(state, identity, "mfa:refused", StatusCode::FORBIDDEN).await;
    Ok(Err(refusal))
}

async fn status(State(state): State<AppState>, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: HeaderMap, uri: Uri) -> Response {
    let (identity, user) = match person(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    let factor = match mfa::factor(&core, &user).await {
        Ok(factor) => factor,
        Err(error) => return database(error),
    };
    let app = factor.as_ref().is_some_and(|f| f.confirmed);
    let enrolled = match mfa::enrolled(&core, &user).await {
        Ok(enrolled) => enrolled,
        Err(error) => return database(error),
    };
    let policy = match policy(&state, &identity.org_db, &user).await {
        Ok(policy) => policy,
        Err(error) => return database(error),
    };
    let needs = match mfa::step_up(policy.as_deref(), enrolled) {
        Need::Nothing => "nothing",
        Need::Code => "code",
        Need::Enroll => "enroll",
    };
    let left = if enrolled { mfa::recovery_left(&core, &user).await.unwrap_or(0) } else { 0 };
    let trusted = match aether_core::access::trusted_devices::count(&core, &user).await {
        Ok(count) => count,
        Err(error) => return database(error),
    };
    Json(json!({
        "trusted_devices": trusted,
        "app": app,
        "enrolled": enrolled,
        "setup_started": factor.is_some_and(|f| !f.confirmed),
        "recovery_codes_left": left,
        "policy": policy.unwrap_or_else(|| "optional".into()),
        "needs": needs,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnrollBody {
    /// What the authenticator app calls the account.
    #[serde(default)]
    account: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CodeBody {
    code: String,
}

async fn enroll(State(state): State<AppState>, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: HeaderMap, uri: Uri, Json(body): Json<EnrollBody>) -> Response {
    let (identity, user) = match person(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let (core, secrets) = match (state.core().await, state.secrets()) {
        (Ok(core), Ok(secrets)) => (core, secrets),
        (Err(error), _) => return database(error),
        (_, Err(error)) => return database(error),
    };
    match mfa::enrolled(&core, &user).await {
        Ok(true) if !recent(&identity) => return (StatusCode::FORBIDDEN, Json(recent_mfa::step_up_body(true))).into_response(),
        Ok(_) => {}
        Err(error) => return database(error),
    }
    let secret = mfa::new_secret();
    if let Err(error) = mfa::begin(&core, secrets, &user, &secret).await {
        return match error {
            mfa::MfaError::Invalid(message) => failure(StatusCode::UNPROCESSABLE_ENTITY, &message),
            other => database(other),
        };
    }
    audit(&state, &identity, "mfa:enroll", StatusCode::OK).await;
    let account: String = body.account.unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect();
    let account = if account.trim().is_empty() { "account".to_string() } else { account };
    Json(json!({ "secret": mfa::base32(&secret), "uri": mfa::otpauth_uri(ISSUER, &account, &secret) })).into_response()
}

async fn confirm(State(state): State<AppState>, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: HeaderMap, uri: Uri, Json(body): Json<CodeBody>) -> Response {
    let (identity, user) = match person(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let (core, secrets) = match (state.core().await, state.secrets()) {
        (Ok(core), Ok(secrets)) => (core, secrets),
        (Err(error), _) => return database(error),
        (_, Err(error)) => return database(error),
    };
    match mfa::confirm(&core, secrets, &user, &body.code, unix_now()).await {
        Ok(codes) => {
            mfa::forget_factor(&state.cache, &user);
            // The code just proved the factor: stamp this session, or `identify` refuses its next request as one without.
            if let Some(session) = &identity.session {
                if let Err(error) = aether_orm::set_session_mfa_now(&core, &session.session_id).await {
                    log::warn!("mfa confirm: could not stamp the session: {error}");
                }
                if let Some(token) = crate::ui_prefs_api::session_token(&headers) {
                    aether_core::session_cache::invalidate_token(&state.cache, &token);
                }
            }
            audit(&state, &identity, "mfa:confirm", StatusCode::OK).await;
            Json(json!({ "recovery_codes": codes, "note": "These are shown once. Each works one time." })).into_response()
        }
        Err(mfa::MfaError::Invalid(message)) => failure(StatusCode::UNPROCESSABLE_ENTITY, &message),
        Err(error) => database(error),
    }
}

/// `POST /api/auth/mfa/step-up { code }`: give the factor again on a session that is already signed in, so the actions
/// that ask for a recent one are allowed for a few minutes. A session cookie only: a token cannot step up.
async fn step_up(State(state): State<AppState>, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: HeaderMap, uri: Uri, Json(body): Json<CodeBody>) -> Response {
    let (identity, user) = match person(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let (core, secrets) = match (state.core().await, state.secrets()) {
        (Ok(core), Ok(secrets)) => (core, secrets),
        (Err(error), _) => return database(error),
        (_, Err(error)) => return database(error),
    };
    let no_factor = || (StatusCode::FORBIDDEN, Json(recent_mfa::step_up_body(false))).into_response();
    match mfa::verify(&core, secrets, &user, &body.code, unix_now()).await {
        Ok(Ok(())) => {}
        Ok(Err(Refused::NotEnrolled)) => return no_factor(),
        Ok(Err(Refused::Locked)) => return failure(StatusCode::LOCKED, Refusal::Locked.message()),
        Ok(Err(Refused::Wrong)) => {
            audit(&state, &identity, "mfa:refused", StatusCode::UNPROCESSABLE_ENTITY).await;
            return failure(StatusCode::UNPROCESSABLE_ENTITY, Refusal::Wrong.message());
        }
        Err(error) => return database(error),
    }
    let Some(session) = &identity.session else { return failure(StatusCode::UNAUTHORIZED, "sign in first") };
    if let Err(error) = aether_orm::set_session_mfa_now(&core, &session.session_id).await {
        return database(error);
    }
    if let Some(token) = crate::ui_prefs_api::session_token(&headers) {
        aether_core::session_cache::invalidate_token(&state.cache, &token);
    }
    audit(&state, &identity, "mfa:step_up", StatusCode::OK).await;
    Json(json!({ "mfa_at": unix_now() })).into_response()
}

/// `POST /api/auth/mfa/forget-devices`: every browser asks for a code again. No code needed: it only takes trust away.
async fn forget_devices(State(state): State<AppState>, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: HeaderMap, uri: Uri) -> Response {
    let (identity, user) = match person(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    if let Err(error) = aether_core::access::trusted_devices::forget(&core, &user).await {
        return database(error);
    }
    audit(&state, &identity, "mfa:forget_devices", StatusCode::OK).await;
    Json(json!({ "forgotten": true })).into_response()
}

/// Removing the factor takes a code from it (or a recovery code), and is refused where the organization requires one.
async fn remove(State(state): State<AppState>, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: HeaderMap, uri: Uri, Json(body): Json<CodeBody>) -> Response {
    let (identity, user) = match person(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let (core, secrets) = match (state.core().await, state.secrets()) {
        (Ok(core), Ok(secrets)) => (core, secrets),
        (Err(error), _) => return database(error),
        (_, Err(error)) => return database(error),
    };
    match policy(&state, &identity.org_db, &user).await {
        // The app may go only while a passkey is left.
        Ok(policy) if policy.as_deref() == Some("required") => match aether_core::access::passkey::count(&core, &user).await {
            Ok(0) => return failure(StatusCode::FORBIDDEN, "your organization requires a second factor"),
            Ok(_) => {}
            Err(error) => return database(error),
        },
        Ok(_) => {}
        Err(error) => return database(error),
    }
    match mfa::verify(&core, secrets, &user, &body.code, unix_now()).await {
        Ok(Ok(())) => {}
        Ok(Err(Refused::NotEnrolled)) => return failure(StatusCode::UNPROCESSABLE_ENTITY, "there is no second factor to remove"),
        Ok(Err(Refused::Locked)) => return failure(StatusCode::TOO_MANY_REQUESTS, Refusal::Locked.message()),
        Ok(Err(Refused::Wrong)) => {
            audit(&state, &identity, "mfa:refused", StatusCode::FORBIDDEN).await;
            return failure(StatusCode::FORBIDDEN, Refusal::Wrong.message());
        }
        Err(error) => return database(error),
    }
    if let Err(error) = mfa::remove(&core, &user).await {
        return database(error);
    }
    mfa::forget_factor(&state.cache, &user);
    audit(&state, &identity, "mfa:remove", StatusCode::OK).await;
    Json(json!({ "removed": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_says_what_to_do_next() {
        assert_eq!((Refusal::Enroll.next(), Refusal::Code.next(), Refusal::Wrong.next(), Refusal::Locked.next()), ("enroll", "code", "code", "wait"));
        assert!(Refusal::Wrong.message() != Refusal::Code.message());
    }
}
