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
         UPSERT gl_settings_items:auth_mfa_trust SET label = 'trust', s_key = 'auth.mfa.trust_provider_mfa', s_value = false, is_secret = false; \
         UPSERT gl_settings_items:auth_mfa_roles SET label = 'roles', s_key = 'auth.mfa.required_roles', s_value = ['org_admin'], is_secret = false; \
         UPSERT gl_settings_items:auth_mfa_remember SET label = 'remember', s_key = 'auth.mfa.remember_days', s_value = 0, is_secret = false; \
         UPSERT gl_settings_items:auth_mfa_grace SET label = 'grace', s_key = 'auth.mfa.grace_days', s_value = 0, is_secret = false;",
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
    let mut request = Request::builder().method(method).uri(path).header(header::HOST, "localhost");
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
    assert_eq!(last.body["reason"], "attempts", "{}", last.body);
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

// --- Roles, and what changes a factor ----------------------------------------------------------------------------

/// Make `user` a holder of `role` in `org`.
async fn grant(state: &AppState, org: &str, user: &RecordId, role: &str) -> TestResult {
    let db = state.org(org).await?;
    aether_core::roles::ensure_system_roles(&db).await?;
    db.query(
        "LET $member = (CREATE org_users SET core_user_id = $user)[0].id; \
         CREATE org_user_roles SET org_user = $member, role = (SELECT VALUE id FROM roles WHERE name = $role)[0];",
    )
    .bind(("user", aether_core::access::visitor::record_id_string(user)))
    .bind(("role", role.to_string()))
    .await?
    .check()?;
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_administrator_without_a_factor_is_asked_under_required_for_roles() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required_for_roles")).await?;

    let admin = person(&state, false).await?;
    grant(&state, &org, &admin, "org_admin").await?;
    assert_eq!(need(&sign_in(&state, &admin, Some(&org), "local", None).await?), Some("enroll"));

    let member = person(&state, false).await?;
    assert_eq!(need(&sign_in(&state, &member, Some(&org), "local", None).await?), None);

    // The owner counts as `org_admin` with no role row.
    let owner = person(&state, false).await?;
    state
        .core()
        .await?
        .query("CREATE organizations SET db_name = $org, name = $org, slug = $org, owner_user_id = $owner;")
        .bind(("org", org.clone()))
        .bind(("owner", aether_core::access::visitor::record_id_string(&owner)))
        .await?
        .check()?;
    assert_eq!(need(&sign_in(&state, &owner, Some(&org), "local", None).await?), Some("enroll"));
    Ok(())
}

