//! Creating one's own account against a real SurrealDB, through the same addresses the web and the app use.
//!
//! ```text
//! surreal start memory --user root --pass root --bind 127.0.0.1:18000
//! AETHER_TEST_DB=127.0.0.1:18000 cargo test -p aether_core_api --test sign_up -- --ignored
//! ```

use aether_core::access::identity::SESSION_COOKIE;
use aether_core::access::nexus_auth::hash;
use aether_core::app_dir::AppDir;
use aether_core::application::settings::set_setting;
use aether_core::chatter::org_ref;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::org_admin::{FirstMember, OrganizationRequest, StorageTarget, create_organization, grant_member_role, soft_kick_member};
use aether_core::sign_up;
use aether_core::state::AppState;
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root};
use tower::ServiceExt;

type Error = Box<dyn std::error::Error>;
type TestResult = Result<(), Error>;

const PASSWORD: &str = "correct horse battery";

/// What the server writes to its log explains a 500, which says nothing itself.
struct Errors;

impl log::Log for Errors {
    fn enabled(&self, at: &log::Metadata<'_>) -> bool {
        at.level() == log::Level::Error
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("{}", record.args());
        }
    }
    fn flush(&self) {}
}

/// One organization, `acme`, owned by `ada`.
struct World {
    state: AppState,
    org: String,
    ada: String,
    _dir: tempfile::TempDir,
}

struct Answer {
    status: StatusCode,
    body: Value,
    session: Option<String>,
}

impl World {
    /// With `mode` in force, or untouched as after an update.
    async fn new(mode: Option<&str>) -> Result<Option<Self>, Error> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let _ = log::set_logger(&Errors).map(|()| log::set_max_level(log::LevelFilter::Error));
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let prefix = format!("aether_sign_up_{:x}_", rand::random::<u64>());
        aether_orm::migrate_core(&db, &format!("{prefix}core"), "main").await?;
        let dir = tempfile::tempdir()?;
        let mut config = AetherConfig::default();
        config.app_dir = dir.path().to_path_buf();
        config.media = MediaConfig::default_for(dir.path());
        config.tenancy.single_org_db_name = "acme".into();
        config.security.secret_key = Some("a long test secret key for sign-up 123456".into());
        let state = AppState::with_prefix(db, config, prefix, None).await?;
        let storage = StorageTarget { app_dir: AppDir::new(dir.path()), media: state.media.backend() };
        let request = OrganizationRequest {
            name: "Acme",
            email: "hello@example.com",
            db_name: None,
            member: FirstMember::User { username: "ada", email: "ada@example.com", password: PASSWORD },
            description: None,
        };
        let org = create_organization(state.databases(), &request, &storage).await?.0;
        assert_eq!(org, "acme");

