//! A signed-in person's passkeys (`/api/auth/mfa/passkeys*`), and signing in with one and nothing else
//! (`/api/auth/passkey/*`). The second step with a passkey is in `mfa_challenge`.
//! See `docs/architecture/auth_hardening.md`, "Passkeys".

use std::net::{IpAddr, SocketAddr};

use aether_core::access::audit::{Actor, record_plugin_call};
use aether_core::access::identity::{Identity, identify};
use aether_core::access::mfa;
use aether_core::access::mfa_policy::mfa_policy_for;
use aether_core::access::nexus_store::unix_now;
use aether_core::access::passkey::{self, Assertion, PasskeyError, Purpose, Registration};
use aether_core::access::recent_mfa::{self, RECENT_MFA_SECS, is_recent};
use aether_core::access::visitor::record_id_string;
use aether_core::state::AppState;
use aether_orm::{SESSION_IDLE_HOURS, create_session};
use axum::{
    Extension, Json,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::json;
use surrealdb::types::RecordId;

use crate::csrf::{cookies_secure, origin_allowed, request_origin, rotate_csrf_cookie};
use crate::session_cookie::{read_session_token, set_session_cookie};

const RP_NAME: &str = "Aether";

type Peer = Option<Extension<ConnectInfo<SocketAddr>>>;

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn database(error: impl std::fmt::Display) -> Response {
    log::error!("passkey: {error}");
    failure(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

pub(crate) fn refusal(error: PasskeyError) -> Response {
    match error {
        PasskeyError::Refused(why) => failure(StatusCode::UNPROCESSABLE_ENTITY, why),
        error => database(error),
    }
}

/// The same origin rule as the CSRF check: the address this request came to, or one the server was told to trust.
pub(crate) fn origin_check(state: &AppState, headers: &HeaderMap, peer: &Peer) -> impl Fn(&str) -> bool + Send + Sync + use<> {
    let server = state.config.server.as_ref();
    let proxies: &[IpAddr] = server.map(|s| s.trusted_proxies.as_slice()).unwrap_or_default();
    let trusted = server.map(|s| s.csrf_trusted_origins.clone()).unwrap_or_default();
    let own = request_origin(headers, peer.as_ref().map(|Extension(ConnectInfo(address))| address.ip()), proxies);
    move |origin: &str| origin_allowed(origin, own.as_deref(), &trusted)
}

/// The signed-in person (a browser session) and their request context.
async fn person(state: &AppState, peer: &Peer, headers: &HeaderMap, uri: &Uri) -> Result<(Identity, String), Response> {
    let peer_ip = peer.as_ref().map(|Extension(ConnectInfo(address))| address.ip());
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

async fn note(state: &AppState, identity: &Identity, function: &str) {
    let written = match state.org(&identity.org_db).await {
        Ok(org) => record_plugin_call(&org, &identity.audit, "kernel", function, 200).await.map_err(|e| e.to_string()),
        Err(error) => Err(error.to_string()),
    };
    if let Err(error) = written {
        log::error!("passkey: audit row for {function} was not written: {error}");
    }
}

/// Someone who already has a factor changes factors only just after giving one: a stolen session cookie must not be
/// able to add its own.
async fn require_recent_if_enrolled(state: &AppState, identity: &Identity, user: &str) -> Result<(), Response> {
    let core = state.core().await.map_err(database)?;
    if !mfa::enrolled(&core, user).await.map_err(database)? {
        return Ok(());
    }
    let at = identity.session.as_ref().and_then(|session| session.mfa_at_unix);
    if is_recent(at, RECENT_MFA_SECS, unix_now() as i64) {
        return Ok(());
    }
    Err((StatusCode::FORBIDDEN, Json(recent_mfa::step_up_body(true))).into_response())
}

/// Stamp the session: the person just proved a factor in it.
async fn factor_given(state: &AppState, identity: &Identity, headers: &HeaderMap) -> Result<(), Response> {
    let Some(session) = &identity.session else { return Err(failure(StatusCode::UNAUTHORIZED, "sign in first")) };
    let core = state.core().await.map_err(database)?;
    aether_orm::set_session_mfa_now(&core, &session.session_id).await.map_err(database)?;
    if let Some(token) = read_session_token(&CookieJar::from_headers(headers)) {
        aether_core::session_cache::invalidate_token(&state.cache, &token);
    }
    Ok(())
}

/// `GET /api/auth/mfa/passkeys`
pub async fn list(State(state): State<AppState>, peer: Peer, headers: HeaderMap, uri: Uri) -> Response {
    let (_, user) = match person(&state, &peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    match passkey::list(&core, &user).await {
        Ok(passkeys) => Json(json!({ "passkeys": passkeys })).into_response(),
        Err(error) => refusal(error),
    }
}

/// `POST /api/auth/mfa/passkeys/options`: what the browser needs to make a passkey.
pub async fn register_options(State(state): State<AppState>, peer: Peer, headers: HeaderMap, uri: Uri) -> Response {
    let (identity, user) = match person(&state, &peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    if let Err(response) = require_recent_if_enrolled(&state, &identity, &user).await {
        return response;
    }
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    let existing = match passkey::list(&core, &user).await {
        Ok(passkeys) => passkeys,
        Err(error) => return refusal(error),
    };
    let challenge = match passkey::challenge(&core, Purpose::Register, Some(&user)).await {
        Ok(challenge) => challenge,
        Err(error) => return refusal(error),
    };
    let account = identity.session.as_ref().map(|session| &session.user);
    let name = account.and_then(|u| u.email.clone().or_else(|| u.username.clone())).unwrap_or_else(|| user.clone());
    let display = account.and_then(|u| u.display_name.clone()).unwrap_or_else(|| name.clone());
    Json(json!({
        "challenge": challenge,
        "rp_name": RP_NAME,
        "user": { "id": URL_SAFE_NO_PAD.encode(&user), "name": name, "display_name": display },
        "exclude": existing.into_iter().map(|p| p.id).collect::<Vec<_>>(),
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct RegisterBody {
    #[serde(default)]
    label: String,
    #[serde(flatten)]
    registration: Registration,
}

/// `POST /api/auth/mfa/passkeys`: keep the passkey the browser made.
pub async fn register(State(state): State<AppState>, peer: Peer, headers: HeaderMap, uri: Uri, Json(body): Json<RegisterBody>) -> Response {
    let (identity, user) = match person(&state, &peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    if let Err(response) = require_recent_if_enrolled(&state, &identity, &user).await {
        return response;
    }
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    let origin_ok = origin_check(&state, &headers, &peer);
    if let Err(error) = passkey::register(&core, &user, &body.label, &body.registration, &origin_ok).await {
        return refusal(error);
    }
    mfa::forget_factor(&state.cache, &user);
    if let Err(response) = factor_given(&state, &identity, &headers).await {
        return response;
    }
    note(&state, &identity, "mfa:passkey_add").await;
    match mfa::recovery_for_passkey(&core, &user).await {
        Ok(Some(codes)) => Json(json!({ "recovery_codes": codes, "note": "These are shown once. Each works one time." })).into_response(),
        Ok(None) => Json(json!({ "added": true })).into_response(),
        Err(error) => database(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdBody {
    id: String,
}

/// `POST /api/auth/mfa/passkeys/remove { id }`
pub async fn remove(State(state): State<AppState>, peer: Peer, headers: HeaderMap, uri: Uri, Json(body): Json<IdBody>) -> Response {
    let (identity, user) = match person(&state, &peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    if let Err(response) = require_recent_if_enrolled(&state, &identity, &user).await {
        return response;
    }
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    let policy = match mfa_policy_for(&state, &identity.org_db, &user).await {
        Ok(policy) => policy,
        Err(error) => return database(error),
    };
    if policy.as_deref() == Some("required") {
        let (app, passkeys) = match (mfa::factor(&core, &user).await, passkey::list(&core, &user).await) {
            (Ok(app), Ok(passkeys)) => (app.is_some_and(|f| f.confirmed), passkeys),
            (Err(error), _) => return database(error),
            (_, Err(error)) => return refusal(error),
        };
        if !app && passkeys.len() == 1 && passkeys[0].id == body.id {
            return failure(StatusCode::FORBIDDEN, "your organization requires a second factor: add another first");
        }
    }
    match passkey::remove(&core, &user, &body.id).await {
        Ok(true) => {}
        Ok(false) => return failure(StatusCode::NOT_FOUND, "there is no such passkey"),
        Err(error) => return refusal(error),
    }
    if let Err(error) = mfa::forget_unused_recovery(&core, &user).await {
        return database(error);
    }
    mfa::forget_factor(&state.cache, &user);
    note(&state, &identity, "mfa:passkey_remove").await;
    Json(json!({ "removed": true })).into_response()
}

/// A challenge for `user` to answer with one of their passkeys, and which those are.
pub(crate) async fn assert_challenge(state: &AppState, user: &str) -> Result<Response, Response> {
    let core = state.core().await.map_err(database)?;
    let allow: Vec<String> = passkey::list(&core, user).await.map_err(refusal)?.into_iter().map(|p| p.id).collect();
    let challenge = passkey::challenge(&core, Purpose::Assert, Some(user)).await.map_err(refusal)?;
    Ok(Json(json!({ "challenge": challenge, "allow": allow })).into_response())
}

/// `POST /api/auth/mfa/passkeys/assert-options`: for step-up.
pub async fn assert_options(State(state): State<AppState>, peer: Peer, headers: HeaderMap, uri: Uri) -> Response {
    let (_, user) = match person(&state, &peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    assert_challenge(&state, &user).await.unwrap_or_else(|response| response)
}

/// `POST /api/auth/mfa/passkeys/step-up`: give the factor again with a passkey.
pub async fn step_up(State(state): State<AppState>, peer: Peer, headers: HeaderMap, uri: Uri, Json(assertion): Json<Assertion>) -> Response {
    let (identity, user) = match person(&state, &peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    let origin_ok = origin_check(&state, &headers, &peer);
    if let Err(error) = passkey::verify(&core, Some(&user), &assertion, &origin_ok).await {
        note(&state, &identity, "mfa:refused").await;
        return refusal(error);
    }
    if let Err(response) = factor_given(&state, &identity, &headers).await {
        return response;
    }
    note(&state, &identity, "mfa:step_up").await;
    Json(json!({ "mfa_at": unix_now() })).into_response()
}

/// `POST /api/auth/passkey/options`: a challenge for whoever holds a passkey.
pub async fn sign_in_options(State(state): State<AppState>) -> Response {
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    match passkey::challenge(&core, Purpose::SignIn, None).await {
        Ok(challenge) => Json(json!({ "challenge": challenge })).into_response(),
        Err(error) => refusal(error),
    }
}

/// `POST /api/auth/passkey/sign-in`: the passkey says who, and its PIN or biometrics are the second factor.
pub async fn sign_in(State(state): State<AppState>, jar: CookieJar, peer: Peer, headers: HeaderMap, Json(assertion): Json<Assertion>) -> Response {
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database(error),
    };
    let origin_ok = origin_check(&state, &headers, &peer);
    let user = match passkey::verify(&core, None, &assertion, &origin_ok).await {
        Ok(user) => user,
        Err(error) => return refusal(error),
    };
    let active = async {
        core.query("SELECT VALUE id FROM type::record($user) WHERE is_active = true;")
            .bind(("user", user.clone()))
            .await?
            .check()?
            .take::<Vec<RecordId>>(0)
    };
    let id = match active.await {
        Ok(found) => match found.into_iter().next() {
            Some(id) => id,
            None => return failure(StatusCode::UNAUTHORIZED, "that account cannot sign in"),
        },
        Err(error) => return database(error),
    };
    let session = match create_session(&core, id.clone(), "passkey", None, SESSION_IDLE_HOURS, true).await {
        Ok(session) => session,
        Err(error) => return database(error),
    };
    let _ = aether_core::session_cache::session_from_token(&state.cache, &core, &session.raw_token).await;
    crate::sign_in::audit_passkey(&state, &record_id_string(&id), &headers).await;
    let secure = cookies_secure(&state);
    let jar = rotate_csrf_cookie(set_session_cookie(jar, &session.raw_token, secure), secure);
    (jar, Json(json!({ "ok": true }))).into_response()
}