/// A role list that cannot be read refuses rather than reading as `optional`.
#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_unreadable_role_list_refuses() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required_for_roles")).await?;
    let member = person(&state, false).await?;
    state
        .org(&org)
        .await?
        .query("CREATE settings_items SET label = 'roles', s_key = 'auth.mfa.required_roles', s_value = 7, is_secret = false;")
        .await?
        .check()?;
    assert!(sign_in(&state, &member, Some(&org), "local", None).await.is_err());
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_policy_sign_in_could_not_act_on_is_not_saved() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    assert!(set(&state, &org, "auth.mfa.policy", json!("requird")).await.is_err());
    assert!(set(&state, &org, "auth.mfa.required_roles", json!("org_admin")).await.is_err());
    set(&state, &org, "auth.mfa.required_roles", json!(["org_admin"])).await
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_factor_confirmed_or_removed_is_seen_at_once() -> TestResult {
    let Some((state, _org, _dir)) = installation().await? else { return Ok(()) };
    let ann = person(&state, false).await?;
    let name = aether_core::access::visitor::record_id_string(&ann);
    let core = state.core().await?;
    let has = async || mfa::has_confirmed_factor(&state.cache, &core, &name).await;
    assert!(!has().await?);

    let secret = mfa::new_secret();
    mfa::begin(&core, state.secrets()?, &name, &secret).await?;
    mfa::confirm(&core, state.secrets()?, &name, &code_now(&secret), unix_now()).await?;
    mfa::forget_factor(&state.cache, &name);
    assert!(has().await?);

    mfa::remove(&core, &name).await?;
    mfa::forget_factor(&state.cache, &name);
    assert!(!has().await?);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_recovery_code_given_back_works_again() -> TestResult {
    let Some((state, _org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, _, recovery) = enrolled_person(&state).await?;
    let name = aether_core::access::visitor::record_id_string(&ann);
    let core = state.core().await?;
    let spend = async || mfa::verify(&core, state.secrets().expect("secrets"), &name, &recovery[0], unix_now()).await;
    assert!(spend().await?.is_ok());
    assert!(spend().await?.is_err());
    mfa::give_back_recovery(&core, &name, &recovery[0]).await?;
    assert!(spend().await?.is_ok());
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_factor_removed_mid_sign_in_ends_the_challenge() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, secret, _) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;
    let core = state.core().await?;
    mfa::remove(&core, &aether_core::access::visitor::record_id_string(&ann)).await?;

    let answer = post_challenge(&state, "verify", &raw, json!({ "code": code_now(&secret) })).await?;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{}", answer.body);
    assert_eq!(challenges_left(&state, &ann).await?, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_password_alone_never_makes_a_verified_session() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let ann = person(&state, true).await?;
    for provider in ["local", "magic_link", "oidc"] {
        let outcome = sign_in(&state, &ann, Some(&org), provider, None).await?;
        assert_eq!(need(&outcome), Some("code"), "{provider}");
    }
    assert_eq!(sessions_of(&state, &ann).await?, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_recovery_code_works_once() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, _, recovery) = enrolled_person(&state).await?;
    let code = json!({ "code": recovery[0] });
    let first = challenge_for(&state, &org, &ann).await?;
    assert_eq!(post_challenge(&state, "verify", &first, code.clone()).await?.status, StatusCode::OK);
    let second = challenge_for(&state, &org, &ann).await?;
    let answer = post_challenge(&state, "verify", &second, code).await?;
    assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(answer.cookie(SESSION_COOKIE).is_none());
    Ok(())
}

// --- Trusted devices and grace days ----------------------------------------------------------------------------------

use aether_core::access::{trusted_devices, visitor::record_id_string};

const AGENT: &str = "test-browser";

fn browser(raw: &str, agent: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let cookie = format!("{}={raw}", trusted_devices::COOKIE);
    headers.insert(axum::http::header::COOKIE, cookie.parse().expect("cookie header"));
    headers.insert(axum::http::header::USER_AGENT, agent.parse().expect("agent header"));
    headers
}

async fn sign_in_from(state: &AppState, user: &RecordId, org: &str, headers: &HeaderMap) -> Result<SignIn, Box<dyn std::error::Error>> {
    let core = state.core().await?;
    Ok(finish_sign_in(state, &core, user.clone(), Some(org.to_string()), "local", None, headers).await?)
}

async fn run(state: &AppState, query: &str, user: &str) -> TestResult {
    state.core().await?.query(query).bind(("user", user.to_string())).await?.check()?;
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_trusted_device_skips_the_code_but_is_not_a_recent_factor() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    set(&state, &org, "auth.mfa.remember_days", json!(30)).await?;
    let (ann, bob) = (person(&state, true).await?, person(&state, true).await?);
    let core = state.core().await?;
    let name = record_id_string(&ann);
    let raw = trusted_devices::trust(&core, &name, Some(AGENT)).await?;
    run(&state, "UPDATE trusted_devices SET mfa_at = time::now() - 2d WHERE user = $user;", &name).await?;

    let outcome = sign_in_from(&state, &ann, &org, &browser(&raw, AGENT)).await?;
    let SignIn::Session(session) = outcome else { panic!("a trusted browser is not asked for a code") };
    let valid = aether_core::session_cache::session_from_token(&state.cache, &core, &session.raw_token).await?.expect("session");
    let at = valid.mfa_at_unix.expect("the session counts as having given a factor");
    let age = aether_core::access::nexus_store::unix_now() as i64 - at;
    assert!(age > 86_400, "stamped with when the code was given, not now: {age}");

    assert_eq!(need(&sign_in_from(&state, &bob, &org, &browser(&raw, AGENT)).await?), Some("code"), "another person");
    assert_eq!(need(&sign_in_from(&state, &ann, &org, &browser(&raw, "other")).await?), Some("code"), "another browser");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn trust_ends_with_the_password_the_factor_the_days_and_the_person() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    set(&state, &org, "auth.mfa.remember_days", json!(30)).await?;
    let ann = person(&state, true).await?;
    let core = state.core().await?;
    let name = record_id_string(&ann);
    for change in [
        "UPDATE type::record($user) SET hashed_password = 'new';",
        "UPDATE user_factors SET secret_enc = 'other' WHERE user = $user;",
        "UPDATE trusted_devices SET mfa_at = time::now() - 31d WHERE user = $user;",
    ] {
        let raw = trusted_devices::trust(&core, &name, Some(AGENT)).await?;
        assert_eq!(need(&sign_in_from(&state, &ann, &org, &browser(&raw, AGENT)).await?), None, "before: {change}");
        run(&state, change, &name).await?;
        assert_eq!(need(&sign_in_from(&state, &ann, &org, &browser(&raw, AGENT)).await?), Some("code"), "after: {change}");
    }

    let raw = trusted_devices::trust(&core, &name, Some(AGENT)).await?;
    assert_eq!(trusted_devices::count(&core, &name).await?, 4);
    set(&state, &org, "auth.mfa.remember_days", json!(0)).await?;
    assert_eq!(need(&sign_in_from(&state, &ann, &org, &browser(&raw, AGENT)).await?), Some("code"), "switched off");
    set(&state, &org, "auth.mfa.remember_days", json!(30)).await?;
    trusted_devices::forget(&core, &name).await?;
    assert_eq!(need(&sign_in_from(&state, &ann, &org, &browser(&raw, AGENT)).await?), Some("code"), "forgotten");

    for bad in [json!(91), json!(-1), json!("30")] {
        assert!(set(&state, &org, "auth.mfa.remember_days", bad.clone()).await.is_err(), "{bad}");
        assert!(set(&state, &org, "auth.mfa.grace_days", bad.clone()).await.is_err(), "{bad}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_new_member_within_grace_is_not_refused() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    set(&state, &org, "auth.mfa.grace_days", json!(7)).await?;
    let raw = member_session(&state, &org, false, false).await?;
    let user = record_id_string(&identify_with(&state, &raw).await?.session.expect("within grace").user.id);
    assert_eq!(trusted_devices::grace_days_left(&state, std::slice::from_ref(&org), &user).await?, Some(7));

    let outsider = record_id_string(&person(&state, false).await?);
    assert_eq!(trusted_devices::grace_days_left(&state, std::slice::from_ref(&org), &outsider).await?, None);

    run(&state, "UPDATE organization_users SET date_created = time::now() - 8d WHERE user_id = $user;", &user).await?;
    assert!(matches!(identify_with(&state, &raw).await, Err(IdentityError::MfaRequired)), "grace is over");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn verify_with_remember_sets_the_cookie() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.remember_days", json!(14)).await?;
    let (ann, secret, _) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;

    let asked = call(&state, "GET", "/api/auth/mfa/challenge", Some((CHALLENGE_COOKIE, &raw)), None).await?;
    assert_eq!(asked.body["remember_days"], 14, "{}", asked.body);

    let answer = post_challenge(&state, "verify", &raw, json!({ "code": code_now(&secret), "remember": true })).await?;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let trusted = answer.cookie(trusted_devices::COOKIE).filter(|v| !v.is_empty()).expect("the trust cookie");
    let header = answer.cookies.iter().find(|c| c.starts_with(trusted_devices::COOKIE)).expect("header");
    for part in ["HttpOnly", "SameSite=Lax", "Path=/api/auth", "Max-Age=1209600"] {
        assert!(header.contains(part), "{header}");
    }
    let core = state.core().await?;
    let since = trusted_devices::trusted_since(&core, &record_id_string(&ann), &trusted, None, 14).await?;
    assert!(since.is_some(), "the cookie's value is the trusted one");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn verify_does_not_trust_when_not_asked_or_not_allowed() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, secret, _) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;
    let answer = post_challenge(&state, "verify", &raw, json!({ "code": code_now(&secret), "remember": true })).await?;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.cookie(trusted_devices::COOKIE), None, "remember_days is 0");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn skip_signs_in_only_within_grace() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    set(&state, &org, "auth.mfa.grace_days", json!(7)).await?;
    let ann = person(&state, false).await?;
    let name = record_id_string(&ann);
    run(&state, &format!("CREATE organization_users SET organization_id = 'organizations:{org}', user_id = $user;"), &name).await?;

    let raw = challenge_for(&state, &org, &ann).await?;
    let asked = call(&state, "GET", "/api/auth/mfa/challenge", Some((CHALLENGE_COOKIE, &raw)), None).await?;
    assert_eq!(asked.body["grace_days_left"], 7, "{}", asked.body);
    let answer = post_challenge(&state, "skip", &raw, json!({})).await?;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert!(answer.cookie(SESSION_COOKIE).is_some_and(|v| !v.is_empty()));
    assert_eq!(challenges_left(&state, &ann).await?, 0);

    run(&state, "UPDATE organization_users SET date_created = time::now() - 8d WHERE user_id = $user;", &name).await?;
    let raw = challenge_for(&state, &org, &ann).await?;
    let refused = post_challenge(&state, "skip", &raw, json!({})).await?;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert_eq!(challenges_left(&state, &ann).await?, 1, "the challenge is still there to set a factor up");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_person_with_a_factor_cannot_skip() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    set(&state, &org, "auth.mfa.grace_days", json!(7)).await?;
    let (ann, _, _) = enrolled_person(&state).await?;
    let raw = challenge_for(&state, &org, &ann).await?;
    let refused = post_challenge(&state, "skip", &raw, json!({})).await?;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    assert_eq!(sessions_of(&state, &ann).await?, 0);
    Ok(())
}

// --- Passkeys ---------------------------------------------------------------------------------------------------------

use p256::ecdsa::signature::Signer;
use p256::pkcs8::EncodePublicKey;
use sha2::Digest;

const UP: u8 = 0x01;
const UV: u8 = 0x04;
const AT: u8 = 0x40;

fn b64(bytes: &[u8]) -> String {
    base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, bytes)
}

/// A software authenticator holding one passkey for `localhost`.
struct Device {
    key: p256::ecdsa::SigningKey,
    id: Vec<u8>,
}

impl Device {
    fn new(seed: u8) -> Self {
        Self { key: p256::ecdsa::SigningKey::from_bytes(&[seed; 32].into()).expect("key"), id: unique(&format!("cred{seed}")).into_bytes() }
    }

    fn data(&self, flags: u8, counter: u32) -> Vec<u8> {
        let mut data = sha2::Sha256::digest(b"localhost").to_vec();
        data.push(flags);
        data.extend_from_slice(&counter.to_be_bytes());
        data
    }

    fn client(kind: &str, challenge: &Value, origin: &str) -> Vec<u8> {
        json!({ "type": kind, "challenge": challenge, "origin": origin }).to_string().into_bytes()
    }

    fn create(&self, challenge: &Value) -> Value {
        let mut data = self.data(UP | UV | AT, 0);
        data.extend_from_slice(&[0; 16]);
        data.extend_from_slice(&(self.id.len() as u16).to_be_bytes());
        data.extend_from_slice(&self.id);
        json!({
            "label": "test key",
            "client_data_json": b64(&Self::client("webauthn.create", challenge, "http://localhost")),
            "authenticator_data": b64(&data),
            "public_key": b64(self.key.verifying_key().to_public_key_der().expect("der").as_bytes()),
            "alg": -7,
        })
    }

    fn get_from(&self, challenge: &Value, flags: u8, counter: u32, origin: &str) -> Value {
        let (client, data) = (Self::client("webauthn.get", challenge, origin), self.data(flags, counter));
        let mut message = data.clone();
        message.extend_from_slice(&sha2::Sha256::digest(&client));
        let signature: p256::ecdsa::Signature = self.key.sign(&message);
        json!({
            "credential_id": b64(&self.id),
            "client_data_json": b64(&client),
            "authenticator_data": b64(&data),
            "signature": b64(signature.to_der().as_bytes()),
        })
    }

    fn get(&self, challenge: &Value) -> Value {
        self.get_from(challenge, UP | UV, 0, "http://localhost")
    }
}

async fn as_person(state: &AppState, session: &str, path: &str, body: Value) -> Result<Answer, Box<dyn std::error::Error>> {
    call(state, "POST", &format!("/api/auth/mfa/passkeys{path}"), Some((SESSION_COOKIE, session)), Some(body)).await
}

/// A member with one passkey and nothing else: their record, a session, the device and the recovery codes.
async fn passkey_person(state: &AppState, org: &str, seed: u8) -> Result<(RecordId, String, Device, Vec<String>), Box<dyn std::error::Error>> {
    let session = member_session(state, org, false, false).await?;
    let user = aether_orm::find_session_by_token(&*state.core().await?, &session).await?.ok_or("session")?.user.id;
    let device = Device::new(seed);
    let options = as_person(state, &session, "/options", json!({})).await?;
    assert_eq!(options.status, StatusCode::OK, "{}", options.body);
    let added = as_person(state, &session, "", device.create(&options.body["challenge"])).await?;
    assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    let codes = added.body["recovery_codes"].as_array().ok_or("recovery codes")?;
    Ok((user, session, device, codes.iter().filter_map(|c| c.as_str().map(str::to_string)).collect()))
}

async fn passkey_challenge(state: &AppState, raw: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let options = post_challenge(state, "passkey/options", raw, json!({})).await?;
    assert_eq!(options.status, StatusCode::OK, "{}", options.body);
    Ok(options.body["challenge"].clone())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_passkey_is_the_second_step_and_its_answer_works_once() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, _, device, recovery) = passkey_person(&state, &org, 3).await?;
    let (_, _, strangers, _) = passkey_person(&state, &org, 4).await?;
    let SignIn::Challenge { raw_token, need } = sign_in(&state, &ann, Some(&org), "local", None).await? else { panic!("a passkey is a factor") };
    assert_eq!(need, "code");
    let asked = call(&state, "GET", "/api/auth/mfa/challenge", Some((CHALLENGE_COOKIE, &raw_token)), None).await?;
    assert_eq!((&asked.body["passkey"], &asked.body["app"]), (&json!(true), &json!(false)), "{}", asked.body);

    let challenge = passkey_challenge(&state, &raw_token).await?;
    let refused = post_challenge(&state, "passkey/verify", &raw_token, strangers.get(&challenge)).await?;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "another person's passkey: {}", refused.body);
    let challenge = passkey_challenge(&state, &raw_token).await?;
    let refused = post_challenge(&state, "passkey/verify", &raw_token, device.get_from(&challenge, UP, 0, "http://evil.test")).await?;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "another origin: {}", refused.body);
    let challenge = passkey_challenge(&state, &raw_token).await?;
    let answer = device.get_from(&challenge, UP, 0, "http://localhost");
    let passed = post_challenge(&state, "passkey/verify", &raw_token, answer.clone()).await?;
    assert_eq!(passed.status, StatusCode::OK, "{}", passed.body);
    assert_session(&state, &passed, &ann).await?;

    let SignIn::Challenge { raw_token, .. } = sign_in(&state, &ann, Some(&org), "local", None).await? else { panic!("challenge") };
    let replayed = post_challenge(&state, "passkey/verify", &raw_token, answer).await?;
    assert_eq!(replayed.status, StatusCode::UNPROCESSABLE_ENTITY, "the same answer again: {}", replayed.body);

    let recovered = post_challenge(&state, "verify", &raw_token, json!({ "code": recovery[0] })).await?;
    assert_eq!(recovered.status, StatusCode::OK, "a recovery code, with no app: {}", recovered.body);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_passkey_alone_signs_in_only_when_it_checked_the_person() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, _, device, _) = passkey_person(&state, &org, 5).await?;
    let sign_in_with = async |answer: Value| call(&state, "POST", "/api/auth/passkey/sign-in", None, Some(answer)).await;
    let options = async || call(&state, "POST", "/api/auth/passkey/options", None, Some(json!({}))).await;

    let unverified = device.get_from(&options().await?.body["challenge"], UP, 0, "http://localhost");
    assert_eq!(sign_in_with(unverified).await?.status, StatusCode::UNPROCESSABLE_ENTITY);
    let passed = sign_in_with(device.get(&options().await?.body["challenge"])).await?;
    assert_eq!(passed.status, StatusCode::OK, "{}", passed.body);
    let raw = passed.cookie(SESSION_COOKIE).ok_or("no session cookie")?;
    let session = aether_orm::find_session_by_token(&*state.core().await?, &raw).await?.ok_or("session")?;
    assert_eq!(session.user.id, ann);
    assert!(session.mfa_at_unix.is_some(), "it counts as a factor");

    run(&state, "UPDATE type::record($user) SET is_active = false;", &record_id_string(&ann)).await?;
    assert_eq!(sign_in_with(device.get(&options().await?.body["challenge"])).await?.status, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn passkeys_change_only_after_a_recent_factor_and_the_last_required_one_stays() -> TestResult {
    let Some((state, org, _dir)) = installation().await? else { return Ok(()) };
    let (ann, session, device, _) = passkey_person(&state, &org, 6).await?;
    let id = b64(&device.id);
    run(&state, "UPDATE sessions SET mfa_at = time::now() - 1h WHERE user = type::record($user);", &record_id_string(&ann)).await?;
    aether_core::session_cache::invalidate_token(&state.cache, &session);
    for path in ["/options", "/remove"] {
        let refused = as_person(&state, &session, path, if path == "/remove" { json!({ "id": id }) } else { json!({}) }).await?;
        assert_eq!((refused.status, &refused.body["error"]["mfa"]), (StatusCode::FORBIDDEN, &json!("step_up")), "{path}: {}", refused.body);
    }

    let options = as_person(&state, &session, "/assert-options", json!({})).await?;
    let stepped = as_person(&state, &session, "/step-up", device.get(&options.body["challenge"])).await?;
    assert_eq!(stepped.status, StatusCode::OK, "{}", stepped.body);
    set(&state, &org, "auth.mfa.policy", json!("required")).await?;
    let kept = as_person(&state, &session, "/remove", json!({ "id": id })).await?;
    assert_eq!(kept.status, StatusCode::FORBIDDEN, "the last factor: {}", kept.body);
    set(&state, &org, "auth.mfa.policy", json!("optional")).await?;
    let removed = as_person(&state, &session, "/remove", json!({ "id": id })).await?;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.body);
    assert_eq!(need(&sign_in(&state, &ann, Some(&org), "local", None).await?), None, "no factor left");
    let core = state.core().await?;
    assert_eq!(mfa::recovery_left(&core, &record_id_string(&ann)).await?, 0);
    Ok(())
}

