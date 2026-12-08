//! `finish_sign_in` against a real SurrealDB: when a sign-in gets a session and when it gets a challenge.
//!
//! ```text
//! surreal start memory --user root --pass root --bind 127.0.0.1:18000
//! AETHER_TEST_DB=127.0.0.1:18000 cargo test -p aether_authentication --test sign_in_mfa -- --ignored --test-threads=1
//! ```

use aether_authentication::sign_in::{SignIn, finish_sign_in};
use aether_core::{
    application::settings::set_setting, chatter::org_ref, config_manager::models::AetherConfig,
    state::AppState,
};
use axum::http::HeaderMap;
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root, types::RecordId};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NAMESPACE: &str = "aether_sign_in_mfa_test";

fn unique(label: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(7);
    format!("{label}_{nanos}")
}

/// An installation whose one organization is `org`, with the two settings known; `None` without `AETHER_TEST_DB`.
async fn installation() -> Result<Option<(AppState, String, tempfile::TempDir)>, Box<dyn std::error::Error>> {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(None);
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    aether_orm::migrate_core(&db, &format!("{NAMESPACE}_core"), "main").await?;
    let org = unique("org");
    aether_orm::migrate_org(&db, &format!("{NAMESPACE}_{org}"), "core").await?;

    let dir = tempfile::tempdir()?;
    let mut config = AetherConfig::default();
    config.app_dir = dir.path().to_path_buf();
    config.media = aether_core::config_manager::models::MediaConfig::default_for(dir.path());
    config.security.secret_key = Some("a long test secret key for sign-in 123456".into());
    config.tenancy.single_org_db_name = org.clone();
    let state = AppState::with_prefix(db, config, format!("{NAMESPACE}_"), None).await?;

    let core = state.core().await?;
    core.query(
        "UPSERT gl_settings_items:auth_mfa_policy SET label = 'policy', s_key = 'auth.mfa.policy', s_value = 'optional', is_secret = false; \
         UPSERT gl_settings_items:auth_mfa_trust SET label = 'trust', s_key = 'auth.mfa.trust_provider_mfa', s_value = false, is_secret = false;",
    )
    .await?
    .check()?;
    Ok(Some((state, org, dir)))
}

async fn set(state: &AppState, org: &str, key: &str, value: Value) -> TestResult {
    set_setting(state, key, value, Some(&org_ref(org))).await?;
    Ok(())
}

/// A new person, with a confirmed second factor when `enrolled`.
async fn person(state: &AppState, enrolled: bool) -> Result<RecordId, Box<dyn std::error::Error>> {
    let key = unique("ann");
    let core = state.core().await?;
    core.query("CREATE type::record('users', $key) SET username = $key, is_active = true;")
        .bind(("key", key.clone()))
        .await?
        .check()?;
    if enrolled {
        core.query(
            "CREATE user_factors SET user = $user, kind = 'totp', secret_enc = 'x', confirmed = true, \
             last_step = -1, failures = 0, locked_until = 0;",
        )
        .bind(("user", format!("users:{key}")))
        .await?
        .check()?;
    }
    Ok(RecordId::new("users", key))
}

async fn sessions_of(state: &AppState, user: &RecordId) -> Result<usize, Box<dyn std::error::Error>> {
    let core = state.core().await?;
    let ids: Vec<RecordId> = core
        .query("SELECT VALUE id FROM sessions WHERE user = $user;")
        .bind(("user", user.clone()))
        .await?
        .check()?
        .take(0)?;
    Ok(ids.len())
}

/// The audit functions written in the organization for this person, in name order.
async fn audited(state: &AppState, org: &str, user: &RecordId) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let org = state.org(org).await?;
    Ok(org
        .query("SELECT VALUE function_name FROM plugin_calls WHERE actor_id = $user ORDER BY function_name;")
        .bind(("user", aether_core::access::visitor::record_id_string(user)))
        .await?
        .check()?
        .take(0)?)
}

