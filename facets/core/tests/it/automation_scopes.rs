//! Automations on records kept per company, or shared by every organization (see `host_db_audit.rs` for how to run).

use aether_core::config_manager::models::AetherConfig;
use aether_core::plugin_manager::api::{run_system_call, run_system_call_in_scope};
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, load_plugin};
use aether_core::scheduler::worker::run_job;
use aether_core::state::AppState;
use aether_core_base::scheduler::queue;
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NOTE: &str = r#"{ "model_id": "mdl_a1b2c3d4e5", "name": "note", "fields": [
    { "id": "fld_a1b2c3d4e5", "name": "title", "type": "string" },
    { "id": "fld_b1b2c3d4e5", "name": "stamp", "type": "string" },
    { "id": "fld_c1b2c3d4e5", "name": "mark", "type": "string" },
    { "id": "fld_e1b2c3d4e5", "name": "swept", "type": "string" } ] }"#;

const TAG: &str = r#"{ "model_id": "mdl_d1b2c3d4e5", "name": "tag", "fields": [
    { "id": "fld_d1b2c3d4e5", "name": "label", "type": "string" },
    { "id": "fld_f1b2c3d4e5", "name": "stamp", "type": "string" } ] }"#;

const NOTE_AUTOMATIONS: &str = r#"{ "model": "note", "automations": [
    { "name": "stamp", "act_as": "lead", "on": { "create": true }, "do": [{ "set": { "stamp": "$record.title" } }] },
    { "name": "tell", "act_as": "lead", "on": { "create": true },
      "do": [{ "notify": { "to": "role:lead", "title": "New {{title}}", "body": "x" } }] },
    { "name": "sweep", "act_as": "lead", "on": { "schedule": { "cron": "0 9 * * *" } },
      "do": [{ "set": { "swept": "yes" } }] } ] }"#;

const TAG_AUTOMATIONS: &str = r#"{ "model": "tag", "automations": [
    { "name": "stamp", "act_as": "lead", "on": { "create": true }, "do": [{ "set": { "stamp": "$record.label" } }] },
    { "name": "tell", "act_as": "lead", "on": { "create": true },
      "do": [{ "notify": { "to": "role:lead", "title": "Tag {{label}}", "body": "x" } }] } ] }"#;

/// `boss` has the companies `a` and `b` and lets every person into `a` only.
const PROVIDER: &str = "fn rule_scope_grp_keys(input) { [#{ key: \"a\", name: \"A\" }, #{ key: \"b\", name: \"B\" }] }\n\
    fn rule_scope_grp_allowed(input) { [\"a\"] }\nfn rule_scope_grp_current(input) { \"a\" }\n";

struct World {
    state: AppState,
    db: std::sync::Arc<Surreal<Client>>,
    databases: aether_core::databases::Databases,
    _directory: tempfile::TempDir,
}

async fn write(root: &std::path::Path, name: &str, extra: &str, files: &[(&str, &str)]) -> std::io::Result<std::path::PathBuf> {
    let dir = root.join(name);
    for (path, text) in files {
        let path = dir.join(path);
        tokio::fs::create_dir_all(path.parent().unwrap_or(&dir)).await?;
        tokio::fs::write(path, text).await?;
    }
    let manifest = format!("[plugin]\nname = \"{name}\"\nlabel = \"{name}\"\nversion = \"0.1.0\"\nscript = \"main.rhai\"\n{extra}");
    tokio::fs::write(dir.join("plugin.toml"), manifest).await?;
    Ok(dir)
}

fn keeper(model: &str, dependencies: &str, isolation: &str) -> String {
    format!(
        "dependencies = [{dependencies}]\ncapabilities = [\"db::query\", \"db::mutate\"]\n\
         access_models = [{{ name = \"{model}\", permissions = [\"read\", \"write\"] }}]\n\
         [data]\nisolation = \"{isolation}\"\napplies_to_models = \"all\"\n[[roles]]\nname = \"lead\"\nlabel = \"Lead\"\n"
    )
}