// --- Sign-in through the organization's OpenID Connect provider ---

use aether_auth_bridge::ExternalIdentity;
use aether_authentication::sso::{self, Refused, Rules};

/// `installation` with the organization registered, as sign-in through a provider needs.
async fn sso_installation() -> Result<Option<(AppState, String, tempfile::TempDir)>, Box<dyn std::error::Error>> {
    let Some((state, org, dir)) = installation().await? else { return Ok(None) };
    state
        .core()
        .await?
        .query("CREATE type::record('organizations', $org) SET name = $org, db_name = $org;")
        .bind(("org", org.clone()))
        .await?
        .check()?;
    Ok(Some((state, org, dir)))
}

fn claimed(sub: &str, email: &str, verified: bool, groups: &[&str]) -> ExternalIdentity {
    ExternalIdentity {
        provider: "oidc:https://id.test".into(),
        provider_user_id: sub.into(),
        email: Some(email.into()),
        display_name: Some("Ann".into()),
        access_token: None,
        refresh_token: None,
        raw_claims: Some(json!({ "email_verified": verified, "groups": groups })),
    }
}

async fn roles_in(state: &AppState, org: &str, user: &RecordId) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let db = state.org(org).await?;
    Ok(aether_core::roles::roles_of(&db, &aether_core::access::visitor::record_id_string(user)).await?)
}