async fn sign_in(
    state: &AppState,
    user: &RecordId,
    org: Option<&str>,
    provider: &str,
    claims: Option<&Value>,
) -> Result<SignIn, Box<dyn std::error::Error>> {
    let core = state.core().await?;
    Ok(finish_sign_in(state, &core, user.clone(), org.map(str::to_string), provider, claims, &HeaderMap::new()).await?)
}

fn need(outcome: &SignIn) -> Option<&'static str> {
    match outcome {
        SignIn::Challenge { need, .. } => Some(need),
        SignIn::Session(_) => None,
    }
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn policy_required_with_a_factor_makes_a_challenge_not_a_session() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    let ann = person(&state, true).await?;

    let outcome = sign_in(&state, &ann, Some(&org), "local", None).await?;
    let SignIn::Challenge { raw_token, need } = outcome else { panic!("expected a challenge") };
    assert_eq!(need, "code");
    let core = state.core().await?;
    let challenge = aether_orm::find_challenge(&core, &raw_token).await?.ok_or("challenge not stored")?;
    assert_eq!(challenge.user, ann);
    assert_eq!(challenge.provider, "local");
    assert_eq!(sessions_of(&state, &ann).await?, 0, "nobody holds a session before the second factor");
    assert_eq!(audited(&state, &org, &ann).await?, ["mfa:challenge"]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn policy_required_without_a_factor_asks_to_enroll() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    let bob = person(&state, false).await?;
    assert_eq!(need(&sign_in(&state, &bob, Some(&org), "local", None).await?), Some("enroll"));
    assert_eq!(sessions_of(&state, &bob).await?, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn optional_asks_only_when_enrolled() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("optional")).await?;
    let with = person(&state, true).await?;
    let without = person(&state, false).await?;
    assert_eq!(need(&sign_in(&state, &with, Some(&org), "magic_link", None).await?), Some("code"));
    let SignIn::Session(session) = sign_in(&state, &without, Some(&org), "magic_link", None).await? else {
        panic!("someone without a factor is not asked under `optional`")
    };
    assert_eq!(session.record.user, without);
    assert!(session.record.mfa_at_unix.is_none());
    assert_eq!(sessions_of(&state, &without).await?, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn off_never_asks() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("off")).await?;
    let with = person(&state, true).await?;
    assert_eq!(need(&sign_in(&state, &with, Some(&org), "local", None).await?), None);
    Ok(())
}

/// One organization per installation: a sign-in that names none is for that one.
#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_unknown_organization_uses_the_single_organization() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    let ann = person(&state, false).await?;
    assert_eq!(need(&sign_in(&state, &ann, None, "local", None).await?), Some("enroll"));
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_provider_factor_is_trusted_only_when_the_organization_says_so() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    let ann = person(&state, true).await?;
    let amr = json!({ "amr": ["pwd", "mfa"] });

    assert_eq!(need(&sign_in(&state, &ann, Some(&org), "keycloak", Some(&amr)).await?), Some("code"));

    set(&state, &org, "auth.mfa.trust_provider_mfa", json!(true)).await?;
    let SignIn::Session(session) = sign_in(&state, &ann, Some(&org), "keycloak", Some(&amr)).await? else {
        panic!("a trusted provider factor gives a session")
    };
    assert!(session.record.mfa_at_unix.is_some(), "the session records that a factor was given");
    assert_eq!(audited(&state, &org, &ann).await?, ["mfa:challenge", "mfa:provider_trusted"]);

    let plain = json!({ "amr": ["pwd"] });
    assert_eq!(need(&sign_in(&state, &ann, Some(&org), "keycloak", Some(&plain)).await?), Some("code"));
    assert_eq!(need(&sign_in(&state, &ann, Some(&org), "keycloak", None).await?), Some("code"));
    Ok(())
}

/// If the policy cannot be read, the sign-in fails rather than falling back to `optional`.
#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_unreadable_policy_fails_the_sign_in() -> TestResult {
    let Some((state, _org, _dir)) = installation().await? else { return Ok(()) };
    let ann = person(&state, false).await?;
    // An organization database that was never set up: reading its settings fails.
    let broken = unique("org_never_migrated");
    assert!(sign_in(&state, &ann, Some(&broken), "local", None).await.is_err());
    assert_eq!(sessions_of(&state, &ann).await?, 0);
    Ok(())
}

