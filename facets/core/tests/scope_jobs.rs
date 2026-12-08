//! Background jobs of a plugin that keeps its data in a scope another plugin provides: a job queued in one key runs in it,
//! a recurring task runs once for every key the provider lists, and a setup command runs once in every key on install
//! (see `host_db_audit.rs` for how to run).

use aether_core::config_manager::models::AetherConfig;
use aether_core::scheduler::worker::run_plugin_job;
use aether_core_base::scheduler::queue::Job;
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, load_plugin};
use aether_core::state::AppState;
use surrealdb::{
    Surreal,
    engine::any::Any as Client,
    opt::auth::Root,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

async fn write_plugin(root: &std::path::Path, name: &str, extra: &str, script: &str) -> std::io::Result<std::path::PathBuf> {
    let dir = root.join(name);
    tokio::fs::create_dir_all(&dir).await?;
    let manifest = format!(
        "[plugin]\nname = \"{name}\"\nlabel = \"{name}\"\nversion = \"0.1.0\"\nscript = \"main.rhai\"\n{extra}\n"
    );
    tokio::fs::write(dir.join("plugin.toml"), manifest).await?;
    tokio::fs::write(dir.join("main.rhai"), script).await?;
    Ok(dir)
}

fn job(function: &str, scope: Option<&str>, task: Option<&str>) -> Job {
    Job {
        key: "j1".into(),
        kind: "plugin".into(),
        plugin: Some("stuff".into()),
        function: Some(function.into()),
        payload: None,
        queue: "default".into(),
        attempts: 1,
        max_attempts: 3,
        backoff_secs: 30,
        enqueued_by: None,
        run_as: None,
        scope: scope.map(str::to_string),
        task: task.map(str::to_string),
        request_id: None,
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_recurring_task_runs_once_for_every_key_and_a_queued_job_in_its_own() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_scope_jobs_{suffix}");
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
    config.security.secret_key = Some("a long test secret key for scope jobs 123456789".into());

    // `boss` provides the scope `grp` with two keys; `stuff` keeps `note` records per key and writes one when it runs.
    let boss = write_plugin(&packages, "boss", "capabilities = []", "fn rule_scope_grp_keys(input) { [#{ key: \"a\", name: \"A\" }, #{ key: \"b\", name: \"B\" }] }\n").await?;
    let stuff = write_plugin(
        &packages,
        "stuff",
        "dependencies = [\"boss\"]\ncapabilities = [\"db::query\", \"db::mutate\"]\naccess_models = [{ name = \"note\", permissions = [\"read\", \"write\"] }]\n\n[data]\nisolation = \"boss.grp\"\napplies_to_models = \"all\"\n\n[[command]]\nname = \"seed\"\nfunction = \"record\"\non_install = true",
        "fn record(input) { db::create(\"note\", #{ title: context::get().company.name }); }\n",
    )
    .await?;
    tokio::fs::create_dir_all(stuff.join("models")).await?;
    tokio::fs::write(
        stuff.join("models/note.json"),
        r#"{ "model_id": "mdl_a1b2c3d4e5", "name": "note", "fields": [{ "id": "fld_a1b2c3d4e5", "name": "title", "type": "string" }] }"#,
    )
    .await?;
    for path in [&boss, &stuff] {
        load_plugin(&databases.platform().await?, &app_dir, path).await?;
    }
    for name in ["boss", "stuff"] {
        install_plugins(&databases, "acme", &[name.parse::<PluginSpec>()?]).await?;
    }
    let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;
    let titles = |key: &'static str| {
        let databases = databases.clone();
        async move {
            let company = databases.company("acme", key).await?;
            let mut response = company.query("SELECT VALUE fld_a1b2c3d4e5 FROM mdl_a1b2c3d4e5 ORDER BY fld_a1b2c3d4e5;").await?.check()?;
            Ok::<Vec<String>, Box<dyn std::error::Error>>(response.take(0)?)
        }
    };

    // A recurring task (queued in no key) runs once for each key the provider lists, each in its own database.
    run_plugin_job(&state, "acme", &job("record", None, Some("nightly")), "stuff", "record", serde_json::json!({}), "r1").await.map_err(|e| e.message)?;
    assert_eq!(titles("a").await?, ["A"]);
    assert_eq!(titles("b").await?, ["B"]);

    // A job queued while a request was in key `b` runs in `b` and nowhere else.
    run_plugin_job(&state, "acme", &job("record", Some("boss.grp:b"), None), "stuff", "record", serde_json::json!({}), "r2").await.map_err(|e| e.message)?;
    assert_eq!(titles("a").await?, ["A"]);
    assert_eq!(titles("b").await?, ["B", "B"]);

    // Its setup command, run on install, runs once in each key: every company is set up, not one of them.
    let reports = aether_core_api::plugin_commands::run_lifecycle(
        &state,
        "acme",
        &["stuff".to_string()],
        aether_core_api::plugin_commands::LifecyclePhase::Install,
        "system:test",
    )
    .await?;
    assert!(reports.iter().all(|report| report.ok), "{reports:?}");
    assert_eq!(titles("a").await?, ["A", "A"]);
    assert_eq!(titles("b").await?, ["B", "B", "B"]);
    Ok(())
}
