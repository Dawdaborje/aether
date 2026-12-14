//! Step-up against a real SurrealDB: a signed-in person gives their factor again, and the actions that ask for a recent
//! one refuse them until they have.
//!
//! ```text
//! surreal start memory --user root --pass root --bind 127.0.0.1:18000
//! AETHER_TEST_DB=127.0.0.1:18000 cargo test -p aether_core_api --test step_up -- --ignored --test-threads=1
//! ```

use aether_core::access::identity::SESSION_COOKIE;
use aether_core::access::{mfa, nexus_store::unix_now, visitor::record_id_string};
use aether_core::config_manager::models::AetherConfig;
use aether_core::state::AppState;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root, types::RecordId};
use tower::ServiceExt;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NAMESPACE: &str = "aether_step_up_test";

struct World {
    state: AppState,
    session: String,
    /// The signed-in person's authenticator secret, when they have a factor.
    secret: Option<Vec<u8>>,
    recovery: Vec<String>,
    _dir: tempfile::TempDir,
}

/// A member of a fresh organization, signed in. With `enrolled` they have a factor, given ten minutes ago.
async fn world(enrolled: bool) -> Result<Option<World>, Box<dyn std::error::Error>> {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(None);
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    aether_orm::migrate_core(&db, &format!("{NAMESPACE}_core"), "main").await?;
    let org = format!("org_{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos());
    aether_orm::migrate_org(&db, &format!("{NAMESPACE}_{org}"), "core").await?;

    let dir = tempfile::tempdir()?;
    let mut config = AetherConfig::default();
    config.app_dir = dir.path().to_path_buf();
    config.media = aether_core::config_manager::models::MediaConfig::default_for(dir.path());
    config.security.secret_key = Some("a long test secret key for step-up 123456".into());
    config.tenancy.single_org_db_name = org.clone();
    let state = AppState::with_prefix(db, config, format!("{NAMESPACE}_"), None).await?;

    let core = state.core().await?;
    let key = org.replace("org_", "ann_");
    core.query(
        "CREATE type::record('users', $key) SET username = $key, is_active = true; \
         IF (SELECT VALUE id FROM org_databases WHERE db_name = $org) = [] { CREATE org_databases SET db_name = $org }; \
         CREATE organization_users SET organization_id = $member_of, user_id = $user;",
    )
    .bind(("key", key.clone()))
    .bind(("org", org.clone()))
    .bind(("member_of", format!("organizations:{org}")))
    .bind(("user", format!("users:{key}")))
    .await?
    .check()?;
    let user = RecordId::new("users", key);
    let (mut secret, mut recovery) = (None, Vec::new());
    if enrolled {
        let name = record_id_string(&user);
        let new = mfa::new_secret();
        mfa::begin(&core, state.secrets()?, &name, &new).await?;
        let earlier = unix_now() - 60;
        let code = format!("{:06}", mfa::totp_at(&new, earlier / 30));
        recovery = mfa::confirm(&core, state.secrets()?, &name, &code, earlier).await?;
        secret = Some(new);
    }
    let session = aether_orm::create_session(&core, user, "local", Some(org.clone()), 1, enrolled).await?.raw_token;
    core.query("UPDATE sessions SET mfa_at = time::now() - 10m WHERE mfa_at != NONE;").await?.check()?;
    Ok(Some(World { state, session, secret, recovery, _dir: dir }))
}

impl World {
    async fn post(&self, path: &str, auth: (header::HeaderName, String), body: Value) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
        let app: Router = aether_core_api::mfa_api::routes()
            .merge(aether_core_api::api_tokens_api::routes())
            .merge(aether_core_api::exports_api::routes())
            .merge(aether_core_api::org_admin_api::routes())
            .with_state(self.state.clone());
        let request = Request::builder()
            .method(if path.starts_with("/api/ui/exports/") { "GET" } else { "POST" })
            .uri(path)
            .header(auth.0, auth.1)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))?;
        let response = app.oneshot(request).await?;
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024).await?;
        Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }

    fn cookie(&self) -> (header::HeaderName, String) {
        (header::COOKIE, format!("{SESSION_COOKIE}={}", self.session))
    }

    async fn step_up(&self, code: &str) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
        self.post("/api/auth/mfa/step-up", self.cookie(), json!({ "code": code })).await
    }

    fn code_now(&self) -> String {
        format!("{:06}", mfa::totp_at(self.secret.as_deref().expect("enrolled"), unix_now() / 30))
    }

    async fn make_token(&self) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
        self.post("/api/ui/tokens", self.cookie(), json!({ "name": "ci", "scopes": {} })).await
    }
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_token_takes_a_factor_given_just_now() -> TestResult {
    let Some(world) = world(true).await? else { return Ok(()) };
    let (status, body) = world.make_token().await?;
    assert_eq!((status, &body["error"]["mfa"]), (StatusCode::FORBIDDEN, &json!("step_up")), "{body}");

    let (status, body) = world.step_up(&world.code_now()).await?;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = world.make_token().await?;
    assert!(!matches!(status, StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED), "{status} {body}");

    // Older than five minutes counts for nothing.
    let core = world.state.core().await?;
    core.query("UPDATE sessions SET mfa_at = time::now() - 301s;").await?.check()?;
    aether_core::session_cache::invalidate_token(&world.state.cache, &world.session);
    let (status, body) = world.make_token().await?;
    assert_eq!((status, &body["error"]["mfa"]), (StatusCode::FORBIDDEN, &json!("step_up")), "{body}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn downloads_and_member_passwords_ask_again_once_the_factor_is_old() -> TestResult {
    let Some(world) = world(true).await? else { return Ok(()) };
    for path in [
        "/api/ui/exports/some_job",
        "/api/ui/organizations/some_org/members/users:someone/password",
        "/api/ui/organizations/some_org/members/users:someone/password-reset",
    ] {
        let (status, body) = world.post(path, world.cookie(), json!({ "password": "a-long-password-1" })).await?;
        assert_eq!((status, &body["error"]["mfa"]), (StatusCode::FORBIDDEN, &json!("step_up")), "{path}: {body}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_person_without_a_factor_must_enrol_before_making_a_token() -> TestResult {
    let Some(world) = world(false).await? else { return Ok(()) };
    let (status, body) = world.make_token().await?;
    assert_eq!((status, &body["error"]["mfa"]), (StatusCode::FORBIDDEN, &json!("enroll")), "{body}");
    let (status, body) = world.step_up("000000").await?;
    assert_eq!((status, &body["error"]["mfa"]), (StatusCode::FORBIDDEN, &json!("enroll")), "{body}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_token_cannot_step_up_and_a_recovery_code_steps_up_once() -> TestResult {
    let Some(world) = world(true).await? else { return Ok(()) };
    let bearer = (header::AUTHORIZATION, "Bearer aet_not_a_session".to_string());
    let (status, body) = world.post("/api/auth/mfa/step-up", bearer, json!({ "code": world.code_now() })).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");

    let code = world.recovery[0].clone();
    assert_eq!(world.step_up(&code).await?.0, StatusCode::OK);
    assert_eq!(world.step_up(&code).await?.0, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(())
}