/// An account with this address, a member of `org` when asked.
async fn with_email(state: &AppState, org: Option<&str>) -> Result<(RecordId, String), Box<dyn std::error::Error>> {
    let user = person(state, false).await?;
    let email = format!("{}@x.test", unique("mail"));
    state.core().await?.query("UPDATE $user SET email = $email;").bind(("user", user.clone())).bind(("email", email.clone())).await?.check()?;
    if let Some(org) = org {
        let id = aether_core::access::visitor::record_id_string(&user);
        aether_core::org_admin::assign_user_by_id(state.databases(), &id, "Ann", org).await?;
        aether_core::org_admin::mark_made_for(state.databases(), org, &id).await?;
    }
    Ok((user, email))
}

#[tokio::test]
#[ignore]
async fn groups_give_roles_and_take_them_back() -> TestResult {
    let Some((state, org, _dir)) = sso_installation().await? else { return Ok(()) };
    let org_ref = org_ref(&org);
    let rules = Rules { group_roles: "staff=member, leads=user_manager".into(), ..Rules::default() };
    let sub = unique("sub");
    let email = format!("{sub}@x.test");

    let refused = sso::admit(&state, &org_ref, true, &rules, &claimed(&sub, &email, true, &["other"])).await;
    assert!(matches!(refused, Err(Refused::NoRole)), "{refused:?}");
    let mut left = state.core().await?.query("SELECT VALUE email FROM users WHERE email = $email;").bind(("email", email.clone())).await?;
    assert!(left.take::<Vec<String>>(0)?.is_empty(), "a refused person gets no account");

    let user = sso::admit(&state, &org_ref, true, &rules, &claimed(&sub, &email, true, &["leads"])).await.map_err(|e| format!("{e:?}"))?;
    assert!(roles_in(&state, &org, &user).await?.contains(&"user_manager".to_string()));
    let again = sso::admit(&state, &org_ref, true, &rules, &claimed(&sub, &email, true, &["staff"])).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(again, user);
    assert!(!roles_in(&state, &org, &user).await?.contains(&"user_manager".to_string()));

    // A default role admits anyone the provider vouches for.
    let open = Rules { default_role: "member".into(), ..Rules::default() };
    let other = unique("sub");
    sso::admit(&state, &org_ref, true, &open, &claimed(&other, &format!("{other}@x.test"), false, &[])).await.map_err(|e| format!("{e:?}"))?;
    Ok(())
}

