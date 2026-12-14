//! What the kernel does for a plugin that provides the scope people work in (`[plugin.meta] working_scope`) and a plugin
//! that keeps its data in it (see `host_db_audit.rs` for how to run). Both plugins are written by the test: `tenant`
//! provides `place`s, `notes` keeps `note` records per place.

use aether_core::company_db;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::databases::Databases;
use aether_core::plugin_manager::api::{effective_roles, run_system_call, run_user_call, run_visitor_call, working_choices};
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, load_plugin};
use aether_core::plugin_manager::company_models::{finish_scopes, migrate_scopes};
use aether_core::scheduler::{queue, worker};
use aether_core::state::AppState;
use serde_json::{Value, json};
use std::path::Path;
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const CUSTOMER: &str = "users:cust";
const STAFF: &str = "users:sam";
const NOTE_TABLE: &str = "mdl_jlkvwjkkjglqsr5pwe5m";
const NOTE_TITLE: &str = "fld_rgkw7qyogg52c6ej2w4n";

const TENANT_MANIFEST: &str = r#"
capabilities = ["db::query", "db::mutate", "org::scoped_role", "org::scope_database", "org::visit_scope", "events::subscribe"]
access_models = [{ name = "place", permissions = ["read", "write"] }, { name = "member", permissions = ["read", "write"] }]
public_functions = ["visit", "rule_scope_place_current", "rule_scope_place_allowed"]
public_capabilities = ["db::query", "org::visit_scope"]
public_access_models = [{ name = "place", permissions = ["read"] }]

[plugin.meta]
working_scope = "place"

[[roles]]
name = "portal"
label = "Portal user"

[[events]]
name = "aether.member_added"
direction = "listen"
handler = "on_member_added"
"#;

const TENANT_SCRIPT: &str = r#"
fn bare(id) { let s = id.to_string(); let at = s.index_of(":"); if at >= 0 { s.sub_string(at + 1) } else { s } }

