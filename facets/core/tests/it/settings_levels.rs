//! Global and organization settings are two levels, and a request says which one it means
//! (see `host_db_audit.rs` for how to run).

use aether_core::app_dir::AppDir;
use aether_core::application::settings_api;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::org_admin::{
    FirstMember, OrganizationRequest, StorageTarget, assign_user, create_organization,
};
use aether_core::state::AppState;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root, types::RecordId};
use tower::ServiceExt;

use crate::SETUP;

type Error = Box<dyn std::error::Error>;
type TestResult = Result<(), Error>;

const KEY: &str = "test.level";

struct World {
    state: AppState,
    storage: StorageTarget,
    _dir: tempfile::TempDir,
}

impl World {
    /// An installation with one global setting, the super user `root` and no organization.
    async fn new() -> Result<Option<Self>, Error> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let prefix = format!("aether_levels_{stamp}_");
        {
            let _one_at_a_time = SETUP.lock().await;
            aether_orm::migrate_core(&db, &format!("{prefix}core"), "main").await?;
        }
        let dir = tempfile::tempdir()?;
        let mut config = AetherConfig::default();
        config.app_dir = dir.path().to_path_buf();
        config.media = MediaConfig::default_for(dir.path());
        let state = AppState::with_prefix(db, config, prefix, None).await?;
        state
            .core()
            .await?
            .query(
                "CREATE users:root SET username = 'root', is_active = true, is_super_user = true;
                 LET $group = (CREATE ONLY gl_settings_groups SET label = 'Test');
                 LET $item = (CREATE ONLY gl_settings_items SET label = 'Level', s_key = 'test.level', s_value = 'global');
                 CREATE gl_settings_group_items SET group = $group.id, item = $item.id;",
            )
            .await?
            .check()?;
        let storage = StorageTarget { app_dir: AppDir::new(dir.path()), media: state.media.backend() };
        Ok(Some(Self { state, storage, _dir: dir }))
    }

    /// An organization owned by a new user `owner`. Returns its database name.
    async fn organization(&self, name: &str, owner: &str) -> Result<String, Error> {
        let _one_at_a_time = SETUP.lock().await;
        let email = format!("{owner}@example.com");
        let request = OrganizationRequest {
            name,
            email: "hello@example.com",
            db_name: None,
            member: FirstMember::User { username: owner, email: &email, password: "correct horse" },
            description: None,
        };
        Ok(create_organization(self.state.databases(), &request, &self.storage).await?.0)
    }

    /// A session of `username`, remembering `org` when given.
    async fn sign_in(&self, username: &str, org: Option<&str>) -> Result<String, Error> {
        let core = self.state.core().await?;
        let mut found = core
            .query("SELECT VALUE id FROM users WHERE username = $name;")
            .bind(("name", username.to_string()))
            .await?
            .check()?;
        let user: Option<RecordId> = found.take(0)?;
        let session =
            aether_orm::create_session(&core, user.ok_or("no such user")?, "local", org.map(str::to_string), 1, true)
                .await?;
        Ok(session.raw_token)
    }

    async fn call(&self, token: &str, method: &str, path: &str, body: Option<Value>) -> Result<(StatusCode, Value), Error> {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("cookie", format!("{}={token}", aether_core::access::identity::SESSION_COOKIE))
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))?;
        let response = settings_api::routes().with_state(self.state.clone()).oneshot(request).await?;
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1 << 20).await?;
        Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }

    async fn value(&self, token: &str, scope: &str) -> Result<(StatusCode, Value, Value), Error> {
        let (status, body) = self.call(token, "GET", &format!("/{KEY}?scope={scope}"), None).await?;
        Ok((status, body["value"].clone(), body["source"].clone()))
    }
}

fn set(value: &str) -> Option<Value> {
    Some(json!({ "value": value }))
}