#[tokio::test]
#[ignore]
async fn an_existing_account_is_taken_only_by_a_verified_address_of_a_plain_member() -> TestResult {
    let Some((state, org, _dir)) = sso_installation().await? else { return Ok(()) };
    let here = org_ref(&org);
    let open = Rules { default_role: "member".into(), ..Rules::default() };
    let try_it = async |own: bool, email: &str, verified: bool| {
        sso::admit(&state, &here, own, &open, &claimed(&unique("sub"), email, verified, &[])).await
    };

    let (member, email) = with_email(&state, Some(&org)).await?;
    let unverified = try_it(true, &email, false).await;
    assert!(matches!(unverified, Err(Refused::OtherAccount)), "{unverified:?}");
    assert_eq!(try_it(true, &email, true).await.map_err(|e| format!("{e:?}"))?, member);

    let (_, stranger) = with_email(&state, None).await?;
    let outside = try_it(true, &stranger, true).await;
    assert!(matches!(outside, Err(Refused::OtherAccount)), "not a member: {outside:?}");

    for (what, query) in [
        ("owner", "UPDATE organizations SET owner_user_id = $id WHERE db_name = $org;"),
        ("developer", "UPDATE organization_users SET is_developer = true WHERE user_id = $id;"),
        ("member elsewhere", "LET $o = (CREATE ONLY organizations SET name = $other, db_name = $other); CREATE organization_users SET organization_id = type::string($o.id), user_id = $id, date_created = time::now();"),
    ] {
        let (user, email) = with_email(&state, Some(&org)).await?;
        state.core().await?.query(query)
            .bind(("id", aether_core::access::visitor::record_id_string(&user)))
            .bind(("org", org.clone()))
            .bind(("other", unique("elsewhere")))
            .await?
            .check()?;
        let taken = try_it(true, &email, true).await;
        assert!(matches!(taken, Err(Refused::OtherAccount)), "{what}: {taken:?}");
    }

    let (gone, email) = with_email(&state, Some(&org)).await?;
    state.core().await?.query("UPDATE organization_users SET deleted_at = time::now() WHERE user_id = $id;")
        .bind(("id", aether_core::access::visitor::record_id_string(&gone)))
        .await?
        .check()?;
    let removed = try_it(true, &email, true).await;
    assert!(matches!(removed, Err(Refused::Removed)), "{removed:?}");
    Ok(())
}

