//! The sign-in challenge's endpoints (`/api/auth/mfa/challenge*`): the step between a correct first factor and a
//! session, reached with the challenge cookie only. See `docs/architecture/auth_hardening.md`, "The challenge".
//!
//! Every code counts against the challenge **before** it is checked, so parallel guesses cannot all be looked at
//! before the attempt limit lands.

use aether_core::access::mfa::{self, Refused};
use aether_core::access::nexus_store::unix_now;
use aether_core::access::passkey::{self, Assertion};
use aether_core::access::trusted_devices::{self, GRACE_DAYS, REMEMBER_DAYS};
use aether_core::access::visitor::record_id_string;
use aether_core::state::AppState;
use aether_orm::{Attempt, CHALLENGE_ATTEMPTS, Challenge, SESSION_IDLE_HOURS, create_session, fail_attempt, find_challenge, take_challenge};
use axum::{
    Extension, Json,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, header::USER_AGENT},
    response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};
use surrealdb::{Surreal, engine::any::Any as Client};

use crate::csrf::{cookies_secure, rotate_csrf_cookie};
use crate::session_cookie::{clear_challenge_cookie, read_challenge_token, set_session_cookie, set_trusted_cookie};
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
    /// Do not ask on this browser for `auth.mfa.remember_days`; only `verify` reads it.
    #[serde(default)]
    remember: bool,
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

/// The organizations the challenge's sign-in is for: this installation has one.
async fn challenge_orgs(state: &AppState, challenge: &Challenge) -> Result<Vec<String>, Response> {
    Ok(vec![org_of(state, challenge)])
}

async fn audit_skip(state: &AppState, challenge: &Challenge, headers: &HeaderMap) {
    audit(state, &org_of(state, challenge), &record_id_string(&challenge.user), headers, "mfa:grace").await;
}

/// Spend one attempt; `Err` when the challenge is used up (or gone). Returns the codes still allowed after this one.
async fn spend_attempt(core: &Surreal<Client>, challenge: &Challenge) -> Result<i64, Response> {
    match fail_attempt(core, &challenge.id).await.map_err(database)? {
        // The count the database gave, not the one read earlier: parallel guesses each see their own number.
        Attempt::Allowed(number) => Ok((CHALLENGE_ATTEMPTS - number).max(0)),
        Attempt::Exhausted => Err(failure(StatusCode::UNAUTHORIZED, json!({ "error": "too many wrong codes; sign in again", "reason": "attempts" }))),
        Attempt::Gone => Err(sign_in_again()),
    }
}

/// A code that was right, to record once the sign-in it was given for is certain.
struct Verified<'a> {
    code: &'a str,
    headers: &'a HeaderMap,
}

/// The challenge passed: consume it and give the session the original sign-in would have given, with the factor time.
async fn into_session(state: &AppState, core: &Surreal<Client>, jar: CookieJar, challenge: &Challenge, body: JsonValue, verified: Option<Verified<'_>>) -> Response {
    match take_challenge(core, &challenge.id).await {
        Ok(true) => {}
        // A parallel request took it first, or it expired meanwhile. A confirmed factor's recovery codes are
        // already stored and shown nowhere else, so they still go back; a recovery code spent on this goes unspent.
        Ok(false) => {
            if let Some(verified) = &verified
                && let Err(error) = mfa::give_back_recovery(core, &record_id_string(&challenge.user), verified.code).await
            {
                log::error!("mfa challenge: a recovery code was not given back: {error}");
            }
            return match body.get("recovery_codes") {
                Some(codes) => failure(StatusCode::UNAUTHORIZED, json!({ "error": "sign in again", "recovery_codes": codes })),
                None => sign_in_again(),
            };
        }
        Err(error) => return database(error),
    }
    if let Some(verified) = &verified {
        audit(state, &org_of(state, challenge), &record_id_string(&challenge.user), verified.headers, "mfa:verify").await;
    }
    start_session(state, core, jar, challenge, true, body).await
}