impl World {
    async fn new(label: &str) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        Self::with_provider(label, PROVIDER).await
    }

    async fn with_provider(label: &str, provider: &str) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let namespace = format!("aether_automation_{label}_{suffix}");
        aether_orm::migrate_core(&db, &format!("{namespace}core"), "main").await?;
        let databases = aether_core::databases::Databases::new(db.clone(), &namespace);
        aether_orm::migrate_org(&db, &format!("{namespace}acme"), "core").await?;
        db.use_ns(format!("{namespace}core")).use_db("main").await?;
        db.query("CREATE org_databases SET db_name = 'acme';").await?.check()?;
        for key in ["a", "b"] {
            aether_core::company_db::create(&databases, "acme", key).await?;
        }

        let dir = tempfile::tempdir()?;
        let app_dir = dir.path().join("app");
        let packages = dir.path().join("packages");
        let mut config = AetherConfig::default();
        config.app_dir = app_dir.clone();
        config.media = aether_core::config_manager::models::MediaConfig::default_for(&app_dir);
        config.security.secret_key = Some("a long test secret key for scoped automations 12345".into());

        let boss = write(&packages, "boss", "capabilities = []\n", &[("main.rhai", provider)]).await?;
        let stuff = write(
            &packages,
            "stuff",
            &keeper("note", "\"boss\"", "boss.grp"),
            &[
                ("main.rhai", "fn add(input) { db::create(\"note\", input) }\n"),
                ("models/note.json", NOTE),
                ("automations/note.json", NOTE_AUTOMATIONS),
            ],
        )
        .await?;
        let commons = write(
            &packages,
            "commons",
            &keeper("tag", "", "platform"),
            &[
                ("main.rhai", "fn add(input) { db::create(\"tag\", input) }\n"),
                ("models/tag.json", TAG),
                ("automations/tag.json", TAG_AUTOMATIONS),
            ],
        )
        .await?;
        for path in [&boss, &stuff, &commons] {
            load_plugin(&databases.platform().await?, &app_dir, path).await?;
        }
        for name in ["boss", "stuff", "commons"] {
            install_plugins(&databases, "acme", &[name.parse::<PluginSpec>()?]).await?;
        }
        let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;
        let db = state.org("acme").await?;
        db.query("CREATE org_users SET core_user_id = 'users:ann';").await?.check()?;
        aether_core::roles::grant_by_id(&db, "users:ann", "stuff.lead").await?;
        aether_core::roles::grant_by_id(&db, "users:ann", "commons.lead").await?;
        Ok(Some(World { state, db, databases, _directory: dir }))
    }

    async fn add(&self, key: &str, title: &str) -> TestResult {
        run_system_call_in_scope(
            &self.state,
            "acme",
            "stuff",
            "add",
            json!({ "title": title }),
            "r",
            ("boss.grp".into(), key.into(), Value::Null),
        )
        .await
        .map_err(|error| error.message)?;
        Ok(())
    }

    /// A kernel command as `user`, from `stuff`'s editing screen.
    async fn command(&self, user: &str, command: &str, payload: Value) -> Result<Value, String> {
        let (_, mut host) = aether_core::plugin_manager::api::host_for_user(&self.state, "acme", user, "stuff", "admin", "r2")
            .await
            .map_err(|error| error.message)?;
        for capability in ["automation::read", "automation::run", "automation::manage", "automation::write"] {
            host.granted_capabilities.insert(capability.to_string());
        }
        aether_core::kernel::kernel_command(&host, command, payload)
            .await
            .map(|reply| reply["data"].clone())
            .map_err(|error| error.to_string())
    }

    /// A saved automation of ann's, written straight to the table, bound to company `key` if given.
    async fn saved(&self, name: &str, key: Option<&str>) -> TestResult {
        let scope = key.map_or(String::new(), |key| format!("scope = {{ spec: 'boss.grp', key: '{key}' }}, "));
        self.db
            .query(format!(
                "CREATE automation_definitions SET plugin = 'stuff', name = '{name}', model = 'note', model_table = 'mdl_a1b2c3d4e5', \
                 version = 'v1', creator = 'users:ann', active = true, {scope}\
                 body = {{ name: '{name}', on: {{ create: true }}, do: [{{ set: {{ mark: '{name}' }} }}] }};"
            ))
            .await?
            .check()?;
        Ok(())
    }

    /// `name:key` of every saved definition still in use.
    async fn bindings(&self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut response = self
            .db
            .query("SELECT VALUE string::join(':', name, scope.key ?? '-') FROM automation_definitions WHERE active = true AND creator != NONE;")
            .await?
            .check()?;
        let mut found: Vec<String> = response.take(0)?;
        found.sort();
        Ok(found)
    }

    /// Until nothing is left to do.
    async fn settle(&self) -> TestResult {
        for _ in 0..20 {
            let drained = aether_core::automation::drain(&self.state, "acme", 100).await?;
            let jobs = queue::claim(&self.db, "n1", &[], 20, 60).await?;
            let count = jobs.len();
            for job in jobs {
                run_job(&self.state, &self.db, "n1", "acme", job, std::time::Duration::from_secs(30)).await;
            }
            if drained + count == 0 {
                return Ok(());
            }
        }
        Err("automations never settled".into())
    }

    /// `title stamp mark swept` of every note of company `key`.
    async fn notes(&self, key: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let company = self.databases.company("acme", key).await?;
        let mut response = company
            .query("SELECT VALUE string::join(' ', fld_a1b2c3d4e5, fld_b1b2c3d4e5 ?? '-', fld_c1b2c3d4e5 ?? '-', fld_e1b2c3d4e5 ?? '-') FROM mdl_a1b2c3d4e5;")
            .await?
            .check()?;
        let mut found: Vec<String> = response.take(0)?;
        found.sort();
        Ok(found)
    }

    async fn runs(&self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut response = self
            .db
            .query("SELECT VALUE string::join(':', name, scope ?? '-', outcome, error ?? '') FROM automation_runs;")
            .await?
            .check()?;
        let mut found: Vec<String> = response.take(0)?;
        found.sort();
        Ok(found)
    }

    async fn notices(&self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut response = self.db.query("SELECT VALUE title FROM notifications;").await?.check()?;
        Ok(response.take(0)?)
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_write_in_a_scoped_database_triggers_the_automation_there() -> TestResult {
    let Some(world) = World::new("there").await? else {
        return Ok(());
    };
    world.add("b", "bee").await?;
    world.settle().await?;
    assert_eq!(world.notes("b").await?, ["bee bee - -"], "{:?}", world.runs().await?);
    assert!(world.notes("a").await?.is_empty());
    assert_eq!(world.runs().await?, ["stamp:b:succeeded:", "tell:b:succeeded:"]);
    // Ann holds the role but is not let into `b`: what happens there is not sent to her.
    assert!(world.notices().await?.is_empty());
    world.add("a", "ay").await?;
    world.settle().await?;
    assert_eq!(world.notices().await?, ["New ay"]);

    // A schedule walks every company's records.
    for now in ["2026-06-01T00:00:00Z", "2026-06-01T09:00:00Z"] {
        aether_core::automation::schedule(&world.state, "acme", now.parse()?).await?;
    }
    world.settle().await?;
    assert_eq!(world.notes("a").await?, ["ay ay - yes"], "{:?}", world.runs().await?);
    assert_eq!(world.notes("b").await?, ["bee bee - yes"], "{:?}", world.runs().await?);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_run_cannot_reach_another_scopes_records() -> TestResult {
    let Some(world) = World::new("reach").await? else {
        return Ok(());
    };
    // Ann's own automation, on a model she can open in company `a` only.
    world
        .db
        .query(
            "CREATE automation_definitions SET plugin = 'stuff', name = 'mine', model = 'note', model_table = 'mdl_a1b2c3d4e5', \
             version = 'v1', creator = 'users:ann', active = true, \
             body = { name: 'mine', on: { create: true }, do: [{ set: { mark: 'mine' } }] };",
        )
        .await?
        .check()?;
    world.add("a", "ay").await?;
    world.add("b", "bee").await?;
    world.settle().await?;
    assert_eq!(world.notes("a").await?, ["ay ay mine -"], "{:?}", world.runs().await?);
    assert_eq!(world.notes("b").await?, ["bee bee - -"]);
    assert!(!world.runs().await?.iter().any(|run| run.starts_with("mine:b")));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_shared_model_triggers_once() -> TestResult {
    let Some(world) = World::new("shared").await? else {
        return Ok(());
    };
    run_system_call(&world.state, "acme", "commons", "add", json!({ "label": "one" }), "r")
        .await
        .map_err(|error| error.message)?;
    let shared = world.databases.shared().await?;
    // What another organization wrote is that organization's to handle.
    shared
        .query("CREATE automation_outbox SET org = 'other', model = 'mdl_d1b2c3d4e5', record = 'mdl_d1b2c3d4e5:x', op = 'create', changed = [], depth = 0, chain = [], request_id = 'r';")
        .await?
        .check()?;
    world.settle().await?;
    world.settle().await?;
    // Records every organization shares are changed by the kernel alone: an organization's automation may not.
    assert_eq!(
        world.runs().await?,
        ["stamp:-:refused:not allowed: you may not change `tag` records here", "tell:-:succeeded:"]
    );
    assert_eq!(world.notices().await?, ["Tag one"]);
    let mut response = shared.query("SELECT VALUE org FROM automation_outbox;").await?.check()?;
    let left: Vec<String> = response.take(0)?;
    assert_eq!(left, ["other"]);
    Ok(())
}

/// The same provider, letting every person into both companies.
const BOTH: &str = "fn rule_scope_grp_keys(input) { [#{ key: \"a\", name: \"A\" }, #{ key: \"b\", name: \"B\" }] }\n\
    fn rule_scope_grp_allowed(input) { [\"a\", \"b\"] }\nfn rule_scope_grp_current(input) { \"a\" }\n";

fn mine() -> Value {
    json!({ "plugin": "stuff", "name": "mine", "model": "note", "label": "Mine",
        "on": { "create": true }, "do": [{ "set": { "mark": "mine" } }] })
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_saved_automation_belongs_to_the_company_it_was_made_in() -> TestResult {
    let Some(world) = World::with_provider("bound", BOTH).await? else {
        return Ok(());
    };
    // The company is the one the person works in; the payload has no say.
    let mut payload = mine();
    payload["scope"] = json!({ "spec": "boss.grp", "key": "b" });
    world.command("users:ann", "automation::save", payload).await?;
    assert_eq!(world.bindings().await?, ["mine:a"]);
    world.add("a", "ay").await?;
    world.add("b", "bee").await?;
    world.settle().await?;
    assert_eq!(world.notes("a").await?, ["ay ay mine -"], "{:?}", world.runs().await?);
    assert_eq!(world.notes("b").await?, ["bee bee - -"]);
    let listed = world.command("users:ann", "automation::list", json!({})).await?;
    assert_eq!(listed[0]["body"]["label"], "Mine", "{listed}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn everywhere_needs_an_administrator() -> TestResult {
    let Some(world) = World::with_provider("every", BOTH).await? else {
        return Ok(());
    };
    let mut payload = mine();
    payload["everywhere"] = json!(true);
    assert!(world.command("users:ann", "automation::save", payload.clone()).await.is_err());
    world.db.query("CREATE org_users SET core_user_id = 'users:bob';").await?.check()?;
    aether_core::roles::grant_by_id(&world.db, "users:bob", "org_admin").await?;
    world.command("users:bob", "automation::save", payload).await?;
    assert_eq!(world.bindings().await?, ["mine:-"]);
    world.add("a", "ay").await?;
    world.add("b", "bee").await?;
    world.settle().await?;
    assert_eq!(world.notes("a").await?, ["ay ay mine -"], "{:?}", world.runs().await?);
    assert_eq!(world.notes("b").await?, ["bee bee mine -"]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn list_shows_the_current_company_and_the_unbound() -> TestResult {
    let Some(world) = World::new("listed").await? else {
        return Ok(());
    };
    world.saved("of_a", Some("a")).await?;
    world.saved("of_b", Some("b")).await?;
    world.saved("free", None).await?;
    let listed = world.command("users:ann", "automation::list", json!({})).await?;
    let names: Vec<&str> = listed.as_array().into_iter().flatten().filter_map(|row| row["name"].as_str()).collect();
    assert_eq!(names, ["free", "of_a"], "{listed}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn editing_from_another_company_does_not_move_it() -> TestResult {
    let Some(world) = World::new("move").await? else {
        return Ok(());
    };
    world.saved("mine", Some("b")).await?;
    assert!(world.command("users:ann", "automation::save", mine()).await.is_err());
    assert_eq!(world.bindings().await?, ["mine:b"]);
    Ok(())
}

/// A provider that lets nobody into any company.
const NONE: &str = "fn rule_scope_grp_keys(input) { [#{ key: \"a\", name: \"A\" }] }\n\
    fn rule_scope_grp_allowed(input) { [] }\nfn rule_scope_grp_current(input) { \"\" }\n";

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_model_the_person_reads_nothing_of_is_not_offered() -> TestResult {
    let Some(world) = World::with_provider("offered", NONE).await? else {
        return Ok(());
    };
    let told = world.command("users:ann", "automation::sources", json!({})).await?;
    let offered: Vec<&str> = told["sources"].as_array().into_iter().flatten().filter_map(|s| s["plugin"].as_str()).collect();
    assert!(!offered.contains(&"stuff"), "{told}");
    Ok(())
}