/// A provider that signs `claims` with the nonce it is given, on this machine.
async fn pretend_provider() -> Result<(String, std::sync::Arc<std::sync::Mutex<Value>>), Box<dyn std::error::Error>> {
    use axum::{Json, routing::{get, post}};
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use p256::pkcs8::EncodePrivateKey;

    let secret = p256::SecretKey::from_slice(&[7; 32])?;
    let pem = secret.to_pkcs8_pem(Default::default())?;
    let point = p256::ecdsa::SigningKey::from(&secret).verifying_key().to_encoded_point(false);
    let part = |bytes: Option<&p256::FieldBytes>| URL_SAFE_NO_PAD.encode(bytes.expect("coordinate"));
    let jwks = json!({ "keys": [{ "kty": "EC", "crv": "P-256", "kid": "one", "x": part(point.x()), "y": part(point.y()) }] });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let issuer = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let discovery = json!({ "issuer": issuer, "authorization_endpoint": format!("{issuer}/auth"), "token_endpoint": format!("{issuer}/token"), "jwks_uri": format!("{issuer}/keys") });
    let claims = std::sync::Arc::new(std::sync::Mutex::new(Value::Null));
    let next = claims.clone();
    let router = Router::new()
        .route("/.well-known/openid-configuration", get(move || async move { Json(discovery) }))
        .route("/keys", get(move || async move { Json(jwks) }))
        .route("/token", post(move || async move {
            let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::ES256);
            header.kid = Some("one".into());
            let key = jsonwebtoken::EncodingKey::from_ec_pem(pem.as_bytes()).expect("key");
            let claims = next.lock().expect("lock").clone();
            Json(json!({ "id_token": jsonwebtoken::encode(&header, &claims, &key).expect("token") }))
        }));
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok((issuer, claims))
}