/// The session for a challenge already taken. `factor` says whether one was given, which stamps the session with it.
async fn start_session(state: &AppState, core: &Surreal<Client>, jar: CookieJar, challenge: &Challenge, factor: bool, mut body: JsonValue) -> Response {
    let session = match create_session(
        core,
        challenge.user.clone(),
        &challenge.provider,
        challenge.org_database_id.clone(),
        SESSION_IDLE_HOURS,
        factor,
    )
    .await
    {
        Ok(session) => session,
        Err(error) => return database(error),
    };
    let _ = aether_core::session_cache::session_from_token(&state.cache, core, &session.raw_token).await;
    log::info!("sign-in: `{}` via {}: {}", record_id_string(&challenge.user), challenge.provider, if factor { "second factor passed" } else { "within the days to set a factor up" });
    let secure = cookies_secure(state);
    let jar = clear_challenge_cookie(jar, secure);
    let jar = rotate_csrf_cookie(set_session_cookie(jar, &session.raw_token, secure), secure);
    body["ok"] = json!(true);
    (jar, Json(body)).into_response()
}

async fn account_name(core: &Surreal<Client>, challenge: &Challenge) -> Option<String> {
    let mut found = core.query("SELECT VALUE email ?? username FROM $user;").bind(("user", challenge.user.clone())).await.ok()?;
    found.take::<Vec<String>>(0).ok()?.into_iter().next()
}

/// The person has no factor and is still inside the days they were given to set one up.
async fn grace_left(state: &AppState, challenge: &Challenge) -> Result<Option<i64>, Response> {
    let orgs = challenge_orgs(state, challenge).await?;
    trusted_devices::grace_days_left(state, &orgs, &record_id_string(&challenge.user)).await.map_err(database)
}

/// `GET /api/auth/mfa/challenge`: what is needed, how the person signed in, and how long is left.
pub async fn challenge(State(state): State<AppState>, jar: CookieJar) -> Response {
    let (_, challenge) = match current(&state, &jar).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let seconds_left = (challenge.expires_unix - unix_now() as i64).max(0);
    let mut body = json!({ "need": challenge.need, "provider": challenge.provider, "seconds_left": seconds_left });
    if challenge.need == "code" {
        let core = match state.core().await {
            Ok(core) => core,
            Err(error) => return database(error),
        };
        let user = record_id_string(&challenge.user);
        match (passkey::count(&core, &user).await, mfa::factor(&core, &user).await) {
            (Ok(passkeys), Ok(app)) => {
                body["passkey"] = json!(passkeys > 0);
                body["app"] = json!(app.is_some_and(|f| f.confirmed));
            }
            (Err(error), _) => return database(error),
            (_, Err(error)) => return database(error),
        }
        let orgs = match challenge_orgs(&state, &challenge).await {
            Ok(orgs) => orgs,
            Err(response) => return response,
        };
        match trusted_devices::org_days(&state, &orgs, REMEMBER_DAYS).await {
            Ok(days) => body["remember_days"] = json!(days),
            Err(error) => return database(error),
        }
    } else {
        match grace_left(&state, &challenge).await {
            Ok(Some(days)) => body["grace_days_left"] = json!(days),
            Ok(None) => {}
            Err(response) => return response,
        }
    }
    Json(body).into_response()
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
            let jar = if body.remember {
                match trust_browser(&state, &core, jar, &challenge, &headers).await {
                    Ok(jar) => jar,
                    Err(response) => return response,
                }
            } else {
                jar
            };
            into_session(&state, &core, jar, &challenge, json!({}), Some(Verified { code: &body.code, headers: &headers })).await
        }
        // The factor was removed since the challenge was made: this challenge can never pass.
        Ok(Err(Refused::NotEnrolled)) if challenge.need == "code" => match take_challenge(&core, &challenge.id).await {
            Ok(_) => sign_in_again(),
            Err(error) => database(error),
        },
        // `need = enroll`: there is nothing to check a code against yet.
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
    let account = match body.account.filter(|a| !a.trim().is_empty()) {
        Some(account) => account,
        // What the person signs in as, so the app's list says which account this is.
        None => account_name(&core, &challenge).await.unwrap_or_default(),
    };
    let account: String = account.chars().filter(|c| !c.is_control()).take(80).collect();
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
            mfa::forget_factor(&state.cache, &user);
            audit(&state, &org, &user, &headers, "mfa:confirm").await;
            let body = json!({ "recovery_codes": codes, "note": "These are shown once. Each works one time." });
            into_session(&state, &core, jar, &challenge, body, None).await
        }
        Err(mfa::MfaError::Invalid(message)) => {
            audit(&state, &org, &user, &headers, "mfa:refused").await;
            failure(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": message, "attempts_left": left }))
        }
        Err(error) => database(error),
    }
}