/// An organization whose settings cannot be queried has no policy: `mfa_policy` is an error, never the global `optional`.
/// (A database that cannot even be opened is not reproducible here: the session pool keeps the opened session.)
#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn the_policy_of_an_unreadable_organization_is_an_error() -> TestResult {
    use aether_core::access::mfa_policy::mfa_policy;
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{}", std::env::var("AETHER_TEST_DB")?)).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    db.query(format!("REMOVE NAMESPACE `{NAMESPACE}_{org}`;")).await?.check()?;
    let policy = mfa_policy(&state, &org).await;
    assert!(policy.is_err(), "an unreadable organization must not read as the global policy: {policy:?}");
    Ok(())
}

// --- The challenge endpoints, driven through the router -------------------------------------------------------------

use aether_authentication::session_cookie::{CHALLENGE_COOKIE, SESSION_COOKIE};
use aether_core::access::mfa;
use aether_core::access::nexus_store::unix_now;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use tower::ServiceExt;

fn app(state: &AppState) -> Router {
    Router::new().nest("/api/auth", aether_authentication::routes::routes(state.clone())).with_state(state.clone())
}

struct Answer {
    status: StatusCode,
    body: Value,
    cookies: Vec<String>,
}

impl Answer {
    /// The value a `Set-Cookie` gave `name`, when it was set.
    fn cookie(&self, name: &str) -> Option<String> {
        self.cookies.iter().find_map(|c| c.strip_prefix(&format!("{name}=")).map(|rest| rest.split(';').next().unwrap_or("").to_string()))
    }
}

async fn call(state: &AppState, method: &str, path: &str, cookie: Option<(&str, &str)>, body: Option<Value>) -> Result<Answer, Box<dyn std::error::Error>> {
    let mut request = Request::builder().method(method).uri(path);
    if let Some((name, value)) = cookie {
        request = request.header(header::COOKIE, format!("{name}={value}"));
    }
    let request = match body {
        Some(body) => request.header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_string()))?,
        None => request.body(Body::empty())?,
    };
    let response = app(state).oneshot(request).await?;
    let status = response.status();
    let cookies = response.headers().get_all(header::SET_COOKIE).iter().filter_map(|v| v.to_str().ok().map(str::to_string)).collect();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
    Ok(Answer { status, body, cookies })
}

async fn post_challenge(state: &AppState, step: &str, raw: &str, body: Value) -> Result<Answer, Box<dyn std::error::Error>> {
    call(state, "POST", &format!("/api/auth/mfa/challenge/{step}"), Some((CHALLENGE_COOKIE, raw)), Some(body)).await
}

/// A person with a confirmed factor (set up two steps ago, so the current code is still unused); its secret and
/// recovery codes.
async fn enrolled_person(state: &AppState) -> Result<(RecordId, Vec<u8>, Vec<String>), Box<dyn std::error::Error>> {
    let user = person(state, false).await?;
    let core = state.core().await?;
    let name = aether_core::access::visitor::record_id_string(&user);
    let secret = mfa::new_secret();
    mfa::begin(&core, state.secrets()?, &name, &secret).await?;
    let earlier = unix_now() - 60;
    let code = format!("{:06}", mfa::totp_at(&secret, earlier / 30));
    let recovery = mfa::confirm(&core, state.secrets()?, &name, &code, earlier).await?;
    Ok((user, secret, recovery))
}

fn code_now(secret: &[u8]) -> String {
    format!("{:06}", mfa::totp_at(secret, unix_now() / 30))
}

/// A challenge for `user` under policy `required`; its raw token.
async fn challenge_for(state: &AppState, org: &str, user: &RecordId) -> Result<String, Box<dyn std::error::Error>> {
    set(state, org, "auth.mfa.policy", json!("required")).await?;
    match sign_in(state, user, Some(org), "local", None).await? {
        SignIn::Challenge { raw_token, .. } => Ok(raw_token),
        SignIn::Session(_) => Err("expected a challenge".into()),
    }
}