#[tokio::test]
#[ignore]
async fn the_whole_provider_round_trip_ends_in_a_session() -> TestResult {
    let Some((state, org, _dir)) = sso_installation().await? else { return Ok(()) };
    let core = state.core().await?;
    core.query("UPSERT gl_settings_items:auth_enabled_methods SET label = 'methods', s_key = 'auth.enabled_methods', s_value = ['local'], is_secret = false;").await?.check()?;
    aether_core::application::bridge_settings::ensure_bridge_settings(&core, "oidc").await?;
    let (issuer, claims) = pretend_provider().await?;
    for (field, value) in [("issuer", issuer.as_str()), ("client_id", "app"), ("client_secret", "s3cret"), ("default_role", "member")] {
        set(&state, &org, &format!("bridge.oidc.{field}"), json!(value)).await?;
    }
    set(&state, &org, "auth.enabled_methods", json!(["local", "oidc"])).await?;

    let get = |path: String, cookie: Option<String>| {
        let mut request = Request::builder().uri(path).header(header::HOST, "localhost");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        app(&state).oneshot(request.body(Body::empty()).expect("request"))
    };
    let methods = get("/api/auth/methods".into(), None).await?;
    let methods: Value = serde_json::from_slice(&axum::body::to_bytes(methods.into_body(), 1 << 20).await?)?;
    assert!(methods["enabled_methods"].as_array().is_some_and(|all| all.contains(&json!("oidc"))), "{methods}");

    let start = get("/api/auth/oauth/oidc/start".into(), None).await?;
    assert_eq!(start.status(), StatusCode::TEMPORARY_REDIRECT);
    let cookie = start.headers()[header::SET_COOKIE].to_str()?.split(';').next().unwrap_or_default().to_string();
    let to = url::Url::parse(start.headers()[header::LOCATION].to_str()?)?;
    let query: std::collections::HashMap<_, _> = to.query_pairs().into_owned().collect();
    let sub = unique("sub");
    let exp = unix_now() + 300;
    *claims.lock().expect("lock") = json!({ "iss": issuer, "aud": "app", "sub": sub, "exp": exp, "nonce": query["nonce"], "email": format!("{sub}@x.test"), "name": "Ann" });

    let back = get(format!("/api/auth/oauth/oidc/callback?code=c&state={}", query["state"]), Some(cookie.clone())).await?;
    let cookies: Vec<_> = back.headers().get_all(header::SET_COOKIE).iter().filter_map(|v| v.to_str().ok()).collect();
    assert_eq!(back.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()), Some("/web/"), "{}", back.status());
    assert!(cookies.iter().any(|c| c.starts_with(&format!("{SESSION_COOKIE}="))), "{cookies:?}");

    // Without the browser's cookie the same answer is nobody's.
    let forged = get(format!("/api/auth/oauth/oidc/callback?code=c&state={}", query["state"]), None).await?;
    assert_eq!(forged.status(), StatusCode::BAD_REQUEST);
    Ok(())
}

