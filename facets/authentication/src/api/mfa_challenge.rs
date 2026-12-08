//! The sign-in challenge's endpoints (`/api/auth/mfa/challenge*`): the step between a correct first factor and a
//! session, reached with the challenge cookie only. See `docs/architecture/auth_hardening.md`, "The challenge".
//!
//! Every code counts against the challenge **before** it is checked, so parallel guesses cannot all be looked at
//! before the attempt limit lands.

use aether_core::access::mfa::{self, Refused};
use aether_core::access::nexus_store::unix_now;
use aether_core::access::visitor::record_id_string;
use aether_core::state::AppState;
use aether_orm::{CHALLENGE_ATTEMPTS, Challenge, SESSION_IDLE_HOURS, create_session, fail_attempt, find_challenge, take_challenge};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};
use surrealdb::{Surreal, engine::any::Any as Client};

use crate::csrf::{cookies_secure, rotate_csrf_cookie};
use crate::session_cookie::{clear_challenge_cookie, read_challenge_token, set_session_cookie};
use crate::sign_in::audit;

const ISSUER: &str = "Aether";
/// The same words as the profile endpoints' `Refusal::Locked` (`core_api::mfa_api`).
const LOCKED: &str = "too many wrong codes: try again in a few minutes";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnrollBody {
    /// What the authenticator app calls the account.
    #[serde(default)]
    account: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeBody {
    code: String,
}

fn failure(status: StatusCode, body: JsonValue) -> Response {
    (status, Json(body)).into_response()
}

fn sign_in_again() -> Response {
    failure(StatusCode::UNAUTHORIZED, json!({ "error": "sign in again" }))
}

fn database(error: impl std::fmt::Display) -> Response {
    log::error!("mfa challenge: {error}");
    failure(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": "database error" }))
}

/// The live challenge the cookie names.
async fn current(state: &AppState, jar: &CookieJar) -> Result<(std::sync::Arc<Surreal<Client>>, Challenge), Response> {
    let raw = read_challenge_token(jar).ok_or_else(sign_in_again)?;
    let core = state.core().await.map_err(database)?;
    let challenge = find_challenge(&core, &raw).await.map_err(database)?.ok_or_else(sign_in_again)?;
    Ok((core, challenge))
}

/// The organization the challenge's audit rows go to.
fn org_of(state: &AppState, challenge: &Challenge) -> String {
    challenge.org_database_id.clone().unwrap_or_else(|| state.config.tenancy.single_org_db_name.clone())
}

/// Spend one attempt; `Err` when the challenge is used up (or gone). Returns the codes still allowed after this one.
async fn spend_attempt(core: &Surreal<Client>, challenge: &Challenge) -> Result<i64, Response> {
    if !fail_attempt(core, &challenge.id).await.map_err(database)? {
        return Err(sign_in_again());
    }
    // This attempt is number `attempts + 1`; every attempt up to the limit is checked.
    Ok((CHALLENGE_ATTEMPTS - (challenge.attempts + 1)).max(0))
}

/// The challenge passed: consume it and give the session the original sign-in would have given, with the factor time.
async fn into_session(state: &AppState, core: &Surreal<Client>, jar: CookieJar, challenge: &Challenge, mut body: JsonValue) -> Response {
    match take_challenge(core, &challenge.id).await {
        Ok(true) => {}
        // A parallel request took it first, or it expired meanwhile. A confirmed factor's recovery codes are
        // already stored and shown nowhere else, so they still go back.
        Ok(false) => match body.get("recovery_codes") {
            Some(codes) => return failure(StatusCode::UNAUTHORIZED, json!({ "error": "sign in again", "recovery_codes": codes })),
            None => return sign_in_again(),
        },
        Err(error) => return database(error),
    }
    let session = match create_session(
        core,
        challenge.user.clone(),
        &challenge.provider,
        challenge.org_database_id.clone(),
        SESSION_IDLE_HOURS,
        true,
    )
    .await
    {
        Ok(session) => session,
        Err(error) => return database(error),
    };
    let _ = aether_core::session_cache::session_from_token(&state.cache, core, &session.raw_token).await;
    log::info!("sign-in: `{}` via {}: second factor passed", record_id_string(&challenge.user), challenge.provider);
    let secure = cookies_secure(state);
    let jar = clear_challenge_cookie(jar, secure);
    let jar = rotate_csrf_cookie(set_session_cookie(jar, &session.raw_token, secure), secure);
    body["ok"] = json!(true);
    (jar, Json(body)).into_response()
}

/// `GET /api/auth/mfa/challenge`: what is needed, how the person signed in, and how long is left.
pub async fn challenge(State(state): State<AppState>, jar: CookieJar) -> Response {
    let (_, challenge) = match current(&state, &jar).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let seconds_left = (challenge.expires_unix - unix_now() as i64).max(0);
    Json(json!({ "need": challenge.need, "provider": challenge.provider, "seconds_left": seconds_left })).into_response()
}

/// `POST /api/auth/mfa/challenge/verify { code }`: a code from the app or a recovery code.
pub async fn verify(State(state): State<AppState>, jar: CookieJar, headers: HeaderMap, Json(body): Json<CodeBody>) -> Response {
    let (core, challenge) = match current(&state, &jar).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let left = match spend_attempt(&core, &challenge).await {
        Ok(left) => left,
        Err(response) => return response,
    };
    let secrets = match state.secrets() {
        Ok(secrets) => secrets,
        Err(error) => return database(error),
    };
    let (org, user) = (org_of(&state, &challenge), record_id_string(&challenge.user));
    match mfa::verify(&core, secrets, &user, &body.code, unix_now()).await {
        Ok(Ok(())) => {
            audit(&state, &org, &user, &headers, "mfa:verify").await;
            into_session(&state, &core, jar, &challenge, json!({})).await
        }
        // `need = enroll` (or the factor was removed meanwhile): there is nothing to check a code against yet.
        Ok(Err(Refused::NotEnrolled)) => failure(StatusCode::CONFLICT, json!({ "error": "set up your second factor first" })),
        Ok(Err(Refused::Locked)) => {
            audit(&state, &org, &user, &headers, "mfa:refused").await;
            failure(StatusCode::LOCKED, json!({ "error": LOCKED }))
        }
        Ok(Err(Refused::Wrong)) => {
            audit(&state, &org, &user, &headers, "mfa:refused").await;
            failure(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": "wrong code", "attempts_left": left }))
        }
        Err(error) => database(error),
    }
}

/// `POST /api/auth/mfa/challenge/enroll { account? }`: start setting up the factor the organization requires.
pub async fn enroll(State(state): State<AppState>, jar: CookieJar, headers: HeaderMap, Json(body): Json<EnrollBody>) -> Response {
    let (core, challenge) = match current(&state, &jar).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    if challenge.need != "enroll" {
        return failure(StatusCode::CONFLICT, json!({ "error": "a second factor is already set up: enter its code" }));
    }
    let secrets = match state.secrets() {
        Ok(secrets) => secrets,
        Err(error) => return database(error),
    };
    let user = record_id_string(&challenge.user);
    let secret = mfa::new_secret();
    if let Err(error) = mfa::begin(&core, secrets, &user, &secret).await {
        return match error {
            mfa::MfaError::Invalid(message) => failure(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": message })),
            other => database(other),
        };
    }
    audit(&state, &org_of(&state, &challenge), &user, &headers, "mfa:enroll").await;
    let account: String = body.account.unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect();
    let account = if account.trim().is_empty() { "account".to_string() } else { account };
    Json(json!({ "secret": mfa::base32(&secret), "uri": mfa::otpauth_uri(ISSUER, &account, &secret) })).into_response()
}

/// `POST /api/auth/mfa/challenge/confirm { code }`: finish the setup, then sign in; the recovery codes are shown once.
pub async fn confirm(State(state): State<AppState>, jar: CookieJar, headers: HeaderMap, Json(body): Json<CodeBody>) -> Response {
    let (core, challenge) = match current(&state, &jar).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    if challenge.need != "enroll" {
        return failure(StatusCode::CONFLICT, json!({ "error": "a second factor is already set up: enter its code" }));
    }
    let left = match spend_attempt(&core, &challenge).await {
        Ok(left) => left,
        Err(response) => return response,
    };
    let secrets = match state.secrets() {
        Ok(secrets) => secrets,
        Err(error) => return database(error),
    };
    let (org, user) = (org_of(&state, &challenge), record_id_string(&challenge.user));
    match mfa::confirm(&core, secrets, &user, &body.code, unix_now()).await {
        Ok(codes) => {
            audit(&state, &org, &user, &headers, "mfa:confirm").await;
            let body = json!({ "recovery_codes": codes, "note": "These are shown once. Each works one time." });
            into_session(&state, &core, jar, &challenge, body).await
        }
        Err(mfa::MfaError::Invalid(message)) => {
            audit(&state, &org, &user, &headers, "mfa:refused").await;
            failure(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": message, "attempts_left": left }))
        }
        Err(error) => database(error),
    }
}