/// The trust cookie for a browser whose person just gave a right code, where the organization allows it.
async fn trust_browser(state: &AppState, core: &Surreal<Client>, jar: CookieJar, challenge: &Challenge, headers: &HeaderMap) -> Result<CookieJar, Response> {
    let orgs = challenge_orgs(state, challenge).await?;
    let days = trusted_devices::org_days(state, &orgs, REMEMBER_DAYS).await.map_err(database)?;
    if days == 0 {
        return Ok(jar);
    }
    let user = record_id_string(&challenge.user);
    let agent = headers.get(USER_AGENT).and_then(|value| value.to_str().ok());
    let raw = trusted_devices::trust(core, &user, agent).await.map_err(database)?;
    log::info!("sign-in: `{user}` chose to trust this browser for {days} days");
    Ok(set_trusted_cookie(jar, &raw, cookies_secure(state), days))
}

/// `POST /api/auth/mfa/challenge/skip`: sign in without setting a factor up, while the days for it last.
pub async fn skip(State(state): State<AppState>, jar: CookieJar, headers: HeaderMap) -> Response {
    let (core, challenge) = match current(&state, &jar).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    if challenge.need != "enroll" {
        return failure(StatusCode::CONFLICT, json!({ "error": "a second factor is already set up: enter its code" }));
    }
    match grace_left(&state, &challenge).await {
        Ok(Some(_)) => {}
        Ok(None) => return failure(StatusCode::FORBIDDEN, json!({ "error": format!("`{GRACE_DAYS}` gives no more days: set a second factor up") })),
        Err(response) => return response,
    }
    match take_challenge(&core, &challenge.id).await {
        Ok(true) => {}
        Ok(false) => return sign_in_again(),
        Err(error) => return database(error),
    }
    audit_skip(&state, &challenge, &headers).await;
    start_session(&state, &core, jar, &challenge, false, json!({})).await
}

/// `POST /api/auth/mfa/challenge/passkey/options`: what the person's passkey must answer for the second step.
pub async fn passkey_options(State(state): State<AppState>, jar: CookieJar) -> Response {
    let (_, challenge) = match current(&state, &jar).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    if challenge.need != "code" {
        return failure(StatusCode::CONFLICT, json!({ "error": "there is no second factor to use yet" }));
    }
    crate::api::passkeys::assert_challenge(&state, &record_id_string(&challenge.user)).await.unwrap_or_else(|response| response)
}

#[derive(Debug, Deserialize)]
pub struct PasskeyBody {
    #[serde(flatten)]
    assertion: Assertion,
    #[serde(default)]
    remember: bool,
}

/// `POST /api/auth/mfa/challenge/passkey/verify`: a passkey instead of a code.
pub async fn passkey_verify(
    State(state): State<AppState>,
    jar: CookieJar,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<PasskeyBody>,
) -> Response {
    let (core, challenge) = match current(&state, &jar).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    if challenge.need != "code" {
        return failure(StatusCode::CONFLICT, json!({ "error": "there is no second factor to use yet" }));
    }
    if let Err(response) = spend_attempt(&core, &challenge).await {
        return response;
    }
    let user = record_id_string(&challenge.user);
    let origin_ok = crate::api::passkeys::origin_check(&state, &headers, &peer);
    if let Err(error) = passkey::verify(&core, Some(&user), &body.assertion, &origin_ok).await {
        audit(&state, &org_of(&state, &challenge), &user, &headers, "mfa:refused").await;
        return crate::api::passkeys::refusal(error);
    }
    let jar = if body.remember {
        match trust_browser(&state, &core, jar, &challenge, &headers).await {
            Ok(jar) => jar,
            Err(response) => return response,
        }
    } else {
        jar
    };
    audit(&state, &org_of(&state, &challenge), &user, &headers, "mfa:verify").await;
    into_session(&state, &core, jar, &challenge, json!({}), None).await
}