async fn challenges_left(state: &AppState, user: &RecordId) -> Result<usize, Box<dyn std::error::Error>> {
    let ids: Vec<RecordId> = state
        .core()
        .await?
        .query("SELECT VALUE id FROM sign_in_challenges WHERE user = $user;")
        .bind(("user", user.clone()))
        .await?
        .check()?
        .take(0)?;
    Ok(ids.len())
}

/// The session a passed challenge gave: it carries the factor time and the challenge cookie is cleared.
async fn assert_session(state: &AppState, answer: &Answer, user: &RecordId) -> TestResult {
    let raw = answer.cookie(SESSION_COOKIE).filter(|v| !v.is_empty()).ok_or("no session cookie")?;
    assert_eq!(answer.cookie(CHALLENGE_COOKIE).as_deref(), Some(""), "the challenge cookie is cleared");
    assert!(answer.cookie("aether_csrf").is_some_and(|v| !v.is_empty()), "the CSRF cookie is rotated");
    let session = aether_orm::find_session_by_token(&*state.core().await?, &raw).await?.ok_or("session not stored")?;
    assert_eq!(&session.user.id, user);
    assert_eq!(session.provider.as_deref(), Some("local"));
    assert!(session.mfa_at_unix.is_some(), "the session records the second factor");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn the_right_code_turns_the_challenge_into_a_session() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, secret, _) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;

    let shown = call(&state, "GET", "/api/auth/mfa/challenge", Some((CHALLENGE_COOKIE, &raw)), None).await?;
    assert_eq!(shown.status, StatusCode::OK);
    assert_eq!(shown.body["need"], "code");
    assert_eq!(shown.body["provider"], "local");
    assert!(shown.body["seconds_left"].as_i64().is_some_and(|s| s > 0 && s <= 300));

    let answer = post_challenge(&state, "verify", &raw, json!({ "code": code_now(&secret) })).await?;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["ok"], true);
    assert_session(&state, &answer, &ann).await?;
    assert_eq!(challenges_left(&state, &ann).await?, 0, "the challenge is used up");
    assert!(audited(&state, &org, &ann).await?.contains(&"mfa:verify".to_string()));
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_recovery_code_passes_the_challenge() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, _, recovery) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;
    let code = recovery[0].to_lowercase();
    assert!(code.contains('-'));
    let answer = post_challenge(&state, "verify", &raw, json!({ "code": code })).await?;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_session(&state, &answer, &ann).await
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_spent_code_cannot_be_replayed_on_a_new_challenge() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, secret, _) = enrolled_person(&state).await?;
    let code = code_now(&secret);
    let first = challenge_for(&state, &org, &ann).await?;
    assert_eq!(post_challenge(&state, "verify", &first, json!({ "code": code })).await?.status, StatusCode::OK);

    let second = challenge_for(&state, &org, &ann).await?;
    let answer = post_challenge(&state, "verify", &second, json!({ "code": code })).await?;
    assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(answer.body["error"], "wrong code");
    assert!(answer.cookie(SESSION_COOKIE).is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_challenge_cookie_is_not_a_session() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, _, _) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;
    let me = call(&state, "GET", "/api/auth/me", Some((CHALLENGE_COOKIE, &raw)), None).await?;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
    // Nor does the challenge token work as a session token.
    let me = call(&state, "GET", "/api/auth/me", Some((SESSION_COOKIE, &raw)), None).await?;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
    Ok(())
}

