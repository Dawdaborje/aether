//! Automations from the write to the run log: dispatch, run, `set`, and the guards (see
//! `host_db_audit.rs` for how to run).

use aether_core::config_manager::models::AetherConfig;
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, load_plugin};
use aether_core::scheduler::worker::run_job;
use aether_core::state::AppState;
use aether_core_base::scheduler::queue;
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NOTE: &str = r#"{ "model_id": "mdl_a1b2c3d4e5", "name": "note", "label": "%note%", "fields": [
    { "id": "fld_a1b2c3d4e5", "name": "title", "label": "%title%", "type": "string" },
    { "id": "fld_b1b2c3d4e5", "name": "stamp", "type": "string" },
    { "id": "fld_c1b2c3d4e5", "name": "private", "type": "string" } ] }"#;

const RULES: &str = r#"{ "model": "note",
    "restrict": [{ "name": "secrets", "exempt_roles": ["lead"], "when": { "title": { "ne": "secret" } } }],
    "fields": [{ "fields": ["private"], "read_roles": ["lead"] }] }"#;

const SCRIPT: &str = "fn add(input) { db::create(\"note\", input) }\n\
    fn change(input) { db::update(\"note\", input.id, input.data) }\n\
    fn read(input) { db::get(\"note\", input.id) }\n\
    fn mark(input) { let id = if \"other\" in input { input.other } else { input.record.id };\n\
        db::update(\"note\", id, #{ stamp: input.mark }) }\n";

/// `late` is a whole template; `half` lacks its body.
const CATALOG: &str = r#"{ "note": "Note", "title": "Title",
    "late.subject": "Late: {title}", "late.body": "{title} is late", "half.subject": "Half" }"#;

const ACTIONS: &str = r#"[[automation_action]]
name = "mark"
function = "mark"
input = "schemas/mark.json"
[[automation_action]]
name = "bill"
function = "mark"
input = "schemas/mark.json"
capability = "invoice::create"
"#;

struct World {
    state: AppState,
    db: std::sync::Arc<Surreal<Client>>,
    packages: std::path::PathBuf,
    app_dir: std::path::PathBuf,
    databases: aether_core::databases::Databases,
    _directory: tempfile::TempDir,
}

async fn write_plugin(dir: &std::path::Path, capabilities: &str, automations: &str) -> std::io::Result<()> {
    for folder in ["models", "rules", "automations", "schemas"] {
        tokio::fs::create_dir_all(dir.join(folder)).await?;
    }
    let manifest = format!(
        "[plugin]\nname = \"notes\"\nlabel = \"Notes\"\nversion = \"0.1.0\"\nscript = \"main.rhai\"\n\
         capabilities = [{capabilities}]\naccess_models = [{{ name = \"note\", permissions = [\"read\", \"write\"] }}]\n\
         [[roles]]\nname = \"writer\"\nlabel = \"Writer\"\n[[roles]]\nname = \"lead\"\nlabel = \"Lead\"\n{ACTIONS}"
    );
    tokio::fs::create_dir_all(dir.join("i18n")).await?;
    tokio::fs::write(dir.join("i18n/en.json"), CATALOG).await?;
    tokio::fs::write(dir.join("i18n/fr.json"), r#"{ "late.subject": "En retard : {title}" }"#).await?;
    tokio::fs::write(dir.join("schemas/mark.json"), r#"{ "type": "object", "properties": { "mark": { "type": "string" }, "other": { "type": "string" } } }"#).await?;
    tokio::fs::write(dir.join("plugin.toml"), manifest).await?;
    tokio::fs::write(dir.join("main.rhai"), SCRIPT).await?;
    tokio::fs::write(dir.join("models/note.json"), NOTE).await?;
    tokio::fs::write(dir.join("rules/note.json"), RULES).await?;
    tokio::fs::write(
        dir.join("automations/note.json"),
        format!(r#"{{ "model": "note", "automations": [{automations}] }}"#),
    )
    .await
}

async fn write_tags(dir: &std::path::Path) -> std::io::Result<()> {
    for folder in ["models", "schemas"] {
        tokio::fs::create_dir_all(dir.join(folder)).await?;
    }
    let manifest = "[plugin]\nname = \"tags\"\nlabel = \"Tags\"\nversion = \"0.1.0\"\nscript = \"main.rhai\"\n\
        capabilities = [\"db::query\", \"db::mutate\"]\naccess_models = [{ name = \"tag\", permissions = [\"read\", \"write\"] }]\n\
        [[automation_action]]\nname = \"tag\"\nfunction = \"tag\"\ninput = \"schemas/tag.json\"\n";
    tokio::fs::write(dir.join("plugin.toml"), manifest).await?;
    tokio::fs::write(dir.join("main.rhai"), "fn tag(input) { db::create(\"tag\", #{ label: input.record.title }) }").await?;
    tokio::fs::write(dir.join("models/tag.json"), r#"{ "model_id": "mdl_d1b2c3d4e5", "name": "tag", "fields": [
        { "id": "fld_d1b2c3d4e5", "name": "label", "type": "string" } ] }"#).await?;
    tokio::fs::write(dir.join("schemas/tag.json"), r#"{ "type": "object" }"#).await
}

const STAMP: &str = r#"{ "name": "stamp", "act_as": "writer", "on": { "create": true },
    "do": [{ "set": { "stamp": "$record.title" } }] }"#;

impl World {
    /// An organization with the `notes` plugin installed with these automations.
    async fn new(label: &str, automations: &str) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        Self::build(label, automations, false).await
    }

    /// With `tags`, `notes` depends on the `tags` plugin, which offers the action `tag`.
    async fn build(label: &str, automations: &str, tags: bool) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        Self::build_full(label, automations, tags, "en", "").await
    }

    /// With the server's language `locale` and `capabilities` added to the plugin's.
    async fn build_full(
        label: &str,
        automations: &str,
        tags: bool,
        locale: &str,
        capabilities: &str,
    ) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let namespace = format!("aether_auto_{label}_{suffix}");
        aether_orm::migrate_core(&db, &format!("{namespace}core"), "main").await?;
        let databases = aether_core::databases::Databases::new(db.clone(), &namespace);
        aether_orm::migrate_org(&db, &format!("{namespace}acme"), "core").await?;
        db.use_ns(format!("{namespace}core")).use_db("main").await?;
        db.query("CREATE org_databases SET db_name = 'acme';").await?.check()?;

        let directory = tempfile::tempdir()?;
        let app_dir = directory.path().join("app");
        let packages = directory.path().join("packages");
        let mut config = AetherConfig::default();
        config.app_dir = app_dir.clone();
        config.media = aether_core::config_manager::models::MediaConfig::default_for(&app_dir);
        config.security.secret_key = Some("a long test secret key for automations 123456789".into());
        config.i18n.default_locale = locale.to_string();

        let package = packages.join("notes");
        write_plugin(&package, &format!("\"db::query\", \"db::mutate\"{capabilities}"), automations).await?;
        let mut specs = vec!["notes".parse::<PluginSpec>()?];
        if tags {
            let other = packages.join("tags");
            write_tags(&other).await?;
            load_plugin(&databases.platform().await?, &app_dir, &other).await?;
            specs.insert(0, "tags".parse::<PluginSpec>()?);
            let manifest = tokio::fs::read_to_string(package.join("plugin.toml")).await?;
            let manifest = manifest.replacen("script =", "dependencies = [\"tags\"]\nscript =", 1);
            tokio::fs::write(package.join("plugin.toml"), manifest).await?;
        }
        load_plugin(&databases.platform().await?, &app_dir, &package).await?;
        install_plugins(&databases, "acme", &specs).await?;
        let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;
        let db = state.org("acme").await?;
        Ok(Some(Self { state, db, packages, app_dir, databases, _directory: directory }))
    }

    async fn call(&self, function: &str, payload: Value) -> Result<Value, Box<dyn std::error::Error>> {
        aether_core::plugin_manager::api::run_system_call(&self.state, "acme", "notes", function, payload, "r1")
            .await
            .map_err(|error| error.message.into())
    }

    async fn add(&self, title: &str) -> Result<String, Box<dyn std::error::Error>> {
        let made = self.call("add", json!({ "title": title })).await?;
        Ok(made["id"].as_str().ok_or_else(|| format!("no id in {made}"))?.to_string())
    }

    async fn title(&self, id: &str, title: &str) -> TestResult {
        self.call("change", json!({ "id": id, "data": { "title": title } })).await?;
        Ok(())
    }

    async fn drain(&self) -> Result<usize, Box<dyn std::error::Error>> {
        Ok(aether_core::automation::drain(&self.state, "acme", 100).await?)
    }

    /// Claim and run what is queued.
    async fn work(&self) -> Result<usize, Box<dyn std::error::Error>> {
        let jobs = queue::claim(&self.db, "n1", &[], 20, 60).await?;
        let count = jobs.len();
        for job in jobs {
            run_job(&self.state, &self.db, "n1", "acme", job, std::time::Duration::from_secs(30)).await;
        }
        Ok(count)
    }

    /// Until nothing is left to do.
    async fn settle(&self) -> TestResult {
        for _ in 0..20 {
            if self.drain().await? + self.work().await? == 0 {
                return Ok(());
            }
        }
        Err("automations never settled".into())
    }

    async fn runs(&self) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
        let mut response = self
            .db
            .query("SELECT name, outcome, error, actions, depth, <string> queued_at AS queued_at FROM automation_runs ORDER BY queued_at;")
            .await?
            .check()?;
        Ok(response.take(0)?)
    }

    async fn member(&self, user: &str, role: &str) -> TestResult {
        self.db.query("CREATE org_users SET core_user_id = $user;").bind(("user", user.to_string())).await?.check()?;
        aether_core::roles::grant_by_id(&self.db, user, role).await?;
        Ok(())
    }

    /// `title|body|actors` of every notification.
    async fn notices(&self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut response = self.db.query("SELECT title, body, audience_actors, created_at FROM notifications ORDER BY created_at;").await?.check()?;
        let rows: Vec<Value> = response.take(0)?;
        Ok(rows.iter().map(|row| format!("{}|{}|{}", row["title"].as_str().unwrap_or(""), row["body"].as_str().unwrap_or(""), row["audience_actors"])).collect())
    }

    async fn jobs(&self) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
        let mut response = self.db.query("SELECT state, attempts FROM jobs;").await?.check()?;
        Ok(response.take(0)?)
    }

    async fn stamp(&self, id: &str) -> Result<Value, Box<dyn std::error::Error>> {
        Ok(self.call("read", json!({ "id": id })).await?["stamp"].clone())
    }
}

