//! A plugin that keeps its data in a scope another plugin provides is refused where that scope leaves it out (see
//! `host_db_audit.rs` for how to run).

use aether_core::config_manager::models::AetherConfig;
use aether_core::plugin_manager::api::host_for_user;
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, load_plugin};
use aether_core::state::AppState;
use surrealdb::{
    Surreal,
    engine::remote::ws::{Client, Ws},
    opt::auth::Root,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

async fn write_plugin(root: &std::path::Path, name: &str, extra: &str, script: &str) -> std::io::Result<std::path::PathBuf> {
    let dir = root.join(name);
    tokio::fs::create_dir_all(&dir).await?;
    let manifest = format!(
        "[plugin]\nname = \"{name}\"\nlabel = \"{name}\"\nversion = \"0.1.0\"\nscript = \"main.rhai\"\ncapabilities = []\n{extra}\n"
    );
    tokio::fs::write(dir.join("plugin.toml"), manifest).await?;
    tokio::fs::write(dir.join("main.rhai"), script).await?;
    Ok(dir)
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_scope_can_leave_a_plugin_out() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect::<Ws>(address).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_scope_plugins_{suffix}");
    aether_orm::migrate_core(&db, &namespace, "core").await?;
    aether_orm::migrate_org(&db, &namespace, "acme").await?;
    db.use_ns(&namespace).use_db("core").await?;
    db.query("CREATE org_databases SET db_name = 'acme';").await?.check()?;

    let dir = tempfile::tempdir()?;
    let app_dir = dir.path().join("app");
    let packages = dir.path().join("packages");
    let mut config = AetherConfig::default();
    config.app_dir = app_dir.clone();
    config.media = aether_core::config_manager::models::MediaConfig::default_for(&app_dir);
    config.security.secret_key = Some("a long test secret key for scope plugins 123456".into());

    // `boss` provides the scope `grp` and says this scope has `other` and nothing else.
    let boss = write_plugin(&packages, "boss", "", "fn rule_scope_grp_plugins(input) { [\"other\", \"child\"] }\n").await?;
    let data = "dependencies = [\"boss\"]\n";
    let stuff = write_plugin(&packages, "stuff", &format!("{data}\n[data]\nisolation = \"boss.grp\"\napplies_to_models = \"all\""), "fn hello(input) { 1 }\n").await?;
    let other = write_plugin(&packages, "other", &format!("{data}\n[data]\nisolation = \"boss.grp\"\napplies_to_models = \"all\""), "fn hello(input) { 1 }\n").await?;
    // `stuff` keeps a `note` model per scope; a plugin that keeps no data per scope cannot link it.
    tokio::fs::create_dir_all(stuff.join("models")).await?;
    tokio::fs::write(
        stuff.join("models/note.json"),
        r#"{ "model_id": "mdl_a1b2c3d4e5", "name": "note", "fields": [{ "id": "fld_a1b2c3d4e5", "name": "title", "type": "string" }] }"#,
    )
    .await?;
    let linker = write_plugin(&packages, "linker", "dependencies = [\"stuff\"]\n", "fn hello(input) { 1 }\n").await?;
    tokio::fs::create_dir_all(linker.join("models")).await?;
    tokio::fs::write(
        linker.join("models/memo.json"),
        r#"{ "model_id": "mdl_f6g7h8i9j0", "name": "memo", "fields": [{ "id": "fld_f6g7h8i9j0", "name": "about", "type": "link", "target": "stuff.note", "target_id": "mdl_a1b2c3d4e5" }] }"#,
    )
    .await?;
    // `child` is listed, but builds on `stuff`, which this scope leaves out.
    let child = write_plugin(&packages, "child", &format!("dependencies = [\"boss\", \"stuff\"]\n\n[data]\nisolation = \"boss.grp\"\napplies_to_models = \"all\""), "fn hello(input) { 1 }\n").await?;
    for path in [&boss, &stuff, &other, &child] {
        load_plugin(&db, &namespace, "core", &app_dir, path).await?;
    }
    let refused = load_plugin(&db, &namespace, "core", &app_dir, &linker).await;
    let message = refused.err().map(|error| error.to_string()).unwrap_or_default();
    assert!(message.contains("memo.about") && message.contains("per `boss.grp`"), "the link is refused: {message}");
    for name in ["boss", "stuff", "other", "child"] {
        install_plugins(&db, &namespace, "core", "acme", &[name.parse::<PluginSpec>()?]).await?;
    }

    let state = AppState::new(db.clone(), config, &namespace, "core", None).await?;
    let refused = host_for_user(&state, "acme", "users:ann", "stuff", "hello", "r1").await;
    let Err(refused) = refused else { panic!("`stuff` should be left out of this scope") };
    assert_eq!(refused.status, 403, "{}", refused.message);
    assert!(host_for_user(&state, "acme", "users:ann", "other", "hello", "r2").await.is_ok());
    let Err(refused) = host_for_user(&state, "acme", "users:ann", "child", "hello", "r3").await else {
        panic!("`child` needs `stuff`, which this scope leaves out")
    };
    assert_eq!(refused.status, 403, "{}", refused.message);
    Ok(())
}
