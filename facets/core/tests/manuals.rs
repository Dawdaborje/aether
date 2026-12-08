//! Manuals and glossary against a real SurrealDB (see `host_db_audit.rs` for how to run): who is sent which
//! manual. A manual or term goes only to someone who may open one of its pages; anything else answers 404.

use std::path::Path;

use aether_core::access::audit::{Actor, AuditContext};
use aether_core::access::identity::Identity;
use aether_core::app_dir::AppDir;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::manuals_api;
use aether_core::media::build_media_backend;
use aether_core::org_admin::{FirstMember, OrganizationRequest, StorageTarget, assign_user, create_organization, create_user};
use aether_core::plugin_manager::catalog::load_plugin;
use aether_core::roles;
use aether_core::state::AppState;
use axum::http::StatusCode;
use serde_json::{Value, json};
use surrealdb::{
    Surreal,
    engine::any::Any as Client,
    opt::auth::Root,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct World {
    state: AppState,
    /// `extras` is enabled here...
    with_extras: String,
    /// ... and installed but turned off here.
    without_extras: String,
    /// Holds `crm.sales`.
    ann: String,
    /// Holds no role.
    bob: String,
    _directory: tempfile::TempDir,
    _one_at_a_time: tokio::sync::MutexGuard<'static, ()>,
}

/// The tests run one at a time (each holds this while it lives): while one test defines its tables, SurrealDB can
/// report a table of another namespace as missing, which has nothing to do with what is tested.
static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn write(root: &Path, path: &str, text: &str) -> TestResult {
    let target = root.join(path);
    std::fs::create_dir_all(target.parent().ok_or("no parent")?)?;
    std::fs::write(target, text)?;
    Ok(())
}

impl World {
    async fn new() -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let one_at_a_time = SETUP.lock().await;
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let namespace = format!("aether_manuals_{suffix}");
        aether_orm::migrate_core(&db, &format!("{namespace}core"), "main").await?;
        let directory = tempfile::tempdir()?;
        let app_dir = directory.path().join("app");

        // `crm` has a page that needs its `sales` role, a manual for it (with a French translation), a general
        // manual and two glossary terms. `extras` has no page of its own and adds a manual to crm's page.
        let crm = directory.path().join("crm");
        write(&crm, "plugin.toml", "[plugin]\nname = \"crm\"\nlabel = \"CRM\"\nversion = \"1.0.0\"\nscript = \"main.rhai\"\ncapabilities = []\n\n[[roles]]\nname = \"sales\"\n")?;
        write(&crm, "main.rhai", "fn ping() { 1 }\n")?;
        write(&crm, "pages/contacts.xml", r#"<page route="/crm/contacts" title="Contacts" roles="sales"><text>Hi</text></page>"#)?;
        write(&crm, "manuals/contacts.md", "---\ntitle: Working with contacts\nsummary: Create and find contacts.\npages: /crm/contacts\n---\nClick **New** to add a contact.\n")?;
        write(&crm, "manuals/fr/contacts.md", "---\ntitle: Travailler avec les contacts\n---\nCliquez sur **Nouveau**.\n")?;
        write(&crm, "manuals/README.md", "# Getting started with CRM\n\nEveryone can read this.\n")?;
        write(
            &crm,
            "manuals/glossary.toml",
            "[[term]]\nid = \"lead\"\nterm = \"Lead\"\ndefinition = \"Someone who might buy.\"\npages = [\"/crm/contacts\"]\nmanual = \"contacts\"\n\n[[term]]\nid = \"note\"\nterm = \"Note\"\ndefinition = \"A remark on a record.\"\n",
        )?;
        let extras = directory.path().join("extras");
        write(&extras, "plugin.toml", "[plugin]\nname = \"extras\"\nlabel = \"CRM Extras\"\nversion = \"1.0.0\"\nscript = \"main.rhai\"\ncapabilities = []\n")?;
        write(&extras, "main.rhai", "fn ping() { 1 }\n")?;
        write(&extras, "manuals/scoring.md", "---\ntitle: Lead scoring\npages: /crm/contacts\n---\nScores show who is likely to buy.\n")?;
        let databases = aether_core::databases::Databases::new(db.clone(), &namespace);
        let core = databases.platform().await?;
        for package in [&crm, &extras] {
            load_plugin(&core, &app_dir, package).await?;
        }

        let storage = StorageTarget { app_dir: AppDir::new(&app_dir), media: build_media_backend(&MediaConfig::default_for(directory.path())).await? };
        let ann = create_user(&databases, "ann", "ann@acme.io", "correct horse").await?;
        let bob = create_user(&databases, "bob", "bob@acme.io", "correct horse").await?;
        let mut orgs = Vec::new();
        for (name, extras_on) in [("with_extras", true), ("without_extras", false)] {
            let request = OrganizationRequest { name, email: "hello@acme.io", db_name: None, member: FirstMember::None, description: None };
            let (org, _) = create_organization(&databases, &request, &storage).await?;
            for login in ["ann", "bob"] {
                assign_user(&databases, login, &org).await?;
            }
            let session = db.clone();
            session.use_ns(format!("{namespace}{org}")).use_db("core").await?;
            for (plugin, enabled) in [("crm", true), ("extras", extras_on)] {
                session
                    .query("CREATE installed_plugins SET plugin_name = $name, version = '1.0.0', is_enabled = $enabled;")
                    .bind(("name", plugin))
                    .bind(("enabled", enabled))
                    .await?
                    .check()?;
            }
            roles::sync_roles(&session, "crm", Some(&vec![json!({ "name": "sales" })])).await?;
            roles::grant_by_id(&session, &ann, "crm.sales").await?;
            orgs.push(org);
        }

        let mut config = AetherConfig::default();
        config.app_dir = app_dir;
        config.media = MediaConfig::default_for(directory.path());
        config.security.secret_key = Some("a long test secret key for manuals 1234567".into());
        let state = AppState::with_prefix(db, config, namespace, None).await?;
        // Open the sessions once, in order, before any request does.
        state.core().await?;
        for org in &orgs {
            state.org(org).await?;
        }
        let without_extras = orgs.pop().ok_or("org")?;
        let with_extras = orgs.pop().ok_or("org")?;
        Ok(Some(Self { state, with_extras, without_extras, ann, bob, _directory: directory, _one_at_a_time: one_at_a_time }))
    }

    fn who(&self, org: &str, user: &str) -> Identity {
        let actor = Actor::User(user.to_string());
        Identity {
            org_db: org.to_string(),
            session: None,
            actor: actor.clone(),
            foreign_user: false,
            client_ip: None,
            audit: AuditContext { actor, request_id: "test".into(), ip: None, user_agent: None },
            new_visitor_token: None,
            rule_cache: Default::default(),
            token: None,
        }
    }
}

/// A refusal, as a test error.
fn fail(status: StatusCode) -> String {
    format!("answered {status}")
}

fn en() -> Vec<String> {
    vec!["en".into()]
}

/// `plugin/slug` (or `plugin/id` for terms) of each entry of `list`.
fn keys(list: &Value, id: &str) -> Vec<String> {
    list.as_array()
        .map(|items| items.iter().map(|i| format!("{}/{}", i["plugin"].as_str().unwrap_or(""), i[id].as_str().unwrap_or(""))).collect())
        .unwrap_or_default()
}

fn library_slugs(library: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for app in library["apps"].as_array().into_iter().flatten() {
        for m in app["manuals"].as_array().into_iter().flatten() {
            out.push(format!("{}/{}", app["plugin"].as_str().unwrap_or(""), m["slug"].as_str().unwrap_or("")));
        }
    }
    out
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_manual_reaches_only_who_may_open_its_page() -> TestResult {
    let Some(w) = World::new().await? else { return Ok(()) };
    let s = &w.state;

    // Bob lacks `crm.sales`: the panel of the page is empty, and the manual, by slug, does not exist for him.
    let mut bob = w.who(&w.with_extras, &w.bob);
    let panel = manuals_api::for_route(s, &mut bob, "/crm/contacts", &en()).await.map_err(fail)?;
    assert_eq!(panel, json!({ "manuals": [], "terms": [] }));
    assert_eq!(manuals_api::manual(s, &mut bob, "crm", "contacts", &en()).await.unwrap_err(), StatusCode::NOT_FOUND);
    assert_eq!(manuals_api::manual(s, &mut bob, "crm", "nope", &en()).await.unwrap_err(), StatusCode::NOT_FOUND);
    let library = manuals_api::library(s, &mut bob, &en()).await.map_err(fail)?;
    assert!(!library_slugs(&library).contains(&"crm/contacts".to_string()), "{library}");
    let glossary = manuals_api::glossary(s, &mut bob, None, &en()).await.map_err(fail)?;
    // Only the general term: `lead` is tied to crm's page, the kernel's terms to `/users` and `/roles`.
    assert_eq!(keys(&glossary["terms"], "id"), ["crm/note"], "{glossary}");
    let found = manuals_api::search(s, &mut bob, "contact", &en()).await.map_err(fail)?;
    assert!(!found.to_string().contains("\"contacts\"") && !found.to_string().contains("lead"), "{found}");

    // Ann holds it and sees all of it.
    let mut ann = w.who(&w.with_extras, &w.ann);
    let panel = manuals_api::for_route(s, &mut ann, "/crm/contacts", &en()).await.map_err(fail)?;
    assert_eq!(keys(&panel["manuals"], "slug"), ["crm/contacts", "extras/scoring"]);
    assert_eq!(panel["manuals"][0]["app"], "CRM");
    assert_eq!(keys(&panel["terms"], "id"), ["crm/lead"]);
    let one = manuals_api::manual(s, &mut ann, "crm", "contacts", &en()).await.map_err(fail)?;
    assert_eq!(one["title"], "Working with contacts");
    assert!(one["html"].as_str().unwrap_or("").contains("<strong>New</strong>"));
    assert_eq!(one["pages"], json!(["/crm/contacts"]));
    let found = manuals_api::search(s, &mut ann, "contact", &en()).await.map_err(fail)?;
    assert!(found["hits"].as_array().is_some_and(|h| h.iter().any(|h| h["slug"] == "contacts")), "{found}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_manual_on_another_plugins_page_needs_its_own_plugin_enabled() -> TestResult {
    let Some(w) = World::new().await? else { return Ok(()) };
    let mut ann = w.who(&w.without_extras, &w.ann);
    let panel = manuals_api::for_route(&w.state, &mut ann, "/crm/contacts", &en()).await.map_err(fail)?;
    assert_eq!(keys(&panel["manuals"], "slug"), ["crm/contacts"]);
    assert_eq!(manuals_api::manual(&w.state, &mut ann, "extras", "scoring", &en()).await.unwrap_err(), StatusCode::NOT_FOUND);
    assert!(!library_slugs(&manuals_api::library(&w.state, &mut ann, &en()).await.map_err(fail)?).contains(&"extras/scoring".to_string()));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_general_manual_is_in_the_library_but_never_in_a_panel() -> TestResult {
    let Some(w) = World::new().await? else { return Ok(()) };
    let mut bob = w.who(&w.with_extras, &w.bob);
    let library = manuals_api::library(&w.state, &mut bob, &en()).await.map_err(fail)?;
    let slugs = library_slugs(&library);
    assert!(slugs.contains(&"crm/index".to_string()), "{library}");
    // The kernel comes first; Bob may open `/apps` and `/profile`, not `/users`, `/roles` or the settings.
    assert_eq!(library["apps"][0]["plugin"], "kernel");
    assert_eq!(library["apps"][0]["app"], "Aether");
    assert!(slugs.contains(&"kernel/apps".to_string()) && slugs.contains(&"kernel/profile".to_string()), "{slugs:?}");
    assert!(!slugs.iter().any(|s| ["kernel/users", "kernel/roles", "kernel/organization_settings"].contains(&s.as_str())), "{slugs:?}");
    assert_eq!(manuals_api::manual(&w.state, &mut bob, "kernel", "users", &en()).await.unwrap_err(), StatusCode::NOT_FOUND);
    assert_eq!(manuals_api::for_route(&w.state, &mut bob, "/users", &en()).await.map_err(fail)?, json!({ "manuals": [], "terms": [] }));

    let mut ann = w.who(&w.with_extras, &w.ann);
    let panel = manuals_api::for_route(&w.state, &mut ann, "/crm/contacts", &en()).await.map_err(fail)?;
    assert!(!keys(&panel["manuals"], "slug").contains(&"crm/index".to_string()));
    // The page's glossary: its own terms and general ones.
    let terms = manuals_api::glossary(&w.state, &mut ann, Some("/crm/contacts"), &en()).await.map_err(fail)?;
    assert_eq!(keys(&terms["terms"], "id"), ["crm/lead", "crm/note"]);
    // Kernel screens: the panel for `/apps` has the kernel's manual.
    let apps = manuals_api::for_route(&w.state, &mut ann, "/apps", &en()).await.map_err(fail)?;
    assert_eq!(keys(&apps["manuals"], "slug"), ["kernel/apps"]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_translation_is_used_when_there_is_one() -> TestResult {
    let Some(w) = World::new().await? else { return Ok(()) };
    let mut ann = w.who(&w.with_extras, &w.ann);
    let fr = vec!["fr-FR".to_string(), "fr".to_string(), "en".to_string()];
    let one = manuals_api::manual(&w.state, &mut ann, "crm", "contacts", &fr).await.map_err(fail)?;
    assert_eq!(one["title"], "Travailler avec les contacts");
    assert!(one["html"].as_str().unwrap_or("").contains("Nouveau"));
    // No French version: the default.
    assert_eq!(manuals_api::manual(&w.state, &mut ann, "crm", "index", &fr).await.map_err(fail)?["title"], "Getting started with CRM");
    assert_eq!(manuals_api::manual(&w.state, &mut ann, "crm", "contacts", &["de".to_string()]).await.map_err(fail)?["title"], "Working with contacts");
    Ok(())
}