fn outcomes(runs: &[Value]) -> Vec<String> {
    runs.iter()
        .map(|run| format!("{}:{}:{}", run["name"].as_str().unwrap_or("?"), run["outcome"].as_str().unwrap_or("?"), run["error"].as_str().unwrap_or("")))
        .collect()
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_new_record_is_set_once_and_the_run_log_has_a_trace_per_action() -> TestResult {
    let Some(world) = World::new("set", STAMP).await? else {
        return Ok(());
    };
    let id = world.add("one").await?;
    assert_eq!(world.drain().await?, 1);
    let jobs = queue::claim(&world.db, "n1", &[], 5, 60).await?;
    assert_eq!(jobs.len(), 1);
    // The same job twice, as after a worker that died between the change and saying so.
    for _ in 0..2 {
        aether_core::automation::run(&world.state, "acme", &jobs[0]).await.map_err(|(message, _)| message)?;
    }
    assert_eq!(world.stamp(&id).await?, "one");
    let runs = world.runs().await?;
    assert_eq!(outcomes(&runs), ["stamp:succeeded:"]);
    assert_eq!(runs[0]["actions"][0]["kind"], "set", "{runs:?}");
    assert_eq!(runs[0]["actions"][0]["outcome"], "succeeded");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_trigger_is_not_lost_when_the_worker_dies_after_claiming() -> TestResult {
    let Some(world) = World::new("lease", STAMP).await? else {
        return Ok(());
    };
    let id = world.add("one").await?;
    world.drain().await?;
    assert_eq!(queue::claim(&world.db, "dead", &[], 5, 1).await?.len(), 1);
    tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
    assert_eq!(world.work().await?, 1);
    assert_eq!(world.stamp(&id).await?, "one");
    assert_eq!(outcomes(&world.runs().await?), ["stamp:succeeded:"]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn an_automation_cannot_loop_past_depth_4() -> TestResult {
    // Five automations, each handing the record to the next.
    let steps: Vec<String> = (1..=5)
        .map(|n| {
            format!(
                r#"{{ "name": "step{n}", "act_as": "writer", "on": {{ "update": true }}, "when": {{ "title": "{n}" }},
                    "do": [{{ "set": {{ "title": "{}" }} }}] }}"#,
                n + 1
            )
        })
        .collect();
    let Some(world) = World::new("depth", &steps.join(",")).await? else {
        return Ok(());
    };
    let id = world.add("one").await?;
    world.title(&id, "1").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    let expected = ["step1:succeeded:", "step2:succeeded:", "step3:succeeded:", "step4:succeeded:", "step5:skipped:depth"];
    assert_eq!(outcomes(&runs), expected, "{runs:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_repeat_in_one_chain_is_stopped() -> TestResult {
    let flip = r#"{ "name": "to_b", "act_as": "writer", "on": { "update": true }, "when": { "title": "a" },
        "do": [{ "set": { "title": "b" } }] },
        { "name": "to_a", "act_as": "writer", "on": { "update": true }, "when": { "title": "b" },
        "do": [{ "set": { "title": "a" } }] }"#;
    let Some(world) = World::new("flip", flip).await? else {
        return Ok(());
    };
    let id = world.add("start").await?;
    world.title(&id, "a").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(outcomes(&runs), ["to_b:succeeded:", "to_a:succeeded:", "to_b:skipped:loop"], "{runs:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_refused_run_is_not_retried() -> TestResult {
    let Some(world) = World::new("refused", STAMP).await? else {
        return Ok(());
    };
    // The automation's role may not see the record that started it.
    let id = world.add("secret").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(runs[0]["outcome"], "refused", "{runs:?}");
    assert_eq!(world.stamp(&id).await?, Value::Null);
    let jobs = world.jobs().await?;
    assert_eq!((&jobs[0]["state"], &jobs[0]["attempts"]), (&json!("succeeded"), &json!(1)), "{jobs:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_queued_run_of_a_removed_version_is_refused_with_version_gone() -> TestResult {
    let Some(world) = World::new("gone", STAMP).await? else {
        return Ok(());
    };
    let id = world.add("one").await?;
    world.drain().await?;
    world.db.query("UPDATE automation_definitions SET active = false;").await?.check()?;
    world.work().await?;
    assert_eq!(outcomes(&world.runs().await?), ["stamp:refused:version_gone"]);
    assert_eq!(world.stamp(&id).await?, Value::Null);
    Ok(())
}

const TELL: &str = r#"{ "name": "tell", "act_as": "writer", "on": { "create": true },
    "do": [{ "notify": { "to": "role:lead", "title": "New {{title}}", "body": "{{ title }} [{{private}}]" } }] }"#;

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn notify_reaches_the_role_holders_and_hidden_fields_render_empty() -> TestResult {
    let Some(world) = World::new("notify", TELL).await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.lead").await?;
    world.call("add", json!({ "title": "one", "private": "s3cret" })).await?;
    world.drain().await?;
    let jobs = queue::claim(&world.db, "n1", &[], 5, 60).await?;
    aether_core::automation::run(&world.state, "acme", &jobs[0]).await.map_err(|(message, _)| message)?;
    assert_eq!(outcomes(&world.runs().await?), ["tell:succeeded:"]);
    assert_eq!(world.notices().await?, [r#"New one|one []|["users:ann"]"#]);
    // Handed out again after the outcome was lost: what was sent is not sent twice.
    world.db.query("UPDATE automation_runs SET outcome = 'failed';").await?.check()?;
    aether_core::automation::run(&world.state, "acme", &jobs[0]).await.map_err(|(message, _)| message)?;
    assert_eq!(world.notices().await?.len(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_message_cap_refuses_and_the_run_goes_on() -> TestResult {
    let twice = r#"{ "name": "twice", "act_as": "writer", "on": { "create": true }, "do": [
        { "notify": { "to": "role:lead", "title": "a", "body": "a" } },
        { "notify": { "to": "role:lead", "title": "b", "body": "b" } },
        { "set": { "stamp": "went on" } } ] }"#;
    let Some(world) = World::new("cap", twice).await? else {
        return Ok(());
    };
    world.db.query("CREATE settings_items SET label = 'cap', s_key = 'automation.max_messages_per_hour', s_value = 1, is_secret = false;").await?.check()?;
    world.member("users:ann", "notes.lead").await?;
    let id = world.add("one").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(outcomes(&runs), ["twice:succeeded:"], "{runs:?}");
    assert_eq!(runs[0]["actions"][1]["outcome"], "refused", "{runs:?}");
    assert_eq!(runs[0]["actions"][1]["detail"], "messages", "{runs:?}");
    assert_eq!(world.notices().await?.len(), 1);
    assert_eq!(world.stamp(&id).await?, "went on");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn call_runs_as_the_automation_not_the_system() -> TestResult {
    let mark = r#"{ "name": "mark", "act_as": "writer", "on": { "update": true },
        "do": [{ "call": "notes.mark", "with": { "mark": "called", "other": "$record.title" } }] }"#;
    let Some(world) = World::new("call", mark).await? else {
        return Ok(());
    };
    let open = world.add("open").await?;
    let secret = world.add("secret").await?;
    let id = world.add("one").await?;
    world.title(&id, &open).await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(world.stamp(&open).await?, "called", "{runs:?}");
    world.title(&id, &secret).await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(runs.last().ok_or("no run")?["outcome"], "refused", "{runs:?}");
    assert_eq!(world.stamp(&secret).await?, Value::Null);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn call_reaches_a_dependencys_action() -> TestResult {
    let tag = r#"{ "name": "tag", "act_as": "writer", "on": { "create": true }, "do": [{ "call": "tags.tag" }] }"#;
    let Some(world) = World::build("dep", tag, true).await? else {
        return Ok(());
    };
    world.add("one").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(outcomes(&runs), ["tag:succeeded:"], "{runs:?}");
    let mut response = world.db.query("SELECT VALUE fld_d1b2c3d4e5 FROM mdl_d1b2c3d4e5;").await?.check()?;
    let labels: Vec<String> = response.take(0)?;
    assert_eq!(labels, ["one"]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn call_without_the_actions_capability_is_refused() -> TestResult {
    let bill = r#"{ "name": "bill", "act_as": "writer", "on": { "create": true },
        "do": [{ "call": "notes.bill", "with": { "mark": "billed" } }] }"#;
    let Some(world) = World::new("bill", bill).await? else {
        return Ok(());
    };
    let id = world.add("one").await?;
    world.settle().await?;
    assert_eq!(outcomes(&world.runs().await?), ["bill:refused:capability"]);
    assert_eq!(world.stamp(&id).await?, Value::Null);
    Ok(())
}

const COMMANDS: &str = "\"db::query\", \"db::mutate\", \"automation::read\", \"automation::run\", \"automation::manage\"";

impl World {
    /// Upgrade-free: the plugin gets the automation capabilities before anyone calls a command.
    async fn command(&self, user: &str, command: &str, payload: Value) -> Result<Value, String> {
        let (_, mut host) = aether_core::plugin_manager::api::host_for_user(&self.state, "acme", user, "notes", "admin", "r2")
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

    async fn count(&self, table: &str) -> Result<i64, Box<dyn std::error::Error>> {
        let mut response = self.db.query(format!("SELECT VALUE count() FROM {table} GROUP ALL;")).await?.check()?;
        let count: Vec<i64> = response.take(0)?;
        Ok(count.first().copied().unwrap_or(0))
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn administrators_list_switch_off_and_retry_and_each_change_is_audited() -> TestResult {
    let Some(world) = World::new("admin", STAMP).await? else {
        return Ok(());
    };
    world.member("users:bob", "org_admin").await?;
    world.member("users:ann", "notes.lead").await?;
    assert_eq!(world.command("users:ann", "automation::list", json!({})).await?, json!([]), "her own only");
    let listed = world.command("users:bob", "automation::list", json!({})).await?;
    assert_eq!((&listed[0]["plugin"], &listed[0]["name"], &listed[0]["enabled"]), (&json!("notes"), &json!("stamp"), &json!(true)), "{listed}");

    let which = json!({ "plugin": "notes", "name": "stamp" });
    world.command("users:bob", "automation::disable", which.clone()).await?;
    world.add("off").await?;
    world.settle().await?;
    assert_eq!(world.runs().await?.len(), 0);
    world.command("users:bob", "automation::enable", which).await?;
    let audited: Vec<Value> = world.db.query("SELECT actor_id FROM data_access WHERE model = 'automation_state';").await?.take(0)?;
    assert_eq!(audited.len(), 2, "{audited:?}");

    let id = world.add("one").await?;
    world.drain().await?;
    world.db.query("UPDATE automation_runs SET outcome = 'dead'; UPDATE jobs SET state = 'succeeded';").await?.check()?;
    let runs = world.command("users:bob", "automation::runs", json!({ "outcome": "dead" })).await?;
    assert_eq!(runs[0]["record"], json!(id), "{runs}");
    assert!(runs[0].get("trigger").is_none(), "the record's values stay out: {runs}");
    let run = json!({ "run": runs[0]["id"] });
    world.command("users:bob", "automation::retry", run.clone()).await?;
    assert!(world.command("users:bob", "automation::retry", run).await.is_err());
    world.settle().await?;
    assert_eq!(world.stamp(&id).await?, "one");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_manual_run_needs_read_access_and_runs_as_the_automation() -> TestResult {
    let press = r#"{ "name": "press", "act_as": "writer", "on": { "manual": true }, "do": [{ "set": { "stamp": "pressed" } }] }"#;
    let Some(world) = World::new("manual", press).await? else {
        return Ok(());
    };
    world.member("users:cat", "notes.writer").await?;
    let open = world.add("open").await?;
    let secret = world.add("secret").await?;
    let run = |record: &str| json!({ "plugin": "notes", "name": "press", "record": record });
    assert!(world.command("users:cat", "automation::run", run(&secret)).await.is_err());
    world.command("users:cat", "automation::run", run(&open)).await?;
    world.settle().await?;
    assert_eq!(world.stamp(&open).await?, "pressed", "{:?}", world.runs().await?);
    assert_eq!(world.stamp(&secret).await?, Value::Null);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn simulate_executes_nothing() -> TestResult {
    let both = r#"{ "name": "both", "act_as": "writer", "on": { "create": true }, "when": { "title": { "ne": "no" } }, "do": [
        { "set": { "stamp": "$record.title" } }, { "notify": { "to": "role:lead", "title": "New {{title}}", "body": "b" } },
        { "notify": { "to": "role:lead", "template": "late", "via": ["app", "email"] } } ] }"#;
    let Some(world) = World::new("dry", both).await? else {
        return Ok(());
    };
    world.member("users:bob", "org_admin").await?;
    world.lead("users:ann", Some("ann@example.com")).await?;
    world.lead("users:cat", None).await?;
    let id = world.add("one").await?;
    world.db.query("DELETE automation_outbox;").await?.check()?;
    let told = world
        .command("users:bob", "automation::simulate", json!({ "plugin": "notes", "name": "both", "record": id }))
        .await?;
    assert_eq!(told[0]["matches"], true, "{told}");
    assert_eq!(told[0]["actions"][0]["would"], json!({ "stamp": "one" }), "{told}");
    assert_eq!(told[0]["actions"][1]["would"]["title"], "New one", "{told}");
    assert_eq!(told[0]["actions"][1]["would"]["via"], json!(["app"]), "{told}");
    assert_eq!(
        told[0]["actions"][2]["would"],
        // How many have an address, not the addresses: a member may dry-run their own draft.
        json!({ "to": ["users:ann", "users:cat"], "via": ["app", "email"], "title": "Late: one", "body": "one is late", "emails": 1 }),
        "{told}"
    );
    assert_eq!(world.stamp(&id).await?, Value::Null);
    for table in ["automation_outbox", "automation_runs", "jobs", "notifications"] {
        assert_eq!(world.count(table).await?, 0, "{table}");
    }
    Ok(())
}

fn at(time: &str) -> chrono::DateTime<chrono::Utc> {
    time.parse().unwrap_or_default()
}

impl World {
    async fn tick(&self, time: &str) -> Result<usize, Box<dyn std::error::Error>> {
        Ok(aether_core::automation::schedule(&self.state, "acme", at(time)).await?)
    }

    async fn give(&self, id: &str, stamp: &str) -> TestResult {
        self.call("change", json!({ "id": id, "data": { "stamp": stamp } })).await?;
        Ok(())
    }
}

fn assign(strategy: &str) -> String {
    format!(
        r#"{{ "name": "give", "act_as": "writer", "on": {{ "update": {{ "fields": ["title"] }} }}, "when": {{ "title": "go" }},
            "do": [{{ "assign": {{ "field": "stamp", "from": "role:writer", "strategy": "{strategy}" }} }}] }}"#
    )
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn round_robin_takes_turns_and_least_loaded_picks_the_freest() -> TestResult {
    for (strategy, expected) in [("round_robin", ["users:a", "users:b", "users:a"]), ("least_loaded", ["users:b", "users:a", "users:b"])] {
        let Some(world) = World::new(strategy, &assign(strategy)).await? else {
            return Ok(());
        };
        world.member("users:a", "notes.writer").await?;
        world.member("users:b", "notes.writer").await?;
        if strategy == "least_loaded" {
            // `a` already holds one note.
            let held = world.add("held").await?;
            world.give(&held, "users:a").await?;
        }
        let mut given = Vec::new();
        for _ in 0..3 {
            let id = world.add("new").await?;
            world.title(&id, "go").await?;
            world.settle().await?;
            given.push(world.stamp(&id).await?);
        }
        // Least loaded: ties go to the first name.
        assert_eq!(given, expected, "{:?}", world.runs().await?);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn assigning_from_a_role_no_one_holds_is_refused() -> TestResult {
    let Some(world) = World::new("nobody", &assign("round_robin")).await? else {
        return Ok(());
    };
    let id = world.add("new").await?;
    world.title(&id, "go").await?;
    world.settle().await?;
    assert_eq!(outcomes(&world.runs().await?), ["give:refused:no one holds `writer`"]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_schedule_runs_once_per_slot_in_the_organizations_time_zone() -> TestResult {
    let sweep = r#"{ "name": "sweep", "act_as": "writer", "on": { "schedule": { "cron": "0 9 * * *" } },
        "when": { "stamp": { "null": true } }, "do": [{ "set": { "stamp": "swept" } }] }"#;
    let Some(world) = World::new("cron", sweep).await? else {
        return Ok(());
    };
    world.db.query("CREATE settings_items SET label = 'zone', s_key = 'org.timezone', s_value = 'Europe/Stockholm', is_secret = false;").await?.check()?;
    let id = world.add("one").await?;
    // Nothing was due before it was first seen; 09:00 in Stockholm is 07:00 UTC in June.
    assert_eq!(world.tick("2026-06-01T00:00:00Z").await?, 0);
    assert_eq!(world.tick("2026-06-01T06:59:00Z").await?, 0);
    let (one, two) = tokio::join!(world.tick("2026-06-01T07:00:00Z"), world.tick("2026-06-01T07:00:00Z"));
    assert_eq!(one.unwrap_or(0) + two.unwrap_or(0), 1);
    assert_eq!(world.tick("2026-06-01T07:01:00Z").await?, 0);
    world.settle().await?;
    assert_eq!(world.stamp(&id).await?, "swept", "{:?}", world.runs().await?);
    // The next day the record no longer matches `when`.
    assert_eq!(world.tick("2026-06-02T07:00:00Z").await?, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn an_invalid_time_zone_is_refused() -> TestResult {
    let Some(world) = World::new("zone", STAMP).await? else {
        return Ok(());
    };
    world.state.core().await?.query("CREATE gl_settings_items SET label = 'zone', s_key = 'org.timezone', s_value = 'UTC', is_secret = false;").await?.check()?;
    let org = aether_core::tenancy::OrgRef { slug: "acme".into(), db_name: "acme".into() };
    let set = |zone: &str| aether_core::application::settings::set_setting(&world.state, "org.timezone", json!(zone), Some(&org));
    assert!(set("Mars/Olympus").await.is_err());
    set("Europe/Stockholm").await?;
    Ok(())
}

fn saved(name: &str, when: Value, set: &str) -> Value {
    json!({ "plugin": "notes", "name": name, "model": "note", "on": { "create": true }, "when": when,
            "do": [{ "set": { "stamp": set } }] })
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_saved_automation_can_never_do_more_than_its_creator() -> TestResult {
    let Some(world) = World::new("saved", STAMP).await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.lead").await?;
    world.command("users:ann", "automation::save", saved("mine", json!({}), "mine")).await?;
    // A lead sees secret notes, the writer role the shipped automation acts as does not.
    let secret = world.add("secret").await?;
    world.settle().await?;
    assert_eq!(world.stamp(&secret).await?, "mine", "{:?}", world.runs().await?);
    // The role is taken away: the automation loses it too, and says nothing about what she cannot see.
    world.db.query("DELETE org_user_roles;").await?.check()?;
    let before = world.runs().await?.len();
    let hidden = world.add("secret").await?;
    world.settle().await?;
    assert_eq!(world.stamp(&hidden).await?, Value::Null);
    assert_eq!(world.runs().await?.len(), before + 1, "only the shipped one ran: {:?}", world.runs().await?);
    // Her account is switched off.
    world.db.query("UPDATE org_users SET is_active = false WHERE core_user_id = 'users:ann';").await?.check()?;
    let open = world.add("open").await?;
    world.settle().await?;
    assert_eq!(world.stamp(&open).await?, "open", "the shipped one only");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn saving_is_checked_and_belongs_to_the_person() -> TestResult {
    let Some(world) = World::new("owned", STAMP).await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.writer").await?;
    world.member("users:cat", "notes.writer").await?;
    world.member("users:bob", "org_admin").await?;
    let save = |user: &'static str, what: Value| world.command(user, "automation::save", what);
    // Unknown field, a condition on a field she cannot read, and the name of a shipped one.
    assert!(save("users:ann", saved("a", json!({ "gone": 1 }), "x")).await.is_err());
    assert!(save("users:ann", saved("a", json!({ "private": "x" }), "x")).await.is_err());
    assert!(save("users:ann", saved("stamp", json!({}), "x")).await.is_err());
    // Whom it acts for is never taken from the payload.
    let mut forged = saved("a", json!({}), "x");
    forged["act_as"] = json!("lead");
    forged["creator"] = json!("users:bob");
    save("users:ann", forged).await?;
    let listed = world.command("users:ann", "automation::list", json!({})).await?;
    assert_eq!((&listed[0]["name"], &listed[0]["creator"]), (&json!("a"), &json!("users:ann")), "{listed}");
    let which = json!({ "plugin": "notes", "name": "a" });
    assert_eq!(world.command("users:cat", "automation::list", json!({})).await?, json!([]));
    assert!(save("users:cat", saved("a", json!({}), "y")).await.is_err());
    assert!(world.command("users:cat", "automation::delete", which.clone()).await.is_err());
    // Another person cannot press its button and borrow its creator's rights.
    let mut button = saved("button", json!({}), "z");
    button["on"] = json!({ "manual": true });
    save("users:ann", button).await?;
    let open = world.add("open").await?;
    let press = json!({ "plugin": "notes", "name": "button", "record": open });
    assert!(world.command("users:cat", "automation::run", press.clone()).await.is_err());
    world.command("users:ann", "automation::run", press).await?;
    world.command("users:ann", "automation::delete", json!({ "plugin": "notes", "name": "button" })).await?;
    // An upgrade of the plugin leaves saved ones alone.
    let spec: PluginSpec = "notes".parse()?;
    install_plugins(&world.databases, "acme", &[spec]).await?;
    assert_eq!(world.command("users:ann", "automation::list", json!({})).await?[0]["name"], "a");
    world.command("users:bob", "automation::delete", which).await?;
    assert_eq!(world.command("users:ann", "automation::list", json!({})).await?, json!([]));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_set_without_the_capability_is_refused_at_load() -> TestResult {
    let Some(world) = World::new("caps", STAMP).await? else {
        return Ok(());
    };
    let package = world.packages.join("notes");
    write_plugin(&package, "\"db::query\"", STAMP).await?;
    let refused = load_plugin(&world.databases.platform().await?, &world.app_dir, &package).await;
    let message = refused.err().ok_or("loaded")?.to_string();
    assert!(message.contains("db::mutate"), "{message}");
    Ok(())
}

/// The example in `docs/plugin/automations.md` is installed as written and does what the guide says.
#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_guides_example_works_as_written() -> TestResult {
    let Some(world) = World::new("guide", "").await? else {
        return Ok(());
    };
    let guide = include_str!("../../../../docs/plugin/automations.md");
    let blocks: Vec<&str> = guide
        .split("```")
        .skip(1)
        .step_by(2)
        .filter_map(|block| block.strip_prefix("toml\n").or_else(|| block.strip_prefix("json\n")))
        .collect();
    let dir = world.packages.join("helpdesk");
    for folder in ["models", "automations"] {
        tokio::fs::create_dir_all(dir.join(folder)).await?;
    }
    tokio::fs::write(dir.join("plugin.toml"), blocks[0]).await?;
    tokio::fs::write(dir.join("models/ticket.json"), blocks[1]).await?;
    tokio::fs::write(dir.join("automations/ticket.json"), blocks[2]).await?;
    tokio::fs::write(
        dir.join("main.rhai"),
        "fn add(input) { db::create(\"ticket\", input) }\n\
         fn solve(input) { db::update(\"ticket\", input.id, #{ status: \"solved\" }) }\n",
    )
    .await?;
    load_plugin(&world.databases.platform().await?, &world.app_dir, &dir).await?;
    install_plugins(&world.databases, "acme", &["helpdesk".parse::<PluginSpec>()?]).await?;
    world.member("users:ann", "helpdesk.agent").await?;
    world.member("users:lee", "helpdesk.lead").await?;

    let call = async |function: &str, payload: Value| {
        aether_core::plugin_manager::api::run_system_call(&world.state, "acme", "helpdesk", function, payload, "r")
            .await
            .map_err(|error| error.message)
    };
    let made = call("add", json!({ "title": "Printer", "reporter": "users:rae", "due": "2026-01-01T00:00:00Z" })).await?;
    let id = made["data"]["id"].as_str().or_else(|| made["id"].as_str()).unwrap_or_default().to_string();
    world.settle().await?;
    for now in ["2026-06-01T00:00:00Z", "2026-06-01T00:20:00Z"] {
        world.tick(now).await?;
    }
    world.settle().await?;
    call("solve", json!({ "id": id })).await?;
    world.settle().await?;

    let mut response = world.db.query("SELECT VALUE [fld_e8403c9a17, fld_c07e5b3f98] FROM mdl_1f9c2b7a40;").await?.check()?;
    let tickets: Vec<Vec<String>> = response.take(0)?;
    assert_eq!(tickets, [["users:ann", "high"]], "{:?}", world.runs().await?);
    let mut notices = world.notices().await?;
    notices.sort();
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert!(notices[0].starts_with("Overdue: Printer|") && notices[1].starts_with("Solved: Printer|"), "{notices:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_model_not_kept_per_company_is_bound_to_nothing() -> TestResult {
    let Some(world) = World::new("unbound", STAMP).await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.lead").await?;
    let mut payload = saved("mine", json!({}), "x");
    payload["label"] = json!("Mine");
    world.command("users:ann", "automation::save", payload).await?;
    let mut response = world.db.query("SELECT VALUE scope.key ?? '-' FROM automation_definitions WHERE name = 'mine';").await?.check()?;
    let keys: Vec<String> = response.take(0)?;
    assert_eq!(keys, ["-"]);
    Ok(())
}

fn draft(name: &str) -> Value {
    json!({ "plugin": "notes", "name": name, "model": "note", "on": { "create": true },
        "do": [{ "set": { "stamp": "$record.title" } }] })
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_draft_is_simulated_and_nothing_is_written() -> TestResult {
    let Some(world) = World::new("draft", "").await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.writer").await?;
    let id = world.add("d").await?;
    let told = world.command("users:ann", "automation::simulate", json!({ "draft": draft("d"), "record": id })).await?;
    assert_eq!(told[0]["actions"][0]["would"], json!({ "stamp": "d" }), "{told}");
    assert_eq!(world.stamp(&id).await?, Value::Null);
    for table in ["automation_definitions", "automation_outbox", "automation_runs"] {
        assert_eq!(world.count(table).await?, 0, "{table}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_person_simulates_their_own_but_not_anothers() -> TestResult {
    let Some(world) = World::new("own", STAMP).await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.lead").await?;
    world.member("users:cat", "notes.writer").await?;
    world.command("users:ann", "automation::save", draft("mine")).await?;
    let id = world.add("one").await?;
    let which = json!({ "plugin": "notes", "name": "mine", "record": id });
    world.command("users:ann", "automation::simulate", which.clone()).await?;
    assert!(world.command("users:cat", "automation::simulate", which).await.is_err());
    let shipped = json!({ "plugin": "notes", "name": "stamp", "record": id });
    assert!(world.command("users:ann", "automation::simulate", shipped).await.is_err());
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_draft_shows_no_more_than_the_person_may_read() -> TestResult {
    let Some(world) = World::new("hidden", "").await? else {
        return Ok(());
    };
    world.member("users:cat", "notes.writer").await?;
    let secret = world.add("secret").await?;
    world.add("open").await?;
    let all = world.command("users:cat", "automation::simulate", json!({ "draft": draft("d") })).await?;
    assert_eq!(all.as_array().map(Vec::len), Some(1), "{all}");
    assert!(!all.to_string().contains("secret"), "{all}");
    let asked = json!({ "draft": draft("d"), "record": secret });
    assert!(world.command("users:cat", "automation::simulate", asked).await.is_err());
    Ok(())
}

/// The source for `plugin.model` in an `automation::sources` answer.
fn source<'a>(told: &'a Value, model: &str) -> Option<&'a Value> {
    told["sources"].as_array()?.iter().find(|s| format!("{}.{}", s["plugin"].as_str().unwrap_or(""), s["model"].as_str().unwrap_or("")) == model)
}

fn names<'a>(of: &'a Value) -> Vec<&'a str> {
    of.as_array().into_iter().flatten().filter_map(|row| row["name"].as_str()).collect()
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn sources_hold_only_what_the_person_may_read() -> TestResult {
    let Some(world) = World::new("sources", "").await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.writer").await?;
    world.member("users:cat", "notes.lead").await?;
    world.member("users:bob", "org_admin").await?;
    let ann = world.command("users:ann", "automation::sources", json!({ "model": "notes.note" })).await?;
    let note = source(&ann, "notes.note").ok_or_else(|| format!("no note in {ann}"))?;
    assert_eq!(names(&note["fields"]), ["title", "stamp"], "{ann}");
    assert_eq!(note["fields"][0], json!({ "name": "title", "label": "Title", "type": "string", "options": [], "settable": true }));
    assert_eq!(note["label"], "Note", "{ann}");
    assert_eq!(ann["admin"], false);
    let cat = world.command("users:cat", "automation::sources", json!({ "model": "notes.note" })).await?;
    assert_eq!(names(&source(&cat, "notes.note").ok_or("no note")?["fields"]), ["title", "stamp", "private"]);
    let bob = world.command("users:bob", "automation::sources", json!({})).await?;
    assert_eq!(bob["admin"], true);
    let one = world.command("users:bob", "automation::sources", json!({ "plugins": ["notes"] })).await?;
    assert!(source(&one, "notes.note").is_some() && source(&one, "tags.tag").is_none(), "{one}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn sources_name_roles_actions_and_what_can_be_changed() -> TestResult {
    let Some(world) = World::build("offers", "", true).await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.writer").await?;
    let told = world.command("users:ann", "automation::sources", json!({ "model": "notes.note" })).await?;
    let note = source(&told, "notes.note").ok_or_else(|| format!("no note in {told}"))?;
    assert_eq!(names(&note["roles"]), ["writer", "lead"], "{told}");
    assert_eq!(note["roles"][0]["label"], "Writer");
    assert_eq!(names(&note["actions"]), ["notes.mark", "notes.bill", "tags.tag"], "{told}");
    assert!(note["actions"][0]["input"]["properties"]["mark"].is_object(), "{told}");
    assert_eq!((&note["scoped"], &note["shared"], &note["can_change"]), (&json!(false), &json!(false), &json!(true)));
    let all = world.command("users:ann", "automation::sources", json!({})).await?;
    assert!(source(&all, "tags.tag").is_some(), "{all}");
    assert!(source(&all, "notes.note").is_some_and(|note| note.get("fields").is_none()), "the list is short: {all}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_template_without_its_keys_is_refused_at_load() -> TestResult {
    let step = |template: &str| {
        format!(r#"{{ "name": "tell", "act_as": "writer", "on": {{ "create": true }},
            "do": [{{ "notify": {{ "to": "role:lead", "template": "{template}" }} }}] }}"#)
    };
    let refused = match World::new("halftpl", &step("half")).await {
        Ok(None) => return Ok(()),
        Ok(Some(_)) => return Err("a template without its body was installed".into()),
        Err(error) => error.to_string(),
    };
    assert!(refused.contains("half.body"), "{refused}");
    assert!(World::new("wholetpl", &step("late")).await?.is_some());
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_saved_automation_with_an_unknown_template_is_refused() -> TestResult {
    let Some(world) = World::new("savetpl", STAMP).await? else {
        return Ok(());
    };
    world.member("users:ann", "notes.lead").await?;
    let payload = json!({ "plugin": "notes", "name": "mine", "model": "note", "on": { "create": true },
        "do": [{ "notify": { "to": "role:lead", "template": "nope" } }] });
    let refused = world.command("users:ann", "automation::save", payload).await.expect_err("an unknown template");
    assert!(refused.to_string().contains("nope.subject"), "{refused}");
    let payload = json!({ "plugin": "notes", "name": "mine", "model": "note", "on": { "create": true },
        "do": [{ "notify": { "to": "role:lead", "template": "late" } }] });
    world.command("users:ann", "automation::save", payload).await?;
    Ok(())
}

const MAILER: &str = ", \"communication::send\", \"email::send\"";

fn late(via: &str) -> String {
    format!(r#"{{ "name": "late", "act_as": "writer", "on": {{ "create": true }}, "do": [
        {{ "notify": {{ "to": "role:lead", "template": "late", "via": {via} }} }},
        {{ "set": {{ "stamp": "went on" }} }} ] }}"#)
}

impl World {
    /// Email is set up for the organization (a provider that is never reached: email jobs are not run here).
    async fn mail_set_up(&self) -> TestResult {
        self.db
            .query("CREATE settings_items SET label = 'p', s_key = 'communications.email.provider', s_value = 'resend', is_secret = false;\
                    CREATE settings_items SET label = 'k', s_key = 'bridge.resend.api_key', s_value = 'test-key', is_secret = false;")
            .await?
            .check()?;
        Ok(())
    }

    /// `user` holds `notes.lead` and, when given, has this email address on their account.
    async fn lead(&self, user: &str, email: Option<&str>) -> TestResult {
        self.member(user, "notes.lead").await?;
        let key = user.trim_start_matches("users:").to_string();
        self.state
            .core()
            .await?
            .query("UPSERT type::record('users', $key) SET username = $key, email = $email;")
            .bind(("key", key))
            .bind(("email", email.map(str::to_string)))
            .await?
            .check()?;
        Ok(())
    }

    /// `to|subject|text` of every queued email.
    async fn emails(&self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut response = self.db.query("SELECT payload FROM jobs WHERE queue = 'email' ORDER BY payload.to;").await?.check()?;
        let rows: Vec<Value> = response.take(0)?;
        Ok(rows
            .iter()
            .map(|row| {
                let payload = &row["payload"];
                format!("{}|{}|{}", payload["to"].as_str().unwrap_or(""), payload["subject"].as_str().unwrap_or(""), payload["text"].as_str().unwrap_or(""))
            })
            .collect())
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_template_is_sent_in_app_and_by_email_in_the_server_language() -> TestResult {
    let Some(world) = World::build_full("tplmail", &late(r#"["app", "email"]"#), false, "en", MAILER).await? else {
        return Ok(());
    };
    world.mail_set_up().await?;
    world.lead("users:ann", Some("ann@example.com")).await?;
    let id = world.add("one").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(outcomes(&runs), ["late:succeeded:"], "{runs:?}");
    assert_eq!(runs[0]["actions"][0]["outcome"], "succeeded", "{runs:?}");
    assert_eq!(world.notices().await?, [r#"Late: one|one is late|["users:ann"]"#]);
    assert_eq!(world.emails().await?, ["ann@example.com|Late: one|one is late"]);
    assert_eq!(world.stamp(&id).await?, "went on");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_template_falls_back_to_the_base_language() -> TestResult {
    let Some(world) = World::build_full("tplfr", &late(r#"["app"]"#), false, "fr", "").await? else {
        return Ok(());
    };
    world.lead("users:ann", None).await?;
    world.add("one").await?;
    world.settle().await?;
    // French has the subject only: the body comes from the plugin's base language.
    assert_eq!(world.notices().await?, [r#"En retard : one|one is late|["users:ann"]"#], "{:?}", world.runs().await?);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn recipients_without_an_address_get_no_email() -> TestResult {
    let Some(world) = World::build_full("tplnone", &late(r#"["app", "email"]"#), false, "en", MAILER).await? else {
        return Ok(());
    };
    world.mail_set_up().await?;
    world.lead("users:ann", Some("ann@example.com")).await?;
    world.lead("users:bob", None).await?;
    world.add("one").await?;
    world.settle().await?;
    assert_eq!(world.emails().await?, ["ann@example.com|Late: one|one is late"]);
    let runs = world.runs().await?;
    assert_eq!(runs[0]["actions"][0]["outcome"], "succeeded", "{runs:?}");

    let Some(world) = World::build_full("tplnobody", &late(r#"["app", "email"]"#), false, "en", MAILER).await? else {
        return Ok(());
    };
    world.mail_set_up().await?;
    world.lead("users:bob", None).await?;
    world.add("one").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(runs[0]["actions"][0]["outcome"], "refused", "{runs:?}");
    assert_eq!(runs[0]["actions"][0]["detail"], "no email", "{runs:?}");
    assert_eq!(world.notices().await?.len(), 1, "the in-app notice is still sent");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn email_without_the_capability_or_a_provider_is_refused_and_the_run_goes_on() -> TestResult {
    let Some(world) = World::build_full("tplcap", &late(r#"["app", "email"]"#), false, "en", "").await? else {
        return Ok(());
    };
    world.mail_set_up().await?;
    world.lead("users:ann", Some("ann@example.com")).await?;
    let id = world.add("one").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(outcomes(&runs), ["late:succeeded:"], "{runs:?}");
    assert_eq!(runs[0]["actions"][0]["outcome"], "refused", "{runs:?}");
    assert_eq!(runs[0]["actions"][0]["detail"], "capability", "{runs:?}");
    assert_eq!(world.notices().await?.len(), 1);
    assert!(world.emails().await?.is_empty());
    assert_eq!(world.stamp(&id).await?, "went on");

    let Some(world) = World::build_full("tplprov", &late(r#"["app", "email"]"#), false, "en", MAILER).await? else {
        return Ok(());
    };
    world.lead("users:ann", Some("ann@example.com")).await?;
    let id = world.add("one").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(outcomes(&runs), ["late:succeeded:"], "{runs:?}");
    assert_eq!(runs[0]["actions"][0]["outcome"], "refused", "{runs:?}");
    assert!(runs[0]["actions"][0]["detail"].as_str().unwrap_or("").contains("not set up"), "{runs:?}");
    assert_eq!(world.notices().await?.len(), 1);
    assert_eq!(world.stamp(&id).await?, "went on");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn each_channel_counts_against_the_message_cap() -> TestResult {
    let Some(world) = World::build_full("tplcapped", &late(r#"["app", "email"]"#), false, "en", MAILER).await? else {
        return Ok(());
    };
    world.mail_set_up().await?;
    world.db.query("CREATE settings_items SET label = 'cap', s_key = 'automation.max_messages_per_hour', s_value = 1, is_secret = false;").await?.check()?;
    world.lead("users:ann", Some("ann@example.com")).await?;
    world.add("one").await?;
    world.settle().await?;
    let runs = world.runs().await?;
    assert_eq!(runs[0]["actions"][0]["outcome"], "refused", "{runs:?}");
    assert_eq!(runs[0]["actions"][0]["detail"], "messages", "{runs:?}");
    assert!(world.notices().await?.is_empty() && world.emails().await?.is_empty());
    Ok(())
}

const BILL: &str = r#"{ "model_id": "mdl_e1b2c3d4e5", "name": "bill", "fields": [
    { "id": "fld_e1b2c3d4e5", "name": "number", "type": "string", "sequence": { "pattern": "B-{###}" } },
    { "id": "fld_f1b2c3d4e5", "name": "customer", "type": "string" },
    { "id": "fld_g1b2c3d4e5", "name": "day", "type": "date" },
    { "id": "fld_h1b2c3d4e5", "name": "note", "type": "string" },
    { "id": "fld_i1b2c3d4e5", "name": "monthly", "type": "bool" },
    { "id": "fld_j1b2c3d4e5", "name": "state", "type": "select", "default": "draft",
      "options": [{ "id": "opt_a1b2c3d4e5", "value": "draft" }, { "id": "opt_b1b2c3d4e5", "value": "sent" }] },
    { "id": "fld_k1b2c3d4e5", "name": "repeat_of", "type": "link", "target": "bill" },
    { "id": "fld_l1b2c3d4e5", "name": "lines", "type": "child", "target": "bill_line", "inverse": "bill", "order": "position" } ] }"#;

const BILL_LINE: &str = r#"{ "model_id": "mdl_f1b2c3d4e5", "name": "bill_line", "fields": [
    { "id": "fld_m1b2c3d4e5", "name": "bill", "type": "link", "target": "bill", "required": true },
    { "id": "fld_n1b2c3d4e5", "name": "position", "type": "int" },
    { "id": "fld_o1b2c3d4e5", "name": "item", "type": "string" },
    { "id": "fld_p1b2c3d4e5", "name": "qty", "type": "int" } ] }"#;

impl World {
    /// The `bills` plugin: a bill marked `monthly` repeats on the first, with `more` added to its `repeat`.
    async fn bills(&self, more: &str) -> TestResult {
        let dir = self.packages.join("bills");
        for folder in ["models", "automations"] {
            tokio::fs::create_dir_all(dir.join(folder)).await?;
        }
        tokio::fs::write(
            dir.join("plugin.toml"),
            "[plugin]\nname = \"bills\"\nlabel = \"Bills\"\nversion = \"0.1.0\"\nscript = \"main.rhai\"\n\
             capabilities = [\"db::query\", \"db::mutate\"]\naccess_models = [{ name = \"bill\", permissions = [\"read\", \"write\", \"delete\"] }, \
             { name = \"bill_line\", permissions = [\"read\", \"write\", \"delete\"] }]\n[[roles]]\nname = \"clerk\"\nlabel = \"Clerk\"\n",
        )
        .await?;
        tokio::fs::write(
            dir.join("main.rhai"),
            "fn add(input) { db::create(\"bill\", input) }\nfn change(input) { db::update(\"bill\", input.id, input.data) }\n\
             fn remove(input) { db::delete(\"bill\", input.id) }\n",
        )
        .await?;
        tokio::fs::write(dir.join("models/bill.json"), BILL).await?;
        tokio::fs::write(dir.join("models/bill_line.json"), BILL_LINE).await?;
        tokio::fs::write(
            dir.join("automations/bill.json"),
            format!(
                r#"{{ "model": "bill", "automations": [{{ "name": "monthly", "act_as": "clerk",
                    "on": {{ "create": true, "update": true }}, "when": {{ "monthly": true }},
                    "do": [{{ "repeat": {{ "every": "1 month", "on_day": 1, "copy": ["customer", "monthly", "lines"],
                        "reset": {{ "state": "draft", "day": "$today" }}{more} }} }}] }}] }}"#
            ),
        )
        .await?;
        load_plugin(&self.databases.platform().await?, &self.app_dir, &dir).await?;
        install_plugins(&self.databases, "acme", &["bills".parse::<PluginSpec>()?]).await?;
        Ok(())
    }

    async fn bill(&self, function: &str, payload: Value) -> Result<Value, Box<dyn std::error::Error>> {
        aether_core::plugin_manager::api::run_system_call(&self.state, "acme", "bills", function, payload, "r1")
            .await
            .map_err(|error| error.message.into())
    }

    async fn monthly(&self) -> Result<String, Box<dyn std::error::Error>> {
        let made = self
            .bill("add", json!({ "customer": "Ann", "note": "first only", "monthly": true, "state": "sent",
                "lines": [{ "item": "rent", "qty": 1 }, { "item": "water", "qty": 3 }] }))
            .await?;
        self.settle().await?;
        Ok(made["id"].as_str().ok_or("no id")?.to_string())
    }

    async fn series(&self) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
        let mut response = self
            .db
            .query("SELECT <string> record::id(id) AS id, source, last, next, active, made FROM repeat_series ORDER BY next;")
            .await?
            .check()?;
        Ok(response.take(0)?)
    }

    /// Every bill with its lines, as stored: number, customer, note, state, repeat_of, `position item qty`.
    async fn stored_bills(&self) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
        let mut response = self
            .db
            .query(
                "SELECT <string> id AS id, fld_e1b2c3d4e5 AS number, fld_f1b2c3d4e5 AS customer, fld_g1b2c3d4e5 AS day, \
                 fld_h1b2c3d4e5 AS note, fld_j1b2c3d4e5 AS state, <string> (fld_k1b2c3d4e5 ?? '') AS repeat_of, \
                 (SELECT VALUE string::concat(<string> fld_n1b2c3d4e5, ' ', fld_o1b2c3d4e5, ' ', <string> fld_p1b2c3d4e5) \
                  FROM mdl_f1b2c3d4e5 WHERE <string> fld_m1b2c3d4e5 = <string> $parent.id).sort() AS lines \
                 FROM mdl_e1b2c3d4e5 ORDER BY number;",
            )
            .await?
            .check()?;
        Ok(response.take(0)?)
    }

    /// The sweep at noon on `day`, and all it leads to.
    async fn noon(&self, day: &str) -> TestResult {
        self.tick(&format!("{day}T12:00:00Z")).await?;
        self.settle().await
    }
}

/// A copy writes a record with its lines from inside a run: deeper than a test thread's stack in a debug build.
fn deep<F: Future<Output = TestResult>>(test: impl FnOnce() -> F + Send + 'static) -> TestResult {
    let run = move || -> TestResult { tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(test()) };
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| run().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "the test panicked")??;
    Ok(())
}

fn day_after(day: &str, months: u32) -> String {
    let day: chrono::NaiveDate = day.parse().unwrap_or_default();
    (day + chrono::Months::new(months)).to_string()
}

#[test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
fn a_bill_repeats_with_its_lines_once_a_month_and_a_copy_starts_no_series() -> TestResult {
    deep(|| async {
    let Some(world) = World::new("repeat", STAMP).await? else {
        return Ok(());
    };
    world.bills("").await?;
    let first = world.monthly().await?;
    // Changing it again starts nothing more.
    world.bill("change", json!({ "id": first, "data": { "note": "still first only" } })).await?;
    world.settle().await?;
    let series = world.series().await?;
    assert_eq!(series.len(), 1, "{series:?} {:?}", world.runs().await?);
    let next = series[0]["next"].as_str().ok_or("no date")?.to_string();
    assert!(next.ends_with("-01"), "{next}");

    // The day before: nothing. On the day: one copy, however many sweeps there are.
    let before: chrono::NaiveDate = next.parse()?;
    world.noon(&(before - chrono::Days::new(1)).to_string()).await?;
    assert_eq!(world.stored_bills().await?.len(), 1);
    let noon = format!("{next}T12:00:00Z");
    let (one, two) = tokio::join!(world.tick(&noon), world.tick(&noon));
    one?;
    two?;
    world.settle().await?;
    world.noon(&next).await?;
    let bills = world.stored_bills().await?;
    assert_eq!(bills.len(), 2, "{bills:?} {:?}", world.runs().await?);
    let copy = &bills[1];
    assert_eq!(copy["number"], "B-002");
    assert_eq!(copy["customer"], "Ann");
    assert_eq!(copy["note"], Value::Null, "only what `copy` names");
    assert_eq!(copy["state"], "draft");
    assert_eq!(copy["day"], chrono::Utc::now().date_naive().to_string());
    assert_eq!(copy["repeat_of"], first.as_str());
    assert_eq!(copy["lines"], json!(["1 rent 1", "2 water 3"]));

    // The copy is monthly too, and changing it starts no second series.
    let made = copy["id"].as_str().ok_or("no id")?.to_string();
    world.bill("change", json!({ "id": made, "data": { "customer": "Bea" } })).await?;
    world.settle().await?;
    let series = world.series().await?;
    assert_eq!(series.len(), 1, "{series:?}");
    assert_eq!((&series[0]["last"], &series[0]["made"], &series[0]["next"]), (&json!(made), &json!(1), &json!(day_after(&next, 1))));

    // The next one is made from the newest; three missed months make one bill.
    world.noon(&day_after(&next, 4)).await?;
    let bills = world.stored_bills().await?;
    assert_eq!(bills.len(), 3, "{bills:?}");
    assert_eq!((&bills[2]["customer"], &bills[2]["repeat_of"]), (&json!("Bea"), &json!(made)));
    assert_eq!(world.series().await?[0]["next"], day_after(&next, 5));

    // With the newest deleted, the first record is what is left to copy.
    let newest = bills[2]["id"].clone();
    world.bill("remove", json!({ "id": newest })).await?;
    world.noon(&day_after(&next, 5)).await?;
    let bills = world.stored_bills().await?;
    assert_eq!(bills.last().ok_or("none")?["repeat_of"], first.as_str(), "{bills:?}");
    Ok(())
    })
}

#[test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
fn a_series_is_stopped_and_goes_on_and_skips_what_it_missed() -> TestResult {
    deep(|| async {
    let Some(world) = World::new("repeatstop", STAMP).await? else {
        return Ok(());
    };
    world.bills(r#", "catch_up": "skip""#).await?;
    world.member("users:bob", "org_admin").await?;
    world.member("users:eve", "notes.lead").await?;
    world.monthly().await?;
    let seen = world.command("users:bob", "automation::repeats", json!({})).await?;
    let id = seen[0]["id"].clone();
    let next = seen[0]["next"].as_str().ok_or_else(|| format!("no series in {seen}"))?.to_string();
    // Not hers: neither shown nor stopped.
    assert_eq!(world.command("users:eve", "automation::repeats", json!({})).await?, json!([]));
    assert!(world.command("users:eve", "automation::repeat", json!({ "id": id, "active": false })).await.is_err());

    world.command("users:bob", "automation::repeat", json!({ "id": id, "active": false })).await?;
    world.noon(&next).await?;
    assert_eq!(world.stored_bills().await?.len(), 1, "stopped");
    world.command("users:bob", "automation::repeat", json!({ "id": id, "active": true })).await?;
    world.noon(&day_after(&next, 1)).await?;
    assert_eq!(world.stored_bills().await?.len(), 1, "the missed one is skipped");
    world.noon(&day_after(&next, 2)).await?;
    assert_eq!(world.stored_bills().await?.len(), 2);

    // Switched off, the automation makes nothing.
    world.command("users:bob", "automation::disable", json!({ "plugin": "bills", "name": "monthly" })).await?;
    world.noon(&day_after(&next, 3)).await?;
    assert_eq!(world.stored_bills().await?.len(), 2);
    Ok(())
    })
}

#[test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
fn a_series_ends_on_its_last_day() -> TestResult {
    deep(|| async {
    let Some(world) = World::new("repeatend", STAMP).await? else {
        return Ok(());
    };
    let first = day_after(&chrono::Utc::now().date_naive().format("%Y-%m-01").to_string(), 1);
    world.bills(&format!(r#", "until": "{first}""#)).await?;
    world.monthly().await?;
    world.noon(&first).await?;
    world.noon(&day_after(&first, 1)).await?;
    assert_eq!(world.stored_bills().await?.len(), 2);
    assert_eq!(world.series().await?[0]["active"], false);
    Ok(())
    })
}