fn add_place(input) {
    let place = db::create("place", #{ name: input.name, slug: input.slug, is_default: input.is_default == true });
    org::scope_database(#{ key: bare(place.id) });
    place
}

fn assign(input) {
    db::create("member", #{ user: input.user, place: input.place });
    if input.portal == true {
        org::scoped_role(#{ user: input.user, role: "tenant.portal", scope: "place", key: bare(input.place) });
    }
}

fn revoke_portal(input) {
    org::scoped_role(#{ user: input.user, role: "tenant.portal", scope: "place", key: bare(input.place), give: false });
}

fn on_member_added(input) {
    let extra = input.payload.extra;
    for id in extra.places { assign(#{ user: input.payload.user_id, place: id, portal: extra.portal }); }
}

// The places a person belongs to; someone who belongs to none works in the default one.
fn places_of(user) {
    let mine = db::find("member", #{ filter: #{ user: user }, limit: 100 }).map(|row| row.place);
    let out = [];
    for p in db::find("place", #{ limit: 100 }) {
        if (mine.len() == 0 && p.is_default == true) || mine.contains(p.id.to_string()) { out.push(p); }
    }
    out
}

fn default_key() {
    let found = db::find("place", #{ filter: #{ is_default: true }, limit: 1 });
    if found.len() > 0 { bare(found[0].id) } else { () }
}

fn rule_scope_place_choices(input) {
    places_of(input.user.to_string()).map(|p| #{ id: p.id.to_string(), name: p.name, is_default: p.is_default == true })
}

// A visitor or a job is in no place of their own: they are served by the default one.
fn rule_scope_place_allowed(input) {
    let c = context::get();
    if c.actor.kind != "user" { return [default_key()]; }
    places_of(c.actor.id.to_string()).map(|p| bare(p.id))
}

fn rule_scope_place_current(input) {
    let c = context::get();
    if c.company != () { return bare(c.company.id); }
    if c.actor.kind != "user" { default_key() } else { () }
}

fn rule_scope_place_keys(input) {
    db::find("place", #{ limit: 100 }).map(|p| #{ key: bare(p.id), id: p.id.to_string(), name: p.name })
}

fn visit(input) {
    let found = db::find("place", #{ filter: #{ slug: input.slug }, limit: 1 });
    if found.len() == 0 { throw "no such place"; }
    org::visit_scope(#{ key: bare(found[0].id), company: #{ id: found[0].id.to_string(), name: found[0].name, is_default: false } });
}
"#;

const NOTES_MANIFEST: &str = r#"
dependencies = ["tenant"]
capabilities = ["db::query", "db::mutate", "plugins::call", "scheduler::enqueue"]
access_models = [{ name = "note", permissions = ["read", "write"] }]
public_functions = ["public_add", "public_titles"]
public_capabilities = ["db::query", "db::mutate", "plugins::call", "scheduler::enqueue"]
public_access_models = [{ name = "note", permissions = ["read", "write"] }]

[data]
isolation = "tenant.place"
applies_to_models = "all"
"#;

const NOTES_SCRIPT: &str = r#"
fn add(input) { db::create("note", #{ title: input.title }) }

fn titles(input) { let out = []; for n in db::find("note", #{ limit: 100 }) { out.push(n.title); } out.sort(); out }

fn enter(input) { if input.place != () { plugins::invoke("tenant", "visit", #{ slug: input.place }); } }

fn public_add(input) {
    enter(input);
    db::create("note", #{ title: input.title });
    scheduler::enqueue("follow_up", #{});
}

fn public_titles(input) { enter(input); titles(input) }

fn follow_up(input) { db::create("note", #{ title: "from the job" }); }
"#;

fn models() -> [(&'static str, &'static str, String); 3] {
    let note = format!(r#"{{ "model_id": "{NOTE_TABLE}", "name": "note", "fields": [{{ "id": "{NOTE_TITLE}", "name": "title", "type": "string" }}] }}"#);
    [
        (
            "tenant",
            "place",
            r#"{ "model_id": "mdl_6xnjpwsg2hj4cspkcuad", "name": "place", "fields": [
                { "id": "fld_yp25fpgynaurjg5g6m5o", "name": "name", "type": "string" },
                { "id": "fld_3vhyxm552nsous7gilxq", "name": "slug", "type": "string" },
                { "id": "fld_2ig6ssqieco2xmy3pyvb", "name": "is_default", "type": "bool" } ] }"#
                .to_string(),
        ),
        (
            "tenant",
            "member",
            r#"{ "model_id": "mdl_4joenxogsj5xepk55hdw", "name": "member", "fields": [
                { "id": "fld_35bqdyhjlquk5eupbiou", "name": "user", "type": "string" },
                { "id": "fld_dhn7woz3k2bczydhdsxj", "name": "place", "type": "string" } ] }"#
                .to_string(),
        ),
        ("notes", "note", note),
    ]
}

async fn write_plugins(root: &Path) -> std::io::Result<()> {
    for (name, manifest, script) in [("tenant", TENANT_MANIFEST, TENANT_SCRIPT), ("notes", NOTES_MANIFEST, NOTES_SCRIPT)] {
        let dir = root.join(name);
        tokio::fs::create_dir_all(dir.join("models")).await?;
        let head = format!("[plugin]\nname = \"{name}\"\nlabel = \"{name}\"\nversion = \"0.1.0\"\nscript = \"main.rhai\"");
        tokio::fs::write(dir.join("plugin.toml"), format!("{head}{manifest}")).await?;
        tokio::fs::write(dir.join("main.rhai"), script).await?;
    }
    for (plugin, model, json) in models() {
        tokio::fs::write(root.join(plugin).join("models").join(format!("{model}.json")), json).await?;
    }
    Ok(())
}

fn bare(id: &str) -> String {
    id.split_once(':').map_or(id, |(_, key)| key).to_string()
}

struct Fixture {
    databases: Databases,
    state: AppState,
    _dir: tempfile::TempDir,
}

impl Fixture {
    /// One organization, `acme`, with a customer and a staff member and both plugins installed.
    async fn new(label: &str) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let namespace = format!("aether_tenant_{label}_{suffix}");
        aether_orm::migrate_core(&db, &format!("{namespace}core"), "main").await?;
        let databases = Databases::new(db.clone(), &namespace);
        aether_orm::migrate_org(&db, &format!("{namespace}acme"), "core").await?;
        db.use_ns(format!("{namespace}core")).use_db("main").await?;
        db.query("CREATE org_databases SET db_name = 'acme';").await?.check()?;

        let dir = tempfile::tempdir()?;
        let app_dir = dir.path().join("app");
        let packages = dir.path().join("packages");
        write_plugins(&packages).await?;
        for name in ["tenant", "notes"] {
            load_plugin(&databases.platform().await?, &app_dir, &packages.join(name)).await?;
        }
        for name in ["tenant", "notes"] {
            install_plugins(&databases, "acme", &[name.parse::<PluginSpec>()?]).await?;
        }
        let org = databases.org("acme").await?;
        for user in [CUSTOMER, STAFF] {
            org.query(format!("UPSERT org_users SET core_user_id = '{user}', display_name = '{user}', is_active = true WHERE core_user_id = '{user}';"))
                .await?
                .check()?;
        }
        let mut config = AetherConfig::default();
        config.app_dir = app_dir.clone();
        config.media = MediaConfig::default_for(&app_dir);
        config.security.secret_key = Some("a long test secret key for tenant scopes 1234".into());
        let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;
        Ok(Some(Self { databases, state, _dir: dir }))
    }

    async fn system(&self, plugin: &str, function: &str, payload: Value) -> Result<Value, String> {
        run_system_call(&self.state, "acme", plugin, function, payload, "t").await.map_err(|e| format!("{plugin}.{function}: {}", e.message))
    }

    async fn user(&self, user: &str, plugin: &str, function: &str, payload: Value) -> Result<Value, String> {
        run_user_call(&self.state, "acme", user, plugin, function, payload, "t").await.map_err(|e| format!("{plugin}.{function}: {}", e.message))
    }

    async fn visitor(&self, function: &str, payload: Value) -> Result<Value, String> {
        run_visitor_call(&self.state, "acme", "visitors:v1", "notes", function, payload, "t").await.map_err(|e| e.message)
    }

    /// The default place and a second one; returns their ids.
    async fn places(&self) -> Result<(String, String), String> {
        let mut ids = Vec::new();
        for (name, slug, is_default) in [("Head Office", "head", true), ("Shop Two", "shop-two", false)] {
            let made = self.system("tenant", "add_place", json!({ "name": name, "slug": slug, "is_default": is_default })).await?;
            ids.push(made["id"].as_str().ok_or("no place id")?.to_string());
        }
        Ok((ids[0].clone(), ids[1].clone()))
    }

    /// The note titles held in the database of `place`.
    async fn notes_in(&self, place: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let company = self.databases.company("acme", &bare(place)).await?;
        let mut response = company.query(format!("SELECT VALUE {NOTE_TITLE} FROM {NOTE_TABLE} ORDER BY {NOTE_TITLE};")).await?.check()?;
        Ok(response.take(0)?)
    }

    async fn run_queued_jobs(&self) -> TestResult {
        let org = self.state.org("acme").await?;
        loop {
            let jobs = queue::claim(&org, "test", &[], 10, 60).await?;
            if jobs.is_empty() {
                return Ok(());
            }
            for job in jobs {
                worker::run_job(&self.state, &org, "test", "acme", job, std::time::Duration::from_secs(60)).await;
            }
        }
    }
}

/// A plugin call that calls another is a deep future: the server runs it on 16 MiB worker threads
/// (`aether/src/main.rs`), and a test thread's 2 MiB is not enough in a debug build.
fn deep<F: Future<Output = TestResult>>(test: impl FnOnce() -> F + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
            runtime.block_on(test()).expect("test flow");
        })
        .expect("thread")
        .join()
        .expect("test thread");
}

#[test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
fn a_person_reads_and_writes_the_database_of_the_place_they_work_in() {
    deep(|| async {
        let Some(f) = Fixture::new("people").await? else { return Ok(()) };
        let (first, second) = f.places().await?;
        f.system("tenant", "assign", json!({ "user": STAFF, "place": first })).await?;
        f.system("tenant", "assign", json!({ "user": STAFF, "place": second })).await?;

        // Staff of both start in the default place; switching (as the shell does) moves what they write.
        f.user(STAFF, "notes", "add", json!({ "title": "at head" })).await?;
        let org = f.state.org("acme").await?;
        aether_core::company_context::remember(&org, STAFF, &second).await?;
        f.user(STAFF, "notes", "add", json!({ "title": "at shop" })).await?;
        assert_eq!(f.notes_in(&first).await?, ["at head"]);
        assert_eq!(f.notes_in(&second).await?, ["at shop"]);
        assert_eq!(f.user(STAFF, "notes", "titles", json!({})).await?, json!(["at shop"]));

        // A job or other kernel call is in no place: it is served by the default one.
        f.system("notes", "add", json!({ "title": "by the kernel" })).await?;
        assert_eq!(f.notes_in(&first).await?, ["at head", "by the kernel"]);
        assert_eq!(f.notes_in(&second).await?, ["at shop"]);
        Ok(())
    });
}

#[test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
fn an_invited_customer_gets_the_portal_of_one_place_and_nothing_else() {
    deep(|| async {
        let Some(f) = Fixture::new("portal").await? else { return Ok(()) };
        let (first, second) = f.places().await?;
        let org = f.state.org("acme").await?;

        // The kernel announces the invite; the listening plugin's job gives the access.
        let extra = json!({ "places": [second], "portal": true });
        aether_core::plugin_events::member_added(&org, "acme", CUSTOMER, "cust@shop.io", &extra, None).await;
        f.run_queued_jobs().await?;

        let grants = aether_core::roles::scoped_grants(&org, CUSTOMER).await?;
        assert_eq!(grants, [("tenant.portal".to_string(), format!("tenant.place:{}", bare(&second)))]);
        assert!(!aether_core::roles::roles_of(&org, CUSTOMER).await?.iter().any(|role| role == "tenant.portal"), "never an organization-wide right");
        assert!(effective_roles(&f.state, "acme", &org, CUSTOMER).await?.iter().any(|role| role == "tenant.portal"), "counts in their place");

        let theirs = working_choices(&f.state, "acme", CUSTOMER).await.ok_or("no choices")?;
        assert_eq!(theirs.len(), 1, "{theirs:?}");
        assert_eq!(theirs[0].id, second);
        f.user(CUSTOMER, "notes", "add", json!({ "title": "from the customer" })).await?;
        assert_eq!(f.notes_in(&second).await?, ["from the customer"]);
        assert!(f.notes_in(&first).await?.is_empty());

        f.system("tenant", "revoke_portal", json!({ "user": CUSTOMER, "place": second })).await?;
        assert!(aether_core::roles::scoped_grants(&org, CUSTOMER).await?.is_empty());
        assert!(!effective_roles(&f.state, "acme", &org, CUSTOMER).await?.iter().any(|role| role == "tenant.portal"));
        Ok(())
    });
}

#[test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
fn a_visitor_on_a_places_address_is_served_in_that_place() {
    deep(|| async {
        let Some(f) = Fixture::new("visitor").await? else { return Ok(()) };
        let (first, second) = f.places().await?;

        f.visitor("public_add", json!({ "place": "shop-two", "title": "hello" })).await?;
        assert_eq!(f.notes_in(&second).await?, ["hello"]);
        assert!(f.notes_in(&first).await?.is_empty(), "not in the default place");

        // The job the visitor's request queued is stamped with that place and runs there.
        let org = f.state.org("acme").await?;
        let mut response = org.query("SELECT VALUE scope FROM jobs WHERE function_name = 'follow_up';").await?.check()?;
        let queued: Vec<String> = response.take(0)?;
        assert_eq!(queued, [format!("tenant.place:{}", bare(&second))]);
        f.run_queued_jobs().await?;
        assert_eq!(f.notes_in(&second).await?, ["from the job", "hello"]);
        assert!(f.notes_in(&first).await?.is_empty());

        assert_eq!(f.visitor("public_titles", json!({ "place": "shop-two" })).await?, json!(["from the job", "hello"]));
        assert_eq!(f.visitor("public_titles", json!({})).await?, json!([]), "no address: the default place");
        let nowhere = f.visitor("public_titles", json!({ "place": "nope" })).await;
        assert!(nowhere.is_err(), "an address no place has is refused: {nowhere:?}");
        Ok(())
    });
}

/// Records made before models were kept per place (marked by a hidden `_scope` column in the organization's database).
#[test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
fn legacy_records_move_into_their_places_database_and_the_old_ones_go_on_finish() {
    deep(|| async {
        let Some(f) = Fixture::new("legacy").await? else { return Ok(()) };
        let organization = f.databases.org("acme").await?;
        let platform = f.databases.platform().await?;
        let defs = aether_core::plugin_manager::model_edit::models_of_version(&platform, "notes", "0.1.0").await?;
        let note = defs.into_iter().find(|def| def.name == "note").ok_or("no note model")?;
        let plans = aether_core::data_model::apply::plan_models(&organization, "notes", std::slice::from_ref(&note)).await?;
        aether_core::data_model::apply::apply_plans(&organization, &plans).await?;
        organization.query(format!("DEFINE FIELD IF NOT EXISTS _scope ON TABLE {NOTE_TABLE} TYPE option<string>;")).await?.check()?;
        let schema = aether_core::data_model::schemas_of(std::slice::from_ref(&note)).remove("note").ok_or("no schema")?;
        for (title, place) in [("a1", Some("alpha")), ("a2", Some("alpha")), ("b1", Some("beta")), ("old", None)] {
            let given = json!({ "title": title }).as_object().cloned().ok_or("object")?;
            let mut row = schema.encode_create(&given)?;
            if let Some(place) = place {
                row.insert("_scope".into(), json!(place));
            }
            organization.query(format!("CREATE {NOTE_TABLE} CONTENT $row;")).bind(("row", Value::Object(row))).await?.check()?;
        }

        // Without a place for the unmarked one, nothing is touched.
        let refused = migrate_scopes(&f.databases, "acme", None).await.err().map(|e| e.to_string());
        assert!(refused.is_some_and(|m| m.contains("--default-company")));
        assert!(company_db::list(&f.databases, "acme").await?.is_empty(), "and no database was made");

        let moved = migrate_scopes(&f.databases, "acme", Some("alpha")).await?;
        assert_eq!(moved.iter().map(|m| m.rows).sum::<u64>(), 4);
        assert_eq!(f.notes_in("alpha").await?, ["a1", "a2", "old"]);
        assert_eq!(f.notes_in("beta").await?, ["b1"]);
        // The old rows are still there, and the move says it is done.
        let mut response = organization.query(format!("SELECT count() AS n FROM {NOTE_TABLE} GROUP ALL;")).await?.check()?;
        let left: Vec<Value> = response.take(0)?;
        assert_eq!(left[0]["n"], json!(4));
        let again = migrate_scopes(&f.databases, "acme", Some("alpha")).await.err().map(|e| e.to_string());
        assert!(again.is_some_and(|m| m.contains("already")), "a second run is refused");

        finish_scopes(&f.databases, "acme").await?;
        let gone = organization.query(format!("SELECT count() AS n FROM {NOTE_TABLE} GROUP ALL;")).await.and_then(|r| r.check());
        assert!(gone.is_err(), "the table is gone from the organization's database");
        assert_eq!(f.notes_in("alpha").await?, ["a1", "a2", "old"], "and the place's records stay");
        Ok(())
    });
}