/// The value of the test setting in a catalog answer.
fn listed(catalog: &Value) -> Value {
    catalog["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["items"].as_array().cloned().unwrap_or_default())
        .find(|item| item["key"] == KEY)
        .map_or(Value::Null, |item| item["value"].clone())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_super_user_reaches_the_global_settings_whatever_they_belong_to() -> TestResult {
    let Some(world) = World::new().await? else { return Ok(()) };
    let acme = world.organization("Acme", "ada").await?;

    let nowhere = world.sign_in("root", None).await?;
    assert_eq!(world.value(&nowhere, "global").await?, (StatusCode::OK, json!("global"), json!("global")));

    // A member of exactly one organization used to be taken to it, even after leaving it.
    assign_user(world.state.databases(), "root", &acme).await?;
    world.state.cache.warm_invalidate_memberships("users:root")?;
    for session in [None, Some(""), Some(acme.as_str())] {
        let token = world.sign_in("root", session).await?;
        let (status, value, source) = world.value(&token, "global").await?;
        assert_eq!((status, value, source), (StatusCode::OK, json!("global"), json!("global")), "session {session:?}");
        let (status, catalog) = world.call(&token, "GET", "/catalog?scope=global", None).await?;
        assert_eq!((status, &catalog["org"], listed(&catalog)), (StatusCode::OK, &Value::Null, json!("global")));
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn each_level_is_only_for_who_manages_it() -> TestResult {
    let Some(world) = World::new().await? else { return Ok(()) };
    let acme = world.organization("Acme", "ada").await?;
    let ada = world.sign_in("ada", Some(&acme)).await?;
    let root = world.sign_in("root", Some(&acme)).await?;

    for (method, path, body) in [
        ("GET", "/catalog?scope=global".to_string(), None),
        ("GET", format!("/?keys={KEY}&scope=global"), None),
        ("GET", format!("/{KEY}?scope=global"), None),
        ("PUT", format!("/{KEY}?scope=global"), set("stolen")),
        ("GET", "/overrides".to_string(), None),
    ] {
        let (status, _) = world.call(&ada, method, &path, body).await?;
        assert_eq!(status, StatusCode::FORBIDDEN, "an organization's owner: {method} {path}");
    }
    assert_eq!(world.value(&root, "global").await?.1, json!("global"), "nothing was written");

    // Being a super user is not a role in the organization.
    assert_eq!(world.value(&root, "organization").await?.0, StatusCode::FORBIDDEN);
    assert_eq!(world.call(&root, "PUT", &format!("/{KEY}?scope=organization"), set("x")).await?.0, StatusCode::FORBIDDEN);
    assert_eq!(world.call(&root, "DELETE", &format!("/{KEY}?scope=organization"), None).await?.0, StatusCode::FORBIDDEN);
    // With no organization there is no organization level, and the global one is not used instead.
    let nowhere = world.sign_in("root", None).await?;
    assert_eq!(world.value(&nowhere, "organization").await?.0, StatusCode::FORBIDDEN);
    assert_eq!(world.call(&nowhere, "PUT", &format!("/{KEY}"), set("x")).await?.0, StatusCode::FORBIDDEN);
    assert_eq!(world.call(&root, "GET", &format!("/{KEY}?scope=everything"), None).await?.0, StatusCode::BAD_REQUEST);
    assert_eq!(world.call("nobody", "GET", "/catalog?scope=global", None).await?.0, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn saving_at_one_level_leaves_the_other_alone() -> TestResult {
    let Some(world) = World::new().await? else { return Ok(()) };
    let acme = world.organization("Acme", "ada").await?;
    let ada = world.sign_in("ada", Some(&acme)).await?;
    let root = world.sign_in("root", None).await?;
    let (global, own) = (format!("/{KEY}?scope=global"), format!("/{KEY}?scope=organization"));
    let catalog = "/catalog?scope=organization";

    // While the organization has no value of its own it follows the global one, also in the list it already opened.
    assert_eq!(listed(&world.call(&ada, "GET", catalog, None).await?.1), json!("global"));
    assert_eq!(world.call(&root, "PUT", &global, set("second")).await?.0, StatusCode::OK);
    assert_eq!(world.value(&ada, "organization").await?, (StatusCode::OK, json!("second"), json!("global")));
    assert_eq!(listed(&world.call(&ada, "GET", catalog, None).await?.1), json!("second"));
    assert_eq!(world.call(&root, "GET", "/overrides", None).await?.1, json!({}));

    // No `scope` is the organization.
    assert_eq!(world.call(&ada, "PUT", &format!("/{KEY}"), set("ours")).await?.0, StatusCode::OK);
    assert_eq!(world.value(&ada, "organization").await?, (StatusCode::OK, json!("ours"), json!("org")));
    assert_eq!(world.value(&root, "global").await?.1, json!("second"));
    assert_eq!(world.call(&root, "GET", "/overrides", None).await?.1, json!({ KEY: 1 }));

    // Going back to the global value.
    assert_eq!(world.call(&root, "DELETE", &global, None).await?.0, StatusCode::BAD_REQUEST);
    let (status, body) = world.call(&ada, "DELETE", &own, None).await?;
    assert_eq!((status, &body["value"], &body["source"]), (StatusCode::OK, &json!("second"), &json!("global")));
    assert_eq!(listed(&world.call(&ada, "GET", catalog, None).await?.1), json!("second"));
    assert_eq!(world.call(&root, "GET", "/overrides", None).await?.1, json!({}));
    assert_eq!(world.call(&ada, "DELETE", "/no.such.key?scope=organization", None).await?.0, StatusCode::NOT_FOUND);
    Ok(())
}