/// Base32 (RFC 4648, no padding) back to bytes, to read the secret the enrollment shows.
fn from_base32(text: &str) -> Vec<u8> {
    let (mut bits, mut value, mut out) = (0u32, 0u32, Vec::new());
    for c in text.bytes() {
        let digit = match c {
            b'A'..=b'Z' => c - b'A',
            b'2'..=b'7' => c - b'2' + 26,
            _ => continue,
        };
        value = (value << 5) | u32::from(digit);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((value >> bits) as u8);
        }
    }
    out
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn enrollment_through_the_challenge_ends_in_a_session_and_recovery_codes() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let bob = person(&state, false).await?;
    let raw = challenge_for(&state, &org, &bob).await?;

    let shown = call(&state, "GET", "/api/auth/mfa/challenge", Some((CHALLENGE_COOKIE, &raw)), None).await?;
    assert_eq!(shown.body["need"], "enroll");
    // Nothing to verify yet: the factor is not set up.
    let early = post_challenge(&state, "verify", &raw, json!({ "code": "123456" })).await?;
    assert_eq!(early.status, StatusCode::CONFLICT);

    let started = post_challenge(&state, "enroll", &raw, json!({ "account": "bob@example.com" })).await?;
    assert_eq!(started.status, StatusCode::OK, "{}", started.body);
    let secret = from_base32(started.body["secret"].as_str().ok_or("no secret")?);
    assert!(started.body["uri"].as_str().is_some_and(|u| u.starts_with("otpauth://totp/Aether:bob%40example.com?")));

    let answer = post_challenge(&state, "confirm", &raw, json!({ "code": code_now(&secret) })).await?;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["recovery_codes"].as_array().map(Vec::len), Some(10));
    assert_session(&state, &answer, &bob).await?;
    assert_eq!(challenges_left(&state, &bob).await?, 0);
    let audit = audited(&state, &org, &bob).await?;
    assert!(audit.contains(&"mfa:enroll".to_string()) && audit.contains(&"mfa:confirm".to_string()), "{audit:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn enrollment_is_refused_when_a_code_is_asked() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, _, _) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;
    assert_eq!(post_challenge(&state, "enroll", &raw, json!({})).await?.status, StatusCode::CONFLICT);
    assert_eq!(post_challenge(&state, "confirm", &raw, json!({ "code": "123456" })).await?.status, StatusCode::CONFLICT);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_expired_or_used_challenge_is_refused() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, secret, _) = enrolled_person(&state).await?;

    // Used: the same cookie a second time.
    let raw = challenge_for(&state, &org, &ann).await?;
    assert_eq!(post_challenge(&state, "verify", &raw, json!({ "code": code_now(&secret) })).await?.status, StatusCode::OK);
    let again = post_challenge(&state, "verify", &raw, json!({ "code": "000000" })).await?;
    assert_eq!(again.status, StatusCode::UNAUTHORIZED);
    assert_eq!(again.body["error"], "sign in again");

    // Expired.
    let raw = challenge_for(&state, &org, &ann).await?;
    state.core().await?.query("UPDATE sign_in_challenges SET expires_at = time::now() - 1s;").await?.check()?;
    let shown = call(&state, "GET", "/api/auth/mfa/challenge", Some((CHALLENGE_COOKIE, &raw)), None).await?;
    assert_eq!(shown.status, StatusCode::UNAUTHORIZED);
    assert_eq!(post_challenge(&state, "verify", &raw, json!({ "code": "000000" })).await?.status, StatusCode::UNAUTHORIZED);

    // No cookie at all.
    let none = call(&state, "GET", "/api/auth/mfa/challenge", None, None).await?;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn wrong_codes_count_down_and_then_end_the_challenge() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, secret, _) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;
    let wrong = if code_now(&secret) == "000000" { "111111" } else { "000000" };

    let mut left = Vec::new();
    for _ in 0..aether_orm::CHALLENGE_ATTEMPTS {
        let answer = post_challenge(&state, "verify", &raw, json!({ "code": wrong })).await?;
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", answer.body);
        left.push(answer.body["attempts_left"].as_i64().ok_or("no attempts_left")?);
    }
    assert_eq!(left, [4, 3, 2, 1, 0]);
    // All allowed attempts are used up, so even the right code now ends the challenge.
    let last = post_challenge(&state, "verify", &raw, json!({ "code": code_now(&secret) })).await?;
    assert_eq!(last.status, StatusCode::UNAUTHORIZED);
    assert_eq!(challenges_left(&state, &ann).await?, 0);
    assert!(audited(&state, &org, &ann).await?.contains(&"mfa:refused".to_string()));
    Ok(())
}

