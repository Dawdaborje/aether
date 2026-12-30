//! Super user, developer of an organization, administrator and member: what each desk and administration address
//! gives them, who may change the list of super users, and what is written down when a super user enters an
//! organization that is not theirs.
//!
//! ```text
//! surreal start memory --user root --pass root --bind 127.0.0.1:18000
//! AETHER_TEST_DB=127.0.0.1:18000 cargo test -p aether_core_api --test access_levels -- --ignored --test-threads=1
//! ```

use aether_core::access::identity::{SESSION_COOKIE, identify};
use aether_core::app_dir::AppDir;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::org_admin::{
    FirstMember, OrganizationRequest, StorageTarget, assign_user, create_organization, create_user, is_org_developer,
    set_member_active, set_org_developer,
};
use aether_core::state::AppState;
use aether_core::super_users;
use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, Uri, header},
};
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root, types::RecordId};
use tower::ServiceExt;

type Error = Box<dyn std::error::Error>;
type TestResult = Result<(), Error>;

const PASSWORD: &str = "correct horse";

/// Two organizations. In `acme`: `ada` owns it, `dev` is its developer, `mia` a plain member. `bob` owns `globex`.
/// `root` is a super user who belongs to neither.
struct World {
    state: AppState,
    acme: String,
    globex: String,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Result<Option<Self>, Error> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let prefix = format!("aether_access_{stamp}_");
        aether_orm::migrate_core(&db, &format!("{prefix}core"), "main").await?;
        let dir = tempfile::tempdir()?;
        let mut config = AetherConfig::default();
        config.app_dir = dir.path().to_path_buf();
        config.media = MediaConfig::default_for(dir.path());
        config.tenancy.single_org_db_name = "acme".into();
        let state = AppState::with_prefix(db, config, prefix, None).await?;
        state
            .core()
            .await?
            .query("CREATE users:root SET username = 'root', is_active = true, is_super_user = true;")
            .await?
            .check()?;
        let storage = StorageTarget { app_dir: AppDir::new(dir.path()), media: state.media.backend() };
        let mut names = Vec::new();
        for (name, owner) in [("Acme", "ada"), ("Globex", "bob")] {
            let email = format!("{owner}@example.com");
            let request = OrganizationRequest {
                name,
                email: "hello@example.com",
                db_name: None,
                member: FirstMember::User { username: owner, email: &email, password: PASSWORD },
                description: None,
            };
            names.push(create_organization(state.databases(), &request, &storage).await?.0);
        }
        let (globex, acme) = (names.pop().ok_or("globex")?, names.pop().ok_or("acme")?);
        let world = Self { state, acme, globex, _dir: dir };
        for name in ["dev", "mia"] {
            create_user(world.state.databases(), name, &format!("{name}@example.com"), PASSWORD).await?;
            assign_user(world.state.databases(), name, &world.acme).await?;
        }
        set_org_developer(world.state.databases(), &world.acme, &world.id("dev").await?, true).await?;
        Ok(Some(world))
    }

    async fn record(&self, username: &str) -> Result<RecordId, Error> {
        let mut found = self
            .state
            .core()
            .await?
            .query("SELECT VALUE id FROM users WHERE username = $name;")
            .bind(("name", username.to_string()))
            .await?
            .check()?;
        let id: Option<RecordId> = found.take(0)?;
        Ok(id.ok_or("no such user")?)
    }

    async fn id(&self, username: &str) -> Result<String, Error> {
        Ok(aether_core::access::visitor::record_id_string(&self.record(username).await?))
    }

    /// A session of `username` in `org`; with `factor` they just gave their second factor.
    async fn sign_in(&self, username: &str, org: &str, factor: bool) -> Result<String, Error> {
        let core = self.state.core().await?;
        let user = self.record(username).await?;
        Ok(aether_orm::create_session(&core, user, "local", Some(org.to_string()), 1, factor).await?.raw_token)
    }

    async fn call(&self, token: &str, method: &str, path: &str, body: Value) -> Result<(StatusCode, Value), Error> {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::COOKIE, format!("{SESSION_COOKIE}={token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(if method == "GET" { Body::empty() } else { Body::from(body.to_string()) })?;
        let response = aether_core_api::routes::routes().with_state(self.state.clone()).oneshot(request).await?;
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 4 << 20).await?;
        Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }

    async fn get(&self, token: &str, path: &str) -> Result<(StatusCode, Value), Error> {
        self.call(token, "GET", path, Value::Null).await
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn each_address_is_only_for_who_it_belongs_to() -> TestResult {
    let Some(world) = World::new().await? else { return Ok(()) };
    let acme = &world.acme;
    let root = world.sign_in("root", acme, false).await?;
    let dev = world.sign_in("dev", acme, false).await?;
    let ada = world.sign_in("ada", acme, false).await?;
    let mia = world.sign_in("mia", acme, false).await?;

    let org = format!("/api/ui/organizations/{acme}");
    // Address, then: super user, developer of the organization, its administrator, a member.
    let reads = [
        ("/api/desk/mantle/stats".to_string(), [true, true, false, false]),
        ("/api/desk/mantle/orgs".into(), [true, true, false, false]),
        (format!("/api/desk/mantle/orgs/{acme}"), [true, true, false, false]),
        (format!("/api/ui/schema?org={acme}"), [true, true, false, false]),
        (format!("/api/ui/catalog/organizations/{acme}/plugins"), [true, true, false, false]),
        (format!("{org}/plugin-activity"), [true, true, false, false]),
        (format!("{org}/schedules/tasks"), [true, true, false, false]),
        (format!("{org}/schedules/jobs"), [true, true, false, false]),
        (format!("{org}/audit?table=plugin_calls"), [true, true, false, false]),
        (format!("{org}/audit/chain"), [true, true, false, false]),
        (org.clone(), [true, true, true, false]),
        (format!("{org}/members"), [false, false, true, false]),
        (format!("{org}/roles"), [false, false, true, false]),
        ("/api/desk/health".into(), [true, false, false, false]),
        ("/api/desk/requests".into(), [true, false, false, false]),
        ("/api/ui/organizations".into(), [true, false, false, false]),
        ("/api/ui/users".into(), [true, false, false, false]),
        ("/api/ui/super-users".into(), [true, false, false, false]),
        ("/api/ui/bridges".into(), [true, false, false, false]),
        ("/api/ui/models".into(), [true, false, false, false]),
        (format!("/api/ui/demo?org={acme}"), [true, false, false, false]),
        ("/api/ui/catalog".into(), [true, false, false, false]),
        ("/api/ui/plugins/runtime".into(), [true, false, false, false]),
        ("/api/settings/catalog?scope=global".into(), [true, false, false, false]),
        ("/api/settings/overrides".into(), [true, false, false, false]),
        ("/api/settings/catalog".into(), [false, false, true, false]),
    ];
    for (path, allowed) in &reads {
        for ((who, token), allowed) in
            [("super user", &root), ("developer", &dev), ("administrator", &ada), ("member", &mia)].into_iter().zip(allowed)
        {
            let (status, body) = world.get(token, path).await?;
            let wanted = if *allowed { StatusCode::OK } else { StatusCode::FORBIDDEN };
            assert_eq!(status, wanted, "{who}: {path}: {body}");
        }
    }

    // Changes to the whole server are refused to everyone else before anything is read or written.
    let everyone = json!({});
    let mia_id = world.id("mia").await?;
    let writes = [
        ("POST", "/api/ui/catalog/reload".to_string(), everyone.clone()),
        ("POST", "/api/ui/catalog/upload".into(), json!({ "filename": "x.zip", "content_base64": "" })),
        ("POST", "/api/ui/catalog/install".into(), json!({ "plugins": ["x@1"], "organizations": [acme] })),
        ("POST", "/api/ui/catalog/uninstall".into(), json!({ "plugins": ["x"], "organization": acme })),
        ("POST", "/api/ui/catalog/enabled".into(), json!({ "plugin": "x", "organization": acme, "enabled": false })),
        ("PUT", "/api/settings/test.level?scope=global".into(), json!({ "value": 1 })),
        ("PATCH", org.clone(), json!({ "name": "Stolen" })),
        ("PUT", format!("{org}/members/{mia_id}/developer"), everyone.clone()),
        ("DELETE", format!("{org}/members/{mia_id}/developer"), everyone.clone()),
        ("POST", "/api/ui/super-users".into(), json!({ "login": "mia" })),
        ("DELETE", "/api/ui/super-users/users:root".into(), everyone),
    ];
    for (method, path, body) in &writes {
        for (who, token) in [("developer", &dev), ("administrator", &ada), ("member", &mia)] {
            let (status, reply) = world.call(token, method, path, body.clone()).await?;
            assert_eq!(status, StatusCode::FORBIDDEN, "{who}: {method} {path}: {reply}");
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_developer_sees_only_their_own_organization() -> TestResult {
    let Some(world) = World::new().await? else { return Ok(()) };
    let (acme, globex) = (&world.acme, &world.globex);
    aether_core::access::org_databases::refresh(&world.state).await?;
    let dev = world.sign_in("dev", acme, false).await?;
    let root = world.sign_in("root", acme, false).await?;

    // Asking for another organization by name, whatever the address.
    for path in [
        format!("/api/desk/mantle/orgs/{globex}"),
        format!("/api/ui/schema?org={globex}"),
        format!("/api/ui/catalog/organizations/{globex}/plugins"),
        format!("/api/ui/organizations/{globex}"),
        format!("/api/ui/organizations/{globex}/plugin-activity"),
        format!("/api/ui/organizations/{globex}/schedules/tasks"),
        format!("/api/ui/organizations/{globex}/schedules/jobs"),
        format!("/api/ui/organizations/{globex}/audit?table=plugin_calls"),
        format!("/api/ui/organizations/{globex}/audit/chain"),
    ] {
        assert_eq!(world.get(&dev, &path).await?.0, StatusCode::FORBIDDEN, "developer of {acme}: {path}");
        assert_eq!(world.get(&root, &path).await?.0, StatusCode::OK, "super user: {path}");
    }

    // Lists hold their own row only, also when they search for the other one.
    let names = |body: &Value| -> Vec<String> {
        let rows = body["orgs"].as_array().cloned().unwrap_or_default();
        rows.iter().filter_map(|row| row["org"].as_str().map(str::to_string)).collect()
    };
    let (_, list) = world.get(&dev, "/api/desk/mantle/orgs").await?;
    assert_eq!((names(&list), &list["total"]), (vec![acme.clone()], &json!(1)));
    let (_, searched) = world.get(&dev, &format!("/api/desk/mantle/orgs?q={globex}")).await?;
    assert_eq!((names(&searched), &searched["total"]), (Vec::new(), &json!(0)));
    let (_, all) = world.get(&root, "/api/desk/mantle/orgs").await?;
    assert!(names(&all).contains(globex), "{all}");

    // The memory of the whole server, and the platform's database, say things about everyone.
    let (_, stats) = world.get(&dev, "/api/desk/mantle/stats").await?;
    assert_eq!((&stats["system"], &stats["org_count"]), (&Value::Null, &json!(1)));
    let (_, schema) = world.get(&dev, &format!("/api/ui/schema?org={acme}")).await?;
    let labels: Vec<&Value> = schema["databases"].as_array().into_iter().flatten().map(|db| &db["label"]).collect();
    assert_eq!(labels, [&json!("Organization")]);
    let (_, schema) = world.get(&root, &format!("/api/ui/schema?org={acme}")).await?;
    assert_eq!(schema["databases"].as_array().map(Vec::len), Some(2));

    // What was loaded into the shared catalog is the server's business, not one organization's.
    world
        .state
        .core()
        .await?
        .query(
            "CREATE plugin_activity SET at = time::now(), kind = 'catalog_load', plugin = 'secret_app', ok = true;
             CREATE plugin_activity SET at = time::now(), kind = 'install', plugin = 'crm', organization = $org, ok = true;",
        )
        .bind(("org", acme.clone()))
        .await?
        .check()?;
    let path = format!("/api/ui/organizations/{acme}/plugin-activity");
    let count = |body: Value| body["events"].as_array().map(Vec::len);
    assert_eq!(count(world.get(&dev, &path).await?.1), Some(1));
    assert_eq!(count(world.get(&root, &path).await?.1), Some(2));

    // The functions of an app only when their organization has it.
    let functions = "/api/ui/catalog/secret_app/1.0.0/functions";
    assert_eq!(world.get(&dev, functions).await?.0, StatusCode::FORBIDDEN);

    // Deactivated in the organization: no longer a developer of it.
    let (dev_id, ada_id) = (world.id("dev").await?, world.id("ada").await?);
    assert!(is_org_developer(world.state.databases(), acme, &dev_id, false).await?);
    set_member_active(world.state.databases(), acme, &dev_id, false, &ada_id).await?;
    assert_eq!(world.get(&dev, "/api/desk/mantle/orgs").await?.0, StatusCode::FORBIDDEN);
    assert_eq!(world.get(&dev, &path).await?.0, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn super_users_are_changed_with_a_fresh_factor_and_the_last_one_stays() -> TestResult {
    let Some(world) = World::new().await? else { return Ok(()) };
    let acme = &world.acme;
    let add = |login: &str| json!({ "login": login });
    let path = "/api/ui/super-users";

    // Without a factor given just now nothing changes, also for someone who never set one up.
    let stale = world.sign_in("root", acme, false).await?;
    let (status, body) = world.call(&stale, "POST", path, add("mia")).await?;
    assert_eq!((status, &body["error"]["mfa"]), (StatusCode::FORBIDDEN, &json!("enroll")), "{body}");

    let root = world.sign_in("root", acme, true).await?;
    let (status, body) = world.call(&root, "DELETE", "/api/ui/super-users/users:root", Value::Null).await?;
    assert_eq!(status, StatusCode::CONFLICT, "the last one: {body}");
    assert_eq!(world.call(&root, "POST", path, add("nobody")).await?.0, StatusCode::NOT_FOUND);

    // The change counts at once, in a session that was already open and already cached.
    let mia = world.sign_in("mia", acme, true).await?;
    assert_eq!(world.get(&mia, "/api/desk/health").await?.0, StatusCode::FORBIDDEN);
    let headers = HeaderMap::from_iter([(header::COOKIE, format!("{SESSION_COOKIE}={mia}").parse()?)]);
    let is_super = || async {
        let identity = identify(&world.state, &headers, None, &Uri::from_static("/")).await?;
        Ok::<_, Error>(identity.session.is_some_and(|session| session.user.is_super_user))
    };
    assert!(!is_super().await?);
    let (status, body) = world.call(&root, "POST", path, add("mia@example.com")).await?;
    assert_eq!((status, body["super_users"].as_array().map(Vec::len)), (StatusCode::OK, Some(2)), "{body}");
    assert!(is_super().await?);
    assert_eq!(world.get(&mia, "/api/desk/health").await?.0, StatusCode::OK);

    let mia_path = format!("{path}/{}", world.id("mia").await?);
    let (status, body) = world.call(&root, "DELETE", &mia_path, Value::Null).await?;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!is_super().await?);
    assert_eq!(world.get(&mia, "/api/desk/health").await?.0, StatusCode::FORBIDDEN);

    // Both changes are written down: who, whom, what.
    let (_, listed) = world.get(&root, path).await?;
    let history: Vec<(Value, Value, Value)> = listed["history"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| (row["login"].clone(), row["granted"].clone(), row["by_login"].clone()))
        .collect();
    assert_eq!(history, [(json!("mia"), json!(false), json!("root")), (json!("mia"), json!(true), json!("root"))]);
    let (_, trail) = world.get(&root, &format!("/api/ui/organizations/{acme}/audit?table=plugin_calls&q=super_user")).await?;
    let text = trail.to_string();
    assert!(text.contains("super_user:add") && text.contains("super_user:remove"), "{text}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn two_super_users_cannot_remove_each_other_at_once() -> TestResult {
    let Some(world) = World::new().await? else { return Ok(()) };
    let databases = world.state.databases();
    let (root, mia) = (world.id("root").await?, world.id("mia").await?);
    super_users::set(databases, &mia, true, None).await?;
    let (one, other) =
        tokio::join!(super_users::set(databases, &root, false, Some(&mia)), super_users::set(databases, &mia, false, Some(&root)));
    assert!(one.is_err() || other.is_err(), "both were removed");
    assert_eq!(super_users::list(databases).await?.len(), 1);

    // An account that cannot sign in does not count as the one that is left.
    let last = super_users::list(databases).await?.remove(0).user_id;
    let other = if last == root { &mia } else { &root };
    super_users::set(databases, other, true, None).await?;
    world.state.core().await?.query("UPDATE type::record($id) SET is_active = false;").bind(("id", other.clone())).await?.check()?;
    assert!(super_users::set(databases, &last, false, None).await.is_err());
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_super_user_entering_an_organization_not_theirs_is_written_in_its_audit_log() -> TestResult {
    let Some(world) = World::new().await? else { return Ok(()) };
    let acme = &world.acme;
    let enter = |token: String| {
        let state = world.state.clone();
        async move {
            let headers = HeaderMap::from_iter([(header::COOKIE, format!("{SESSION_COOKIE}={token}").parse()?)]);
            Ok::<_, Error>(identify(&state, &headers, None, &Uri::from_static("/")).await?.org_db)
        }
    };
    let entries = || async {
        let mut found = world
            .state
            .org(acme)
            .await?
            .query("SELECT VALUE actor_id FROM plugin_calls WHERE plugin = 'kernel' AND function_name = 'super_user:enter';")
            .await?
            .check()?;
        Ok::<Vec<String>, Error>(found.take(0)?)
    };

    // Members and the organization's own people are not visitors.
    enter(world.sign_in("ada", acme, true).await?).await?;
    assert!(entries().await?.is_empty());

    // Once for a session, however many requests it makes; again for the next one.
    let root = world.sign_in("root", acme, true).await?;
    for _ in 0..3 {
        assert_eq!(&enter(root.clone()).await?, acme);
    }
    assert_eq!(entries().await?, ["users:root"]);
    enter(world.sign_in("root", acme, true).await?).await?;
    assert_eq!(entries().await?.len(), 2);

    // A super user who belongs to it is at home there.
    assign_user(world.state.databases(), "root", acme).await?;
    world.state.cache.warm_invalidate_memberships("users:root")?;
    enter(world.sign_in("root", acme, true).await?).await?;
    assert_eq!(entries().await?.len(), 2);
    Ok(())
}