// --- SCIM provisioning ---

async fn scim(state: &AppState, org: &str, method: &str, path: &str, token: &str, body: Option<Value>) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let request = Request::builder()
        .method(method)
        .uri(format!("/api/auth/scim/{org}/v2{path}"))
        .header(header::HOST, "localhost")
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    let request = match body {
        Some(body) => request.header(header::CONTENT_TYPE, "application/scim+json").body(Body::from(body.to_string()))?,
        None => request.body(Body::empty())?,
    };
    // Behind the CSRF check, as the server has it.
    let guarded = app(state).layer(axum::middleware::from_fn_with_state(state.clone(), aether_authentication::csrf::csrf_protect));
    let response = guarded.oneshot(request).await?;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
}

#[tokio::test]
#[ignore]
async fn the_provider_creates_disables_and_removes_members() -> TestResult {
    let Some((state, org, _dir)) = sso_installation().await? else { return Ok(()) };
    let core = state.core().await?;
    aether_core::application::bridge_settings::ensure_bridge_settings(&core, "oidc").await?;
    let token = "scim-token-0123456789-0123456789-abcdef";
    set(&state, &org, "bridge.oidc.scim_token", json!(token)).await?;
    set(&state, &org, "bridge.oidc.default_role", json!("user_manager")).await?;
    let (owner, _) = with_email(&state, Some(&org)).await?;
    core.query("UPDATE organizations SET owner_user_id = $id WHERE db_name = $org;")
        .bind(("id", aether_core::access::visitor::record_id_string(&owner)))
        .bind(("org", org.clone()))
        .await?
        .check()?;

    for wrong in ["", "scim-token-0123456789-0123456789-abcdeg", "short"] {
        let (status, _) = scim(&state, &org, "GET", "/Users", wrong, None).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{wrong:?}");
    }
    let (status, _) = scim(&state, "elsewhere", "GET", "/Users", token, None).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let email = format!("{}@x.test", unique("new"));
    let new = json!({ "userName": email, "displayName": "New Person", "active": true });
    let (status, made) = scim(&state, &org, "POST", "/Users", token, Some(new.clone())).await?;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["id"].as_str().ok_or("no id")?.to_string();
    let user = RecordId::new("users", id.clone());
    assert!(roles_in(&state, &org, &user).await?.contains(&"user_manager".to_string()));
    let (status, _) = scim(&state, &org, "POST", "/Users", token, Some(new)).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    let filter = format!("/Users?filter=userName%20eq%20%22{}%22", email.replace('@', "%40"));
    let (_, found) = scim(&state, &org, "GET", &filter, token, None).await?;
    assert_eq!(found["totalResults"], 1, "{found}");

    // Their first sign-in claims the account even when the provider does not call the address verified.
    let signed = sso::admit(&state, &org_ref(&org), true, &Rules::default(), &claimed(&unique("sub"), &email, false, &[])).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(signed, user);
    aether_orm::create_session(&core, user.clone(), "oidc", None, 1, false).await?;
    assert_eq!(sessions_of(&state, &user).await?, 1);

    let disable = json!({ "Operations": [{ "op": "Replace", "path": "active", "value": "False" }] });
    let (status, now) = scim(&state, &org, "PATCH", &format!("/Users/{id}"), token, Some(disable)).await?;
    assert_eq!((status, &now["active"]), (StatusCode::OK, &json!(false)), "{now}");
    let mut live = core.query("SELECT VALUE revoked_at = NONE FROM sessions WHERE user = $user;").bind(("user", user.clone())).await?.check()?;
    assert_eq!(live.take::<Vec<bool>>(0)?, [false], "disabling ends sessions");

    let (status, _) = scim(&state, &org, "DELETE", &format!("/Users/{id}"), token, None).await?;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = scim(&state, &org, "GET", &format!("/Users/{id}"), token, None).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let owner_id = aether_core::access::visitor::record_id_string(&owner);
    let owner_path = format!("/Users/{}", owner_id.trim_start_matches("users:"));
    for (method, body) in [("DELETE", None), ("PATCH", Some(json!({ "active": false })))] {
        let (status, answer) = scim(&state, &org, method, &owner_path, token, body).await?;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method}: {answer}");
    }
    Ok(())
}