// --- Sessions without a factor, once the organization asks for one (`identify`) --------------------------------------

use aether_core::access::identity::{IdentityError, identify};

/// `person`, as a member of `org` (registered as an organization), with a session there.
async fn member_session(state: &AppState, org: &str, enrolled: bool, mfa_verified: bool) -> Result<String, Box<dyn std::error::Error>> {
    let user = person(state, enrolled).await?;
    let core = state.core().await?;
    core.query(
        "IF (SELECT VALUE id FROM org_databases WHERE db_name = $org) = [] { CREATE org_databases SET db_name = $org }; \
         CREATE organization_users SET organization_id = $member_of, user_id = $user;",
    )
    .bind(("org", org.to_string()))
    .bind(("member_of", format!("organizations:{org}")))
    .bind(("user", aether_core::access::visitor::record_id_string(&user)))
    .await?
    .check()?;
    Ok(aether_orm::create_session(&core, user, "local", Some(org.to_string()), 1, mfa_verified).await?.raw_token)
}

async fn identify_with(state: &AppState, raw: &str) -> Result<aether_core::access::identity::Identity, IdentityError> {
    let mut headers = HeaderMap::new();
    headers.insert(axum::http::header::COOKIE, format!("{SESSION_COOKIE}={raw}").parse().expect("cookie header"));
    identify(state, &headers, None, &"/api/x".parse().expect("uri")).await
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_session_without_a_factor_is_refused_once_the_policy_requires_one() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("optional")).await?;
    let plain = member_session(&state, &org, false, false).await?;
    let verified = member_session(&state, &org, true, true).await?;
    let enrolled_unverified = member_session(&state, &org, true, false).await?;
    assert!(identify_with(&state, &plain).await?.session.is_some(), "optional, no factor: allowed");
    assert!(matches!(identify_with(&state, &enrolled_unverified).await, Err(IdentityError::MfaRequired)), "optional with a factor asks for it");

    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    assert!(matches!(identify_with(&state, &plain).await, Err(IdentityError::MfaRequired)));
    assert!(identify_with(&state, &verified).await?.session.is_some(), "a session that gave a factor is allowed");

    set(&state, &org, "auth.mfa.policy", json!("off")).await?;
    assert!(identify_with(&state, &enrolled_unverified).await?.session.is_some(), "off never asks");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_unreadable_policy_refuses_a_session_without_a_factor() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let raw = member_session(&state, &org, false, false).await?;
    // The organization's database goes away: reading its settings fails.
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{}", std::env::var("AETHER_TEST_DB")?)).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    db.query(format!("REMOVE NAMESPACE `{NAMESPACE}_{org}`;")).await?.check()?;
    let refused = identify_with(&state, &raw).await;
    assert!(matches!(refused, Err(IdentityError::MfaCheck(_))), "a policy that cannot be read must not let the session in: {refused:?}");
    Ok(())
}

#[tokio::test]
async fn the_refusal_tells_the_web_app_to_sign_in_again() -> TestResult {
    use aether_core::access::identity::{MFA_SIGN_IN_AGAIN, mark_mfa_refusal};
    use axum::response::IntoResponse;
    let read = |response: axum::response::Response| async move {
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        Ok::<Value, Box<dyn std::error::Error>>(serde_json::from_slice(&bytes)?)
    };
    let refused = (StatusCode::FORBIDDEN, axum::Json(json!({ "error": MFA_SIGN_IN_AGAIN }))).into_response();
    assert_eq!(read(mark_mfa_refusal(refused).await).await?, json!({ "error": MFA_SIGN_IN_AGAIN, "mfa": "sign_in_again" }));
    let other = (StatusCode::FORBIDDEN, axum::Json(json!({ "error": "not a member of this organization" }))).into_response();
    assert_eq!(read(mark_mfa_refusal(other).await).await?, json!({ "error": "not a member of this organization" }));
    Ok(())
}