        // The catalog as seeded, and an email account whose server does not exist.
        let seed: Value = serde_json::from_str(include_str!("../../../seeds/settings/sign_up.json"))?;
        let mut items: Vec<(String, Value)> = seed["groups"][0]["items"]
            .as_array()
            .ok_or("items")?
            .iter()
            .map(|i| (i["s_key"].as_str().unwrap_or_default().to_string(), i["s_value"].clone()))
            .collect();
        items.push(("communications.email.provider".into(), json!("smtp")));
        items.push(("communications.email.from_address".into(), json!("no-reply@example.com")));
        for field in aether_core::messaging::EMAIL_BRIDGES[0].fields().filter(|f| f.required) {
            items.push((format!("bridge.smtp.{}", field.name), json!("127.0.0.1")));
        }
        let core = state.core().await?;
        for (key, value) in items {
            core.query("CREATE gl_settings_items SET label = $key, s_key = $key, s_value = $value;")
                .bind(("key", key))
                .bind(("value", value))
                .await?
                .check()?;
        }
        let mut world = Self { state, org, ada: String::new(), _dir: dir };
        world.ada = world.session("ada").await?;
        if let Some(mode) = mode {
            world.set("mode", json!(mode)).await?;
        }
        Ok(Some(world))
    }

    async fn set(&self, key: &str, value: Value) -> TestResult {
        let org = org_ref(&self.org);
        set_setting(&self.state, &format!("auth.sign_up.{key}"), value, Some(&org)).await?;
        Ok(())
    }

    async fn id(&self, login: &str) -> Result<String, Error> {
        let found: Vec<String> = self
            .state
            .core()
            .await?
            .query("SELECT VALUE <string> id FROM users WHERE username = $login OR email = $login;")
            .bind(("login", login.to_string()))
            .await?
            .check()?
            .take(0)?;
        Ok(found.into_iter().next().ok_or(format!("no account {login}"))?)
    }

    async fn session(&self, login: &str) -> Result<String, Error> {
        let id = self.id(login).await?;
        let user = surrealdb::types::RecordId::parse_simple(&id)?;
        let core = self.state.core().await?;
        Ok(aether_orm::create_session(&core, user, "local", Some(self.org.clone()), 1, false).await?.raw_token)
    }

    async fn send(&self, from: &str, auth: &str, method: &str, path: &str, body: Value) -> Result<Answer, Error> {
        let app: Router = Router::new()
            .nest("/api/auth", aether_authentication::routes::routes(self.state.clone()))
            .merge(aether_core_api::nexus_api::routes())
            .with_state(self.state.clone());
        let mut request = Request::builder().method(method).uri(path).header(header::CONTENT_TYPE, "application/json");
        if auth.starts_with("aen_") {
            request = request.header(header::AUTHORIZATION, format!("Bearer {auth}"));
        } else if !auth.is_empty() {
            request = request.header(header::COOKIE, format!("{SESSION_COOKIE}={auth}"));
        }
        let mut request = request.body(if method == "GET" { Body::empty() } else { Body::from(body.to_string()) })?;
        request.extensions_mut().insert(ConnectInfo(std::net::SocketAddr::new(from.parse()?, 4000)));
        let response = app.oneshot(request).await?;
        let status = response.status();
        let session = response.headers().get_all(header::SET_COOKIE).iter().filter_map(|v| v.to_str().ok()).find_map(|v| {
            v.strip_prefix(&format!("{SESSION_COOKIE}="))?.split(';').next().filter(|v| !v.is_empty()).map(str::to_string)
        });
        let bytes = to_bytes(response.into_body(), 1 << 20).await?;
        let body = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
        Ok(Answer { status, body, session })
    }

    async fn post(&self, auth: &str, path: &str, body: Value) -> Result<Answer, Error> {
        self.send("10.0.0.1", auth, "POST", path, body).await
    }

    async fn get(&self, auth: &str, path: &str) -> Result<Answer, Error> {
        self.send("10.0.0.1", auth, "GET", path, Value::Null).await
    }

    async fn start(&self, email: &str, invitation: Option<&str>) -> Result<Answer, Error> {
        self.post("", "/api/auth/sign-up", json!({ "name": "New Person", "email": email, "password": PASSWORD, "invitation": invitation })).await
    }

    /// The emailed code is a secret the server does not keep, so the test puts its own in place, as long as there is one.
    async fn confirm(&self, token: &Value, code: &str) -> Result<Answer, Error> {
        let token = token.as_str().ok_or("token")?;
        self.state
            .core()
            .await?
            .query("UPDATE sign_ups SET code_hash = $code WHERE token_hash = $browser AND code_hash != NONE;")
            .bind(("browser", hash(token)))
            .bind(("code", sign_up::code_hash(token, "123456")))
            .await?
            .check()?;
        self.post("", "/api/auth/sign-up/confirm", json!({ "token": token, "code": code })).await
    }

    /// Signs up and confirms. Returns the session.
    async fn newcomer(&self, email: &str, invitation: Option<&str>) -> Result<String, Error> {
        let started = self.start(email, invitation).await?;
        assert_eq!((started.status, &started.body["next"]), (StatusCode::OK, &json!("code")), "{}", started.body);
        let done = self.confirm(&started.body["token"], "123456").await?;
        assert_eq!((done.status, &done.body["next"]), (StatusCode::OK, &json!("done")), "{}", done.body);
        Ok(done.session.ok_or("no session")?)
    }

    async fn invite(&self, body: Value) -> Result<String, Error> {
        let made = self.post(&self.ada, &format!("/api/auth/invitations/{}", self.org), body).await?;
        assert_eq!(made.status, StatusCode::OK, "{}", made.body);
        Ok(made.body["code"].as_str().ok_or("code")?.to_string())
    }

    async fn roles(&self, login: &str) -> Result<Vec<String>, Error> {
        let org = self.state.org(&self.org).await?;
        Ok(aether_core::roles::roles_of(&org, &self.id(login).await?).await?)
    }

    async fn count(&self, table: &str) -> Result<i64, Error> {
        let n: Option<i64> =
            self.state.core().await?.query(format!("RETURN count(SELECT VALUE id FROM {table});")).await?.check()?.take(0)?;
        Ok(n.unwrap_or_default())
    }
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_updated_server_lets_nobody_in_by_any_door() -> TestResult {
    let Some(world) = World::new(None).await? else { return Ok(()) };
    let accounts = world.count("users").await?;
    for invitation in [None, Some("ABCD-2345")] {
        let refused = world.start("new@example.com", invitation).await?;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    }
    let refused = world.post("", "/api/auth/sign-up/confirm", json!({ "token": "sup_x", "code": "123456" })).await?;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let refused = world.post(&world.ada, "/api/auth/start/join", json!({ "code": "ABCD-2345" })).await?;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let refused = world.post(&world.ada, "/api/auth/invitations/acme", json!({})).await?;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(world.count("users").await?, accounts);

    // Nobody is told of a door that is not there.
    assert!(world.get("", "/api/nexus/v1/discovery").await?.body.get("sign_up").is_none());
    assert!(world.get("", "/api/auth/methods").await?.body["sign_up"].is_null());
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn anyone_signs_up_with_the_emailed_code_and_gets_no_role() -> TestResult {
    let Some(world) = World::new(Some("open")).await? else { return Ok(()) };
    let seen = world.get("", "/api/nexus/v1/discovery").await?.body;
    assert_eq!(seen["sign_up"], json!({ "mode": "open", "choices": ["join"], "confirm_email": true }));

    let started = world.start(" New@Example.com ", None).await?;
    assert_eq!(started.status, StatusCode::OK, "{}", started.body);
    let wrong = world.confirm(&started.body["token"], "000000").await?;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    let done = world.confirm(&started.body["token"], "123456").await?;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    let session = done.session.ok_or("no session")?;
    let again = world.confirm(&started.body["token"], "123456").await?;
    assert_eq!(again.status, StatusCode::BAD_REQUEST, "a code works once");

    let me = world.get(&session, "/api/auth/me").await?.body;
    assert_eq!(me["user"]["email"], "new@example.com");
    assert_eq!(me["user"]["display_name"], "New Person");
    assert_eq!((&me["user"]["is_super_user"], &me["session"]["org_database_id"]), (&json!(false), &json!("acme")));
    assert!(world.roles("new@example.com").await?.is_empty());
    let entered = world.post("", "/api/auth/login", json!({ "username": "new@example.com", "password": PASSWORD })).await?;
    assert_eq!(entered.status, StatusCode::OK, "{}", entered.body);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_known_address_gets_the_same_answer_and_no_way_in() -> TestResult {
    let Some(world) = World::new(Some("open")).await? else { return Ok(()) };
    let (known, unknown) = (world.start("ADA@example.com", None).await?, world.start("new@example.com", None).await?);
    assert_eq!(known.status, unknown.status);
    let shape = |body: &Value| body.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>());
    assert_eq!((shape(&known.body), &known.body["next"]), (shape(&unknown.body), &unknown.body["next"]));
    let before = world.count("users").await?;
    let refused = world.confirm(&known.body["token"], "123456").await?;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(world.count("users").await?, before);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn five_wrong_codes_and_old_codes_end_the_attempt() -> TestResult {
    let Some(world) = World::new(Some("open")).await? else { return Ok(()) };
    let started = world.start("a@example.com", None).await?;
    for _ in 0..5 {
        assert_eq!(world.confirm(&started.body["token"], "000000").await?.status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(world.confirm(&started.body["token"], "123456").await?.status, StatusCode::BAD_REQUEST);

    let started = world.start("b@example.com", None).await?;
    world.state.core().await?.query("UPDATE sign_ups SET expires_at = time::now() - 1s;").await?.check()?;
    assert_eq!(world.confirm(&started.body["token"], "123456").await?.status, StatusCode::BAD_REQUEST);

    // Turned off while someone was reading their email.
    let started = world.start("c@example.com", None).await?;
    world.set("mode", json!("off")).await?;
    assert_eq!(world.confirm(&started.body["token"], "123456").await?.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn repeated_sign_ups_are_slowed_down() -> TestResult {
    let Some(world) = World::new(Some("open")).await? else { return Ok(()) };
    let person = |n: usize| json!({ "name": "N", "email": format!("n{n}@example.com"), "password": PASSWORD });
    for n in 0..10 {
        let answer = world.send("10.0.0.9", "", "POST", "/api/auth/sign-up", person(n)).await?;
        assert_eq!(answer.status, StatusCode::OK, "{n}: {}", answer.body);
    }
    let answer = world.send("10.0.0.9", "", "POST", "/api/auth/sign-up", person(10)).await?;
    assert_eq!((answer.status, answer.body["error"].as_str().is_some_and(|e| e.contains("hour"))), (StatusCode::TOO_MANY_REQUESTS, true));
    let elsewhere = world.send("10.0.7.9", "", "POST", "/api/auth/sign-up", person(10)).await?;
    assert_eq!(elsewhere.status, StatusCode::OK);

    // One address book entry cannot be flooded, whoever asks and whatever the setting says.
    world.set("limit", json!(false)).await?;
    for n in 0..4 {
        let answer = world.send(&format!("10.1.{n}.1"), "", "POST", "/api/auth/sign-up", person(99)).await?;
        assert_eq!(answer.status, if n < 3 { StatusCode::OK } else { StatusCode::TOO_MANY_REQUESTS }, "{n}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_administrator_decides_when_approval_is_asked_for() -> TestResult {
    let Some(world) = World::new(Some("approval")).await? else { return Ok(()) };
    let before = world.count("users").await?;
    for email in ["yes@example.com", "no@example.com"] {
        let started = world.start(email, None).await?;
        let waits = world.confirm(&started.body["token"], "123456").await?;
        assert_eq!((waits.status, &waits.body["next"], waits.session), (StatusCode::OK, &json!("waiting"), None));
    }
    assert_eq!(world.count("users").await?, before);

    let list = world.get(&world.ada, "/api/auth/sign-up/requests").await?;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let rows = list.body["requests"].as_array().ok_or("requests")?.clone();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].get("hashed_password").is_none());
    for (row, accept) in rows.iter().zip([true, false]) {
        let path = format!("/api/auth/sign-up/requests/{}", row["id"].as_str().ok_or("id")?);
        let nobody = world.post("", &path, json!({ "accept": true })).await?;
        assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
        let done = world.post(&world.ada, &path, json!({ "accept": accept })).await?;
        assert_eq!(done.status, StatusCode::OK, "{}", done.body);
        assert_eq!(world.post(&world.ada, &path, json!({ "accept": true })).await?.status, StatusCode::NOT_FOUND);
    }
    assert!(world.id("no@example.com").await.is_err());
    let member = world.session("yes@example.com").await?;
    assert_eq!(world.get(&member, "/api/auth/sign-up/requests").await?.status, StatusCode::FORBIDDEN);

    // Someone who was invited has been decided on already.
    let code = world.invite(json!({})).await?;
    world.newcomer("invited@example.com", Some(&code)).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_invitation_works_once_for_the_right_person_and_gives_its_role() -> TestResult {
    let Some(world) = World::new(Some("invited")).await? else { return Ok(()) };
    let refused = world.start("new@example.com", None).await?;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "uninvited: {}", refused.body);

    let code = world.invite(json!({ "email": "New@example.com", "role": "user_manager" })).await?;
    assert_eq!(world.start("other@example.com", Some(&code)).await?.status, StatusCode::BAD_REQUEST, "someone else's");
    let session = world.newcomer("new@example.com", Some(&code.to_lowercase())).await?;
    assert_eq!(world.roles("new@example.com").await?, ["user_manager"]);
    let again = world.start("other@example.com", Some(&code)).await?;
    assert_eq!(again.status, StatusCode::BAD_REQUEST, "used");

    // A user manager may invite, but not make an administrator.
    let refused = world.post(&session, "/api/auth/invitations/acme", json!({ "role": "org_admin" })).await?;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);

    let old = world.invite(json!({})).await?;
    world.state.core().await?.query("UPDATE org_invitations SET expires_at = time::now() - 1s WHERE accepted_at = NONE;").await?.check()?;
    assert_eq!(world.start("other@example.com", Some(&old)).await?.status, StatusCode::BAD_REQUEST, "expired");

    let gone = world.invite(json!({})).await?;
    let list = world.get(&world.ada, "/api/auth/invitations/acme").await?.body;
    let id = list["invitations"][0]["id"].as_str().ok_or("id")?.to_string();
    assert_eq!(list["invitations"].as_array().map(Vec::len), Some(1), "only the usable one");
    let revoked = world.send("10.0.0.1", &world.ada, "DELETE", &format!("/api/auth/invitations/acme/{id}"), Value::Null).await?;
    assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.body);
    assert_eq!(world.start("other@example.com", Some(&gone)).await?.status, StatusCode::BAD_REQUEST, "revoked");

    // One made by somebody who may no longer invite.
    let by_manager = world.post(&session, "/api/auth/invitations/acme", json!({})).await?.body["code"].clone();
    soft_kick_member(world.state.databases(), "acme", &world.id("new@example.com").await?, &world.id("ada").await?).await?;
    let refused = world.start("third@example.com", by_manager.as_str()).await?;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "the inviter left");
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_returning_administrator_gets_only_what_the_invitation_says() -> TestResult {
    let Some(world) = World::new(Some("open")).await? else { return Ok(()) };
    let session = world.newcomer("boss@example.com", None).await?;
    let (boss, ada) = (world.id("boss@example.com").await?, world.id("ada").await?);
    grant_member_role(world.state.databases(), "acme", &boss, "org_admin", true).await?;
    assert_eq!(world.roles("boss@example.com").await?, ["org_admin"]);
    soft_kick_member(world.state.databases(), "acme", &boss, &ada).await?;
    world.state.cache.warm_invalidate_memberships(&boss)?;

    // The invitation sent to their address is listed for them, and for nobody else.
    world.invite(json!({ "email": "boss@example.com", "role": "user_manager" })).await?;
    let mine = world.get(&session, "/api/auth/start").await?.body;
    assert_eq!(mine["invitations"][0]["organization"], "Acme", "{mine}");
    assert_eq!(world.get(&world.ada, "/api/auth/start").await?.body["invitations"], json!([]));
    let id = mine["invitations"][0]["id"].clone();
    assert_eq!(world.post(&world.ada, "/api/auth/start/join", json!({ "invitation": id })).await?.status, StatusCode::BAD_REQUEST);
    let joined = world.post(&session, "/api/auth/start/join", json!({ "invitation": id })).await?;
    assert_eq!((joined.status, &joined.body["organization"]), (StatusCode::OK, &json!("acme")), "{}", joined.body);
    assert_eq!(world.roles("boss@example.com").await?, ["user_manager"]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn what_cannot_work_is_refused() -> TestResult {
    let Some(world) = World::new(Some("open")).await? else { return Ok(()) };
    let body = |name: &str, email: &str, password: &str| json!({ "name": name, "email": email, "password": password });
    for bad in [body("", "a@example.com", PASSWORD), body("A", "nonsense", PASSWORD), body("A", "a@example.com", "elevenchars")] {
        assert_eq!(world.post("", "/api/auth/sign-up", bad.clone()).await?.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let org = org_ref("acme");
    for (key, value) in [("mode", json!("everyone")), ("confirm_email", json!("no")), ("max_businesses", json!(0))] {
        assert!(set_setting(&world.state, &format!("auth.sign_up.{key}"), value, Some(&org)).await.is_err(), "{key}");
    }
    // Without the code step the account works at once.
    world.set("confirm_email", json!(false)).await?;
    let ready = world.start("quick@example.com", None).await?;
    assert_eq!((ready.status, &ready.body["next"]), (StatusCode::OK, &json!("sign_in")), "{}", ready.body);
    assert!(world.roles("quick@example.com").await?.is_empty());
    // No email account, no codes.
    world.set("confirm_email", json!(true)).await?;
    world.state.core().await?.query("UPDATE gl_settings_items SET s_value = '' WHERE s_key = 'communications.email.provider';").await?.check()?;
    assert_eq!(world.start("later@example.com", None).await?.status, StatusCode::SERVICE_UNAVAILABLE);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_person_deletes_their_account_and_the_address_is_free_again() -> TestResult {
    let Some(world) = World::new(Some("open")).await? else { return Ok(()) };
    let refused = world.post(&world.ada, "/api/auth/me/delete", json!({ "password": PASSWORD })).await?;
    assert_eq!((refused.status, refused.body["error"].as_str().is_some_and(|e| e.contains("Acme"))), (StatusCode::CONFLICT, true));

    // Two, because emptied accounts must not clash with each other.
    for email in ["one@example.com", "two@example.com"] {
        let session = world.newcomer(email, None).await?;
        let id = world.id(email).await?;
        let wrong = world.post(&session, "/api/auth/me/delete", json!({ "password": "not it at all" })).await?;
        assert_eq!(wrong.status, StatusCode::FORBIDDEN);
        let gone = world.post(&session, "/api/auth/me/delete", json!({ "password": PASSWORD })).await?;
        assert_eq!(gone.status, StatusCode::OK, "{}", gone.body);
        assert_eq!(world.get(&session, "/api/auth/me").await?.status, StatusCode::UNAUTHORIZED);
        let left: Option<Value> =
            world.state.core().await?.query(format!("SELECT username, email, hashed_password, is_active FROM ONLY {id};")).await?.check()?.take(0)?;
        let left = left.ok_or("the row stays")?;
        assert!(left["is_active"] == json!(false) && left["email"].is_null() && left["hashed_password"].is_null(), "{left}");
        let members: Vec<String> = world
            .state
            .org("acme")
            .await?
            .query("SELECT VALUE display_name FROM org_users WHERE core_user_id = $id;")
            .bind(("id", id))
            .await?
            .check()?
            .take(0)?;
        assert_eq!(members, ["Deleted account"]);
    }
    world.newcomer("one@example.com", None).await?;
    Ok(())
}
