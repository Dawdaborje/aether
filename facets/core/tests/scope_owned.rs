//! A plugin that keeps its data per person (`[data] isolation = "user"`): each person sees and changes only their own
//! records, a `see_all_roles` holder reads everyone's, and the kernel's jobs see all (see `host_db_audit.rs` for how to run).

use aether_core::config_manager::models::AetherConfig;
use aether_core::plugin_manager::api::{run_system_call, run_user_call};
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

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn each_person_sees_only_their_own_records() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_owned_{suffix}");
    aether_orm::migrate_core(&db, &format!("{namespace}core"), "main").await?;
    let databases = aether_core::databases::Databases::new(db.clone(), &namespace);
    aether_orm::migrate_org(&db, &format!("{namespace}acme"), "core").await?;
    db.use_ns(format!("{namespace}core")).use_db("main").await?;
    db.query("CREATE org_databases SET db_name = 'acme';").await?.check()?;

    let dir = tempfile::tempdir()?;
    let app_dir = dir.path().join("app");
    let packages = dir.path().join("packages");
    let mut config = AetherConfig::default();
    config.app_dir = app_dir.clone();
    config.media = aether_core::config_manager::models::MediaConfig::default_for(&app_dir);
    config.security.secret_key = Some("a long test secret key for owned records 12345".into());

    // `diary` keeps `entry` records per person; its `reviewer` role reads everyone's.
    let diary = write_plugin(
        &packages,
        "diary",
        "capabilities = [\"db::query\", \"db::mutate\"]\naccess_models = [{ name = \"entry\", permissions = [\"read\", \"write\"] }]\n\n[[roles]]\nname = \"reviewer\"\nlabel = \"Reviewer\"\n\n[data]\nisolation = \"user\"\napplies_to_models = \"all\"\nsee_all_roles = [\"reviewer\"]",
        "fn add(input) { db::create(\"entry\", #{ title: input.title }) }\n\
         fn mine(input) { let out = []; for e in db::find(\"entry\", #{ limit: 100 }) { out.push(e.title); } out.sort(); out }\n\
         fn rename(input) { db::update(\"entry\", input.id, #{ title: input.title }) }\n",
    )
    .await?;
    tokio::fs::create_dir_all(diary.join("models")).await?;
    tokio::fs::write(
        diary.join("models/entry.json"),
        r#"{ "model_id": "mdl_k1l2m3n4o5", "name": "entry", "fields": [{ "id": "fld_k1l2m3n4o5", "name": "title", "type": "string" }] }"#,
    )
    .await?;
    load_plugin(&databases.platform().await?, &app_dir, &diary).await?;
    install_plugins(&databases, "acme", &["diary".parse::<PluginSpec>()?]).await?;
    let org = databases.org("acme").await?;
    let mut people = String::new();
    for user in ["users:ann", "users:bob", "users:rev"] {
        people.push_str(&format!("UPSERT org_users SET core_user_id = '{user}', display_name = '{user}', is_active = true WHERE core_user_id = '{user}';"));
    }
    people.push_str(
        "UPSERT roles SET name = 'diary.reviewer', label = 'Reviewer' WHERE name = 'diary.reviewer'; \
         LET $u = (SELECT VALUE id FROM org_users WHERE core_user_id = 'users:rev' LIMIT 1)[0]; \
         LET $r = (SELECT VALUE id FROM roles WHERE name = 'diary.reviewer' LIMIT 1)[0]; \
         UPSERT org_user_roles SET org_user = $u, role = $r WHERE org_user = $u AND role = $r;",
    );
    org.query(people).await?.check()?;
    let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;
    let call = |user: &'static str, function: &'static str, payload: serde_json::Value| {
        let state = state.clone();
        async move { run_user_call(&state, "acme", user, "diary", function, payload, "t").await.map_err(|e| e.message) }
    };

    let ann_entry = call("users:ann", "add", serde_json::json!({ "title": "ann's" })).await?;
    call("users:bob", "add", serde_json::json!({ "title": "bob's" })).await?;
    assert_eq!(call("users:ann", "mine", serde_json::json!({})).await?, serde_json::json!(["ann's"]));
    assert_eq!(call("users:bob", "mine", serde_json::json!({})).await?, serde_json::json!(["bob's"]));
    // Bob cannot change Ann's record.
    let id = ann_entry["id"].as_str().ok_or("no id")?.to_string();
    let changed = call("users:bob", "rename", serde_json::json!({ "id": id, "title": "taken" })).await;
    assert!(changed.is_err(), "{changed:?}");
    call("users:ann", "rename", serde_json::json!({ "id": id, "title": "ann's too" })).await?;
    // The reviewer reads everyone's, and still owns only what they write.
    assert_eq!(call("users:rev", "mine", serde_json::json!({})).await?, serde_json::json!(["ann's too", "bob's"]));
    let rev_entry = call("users:rev", "add", serde_json::json!({ "title": "rev's" })).await?;
    let rename_other = call("users:rev", "rename", serde_json::json!({ "id": id, "title": "x" })).await;
    assert!(rename_other.is_err(), "a reviewer only reads others' records: {rename_other:?}");
    assert!(rev_entry.get("_owner").is_none(), "the owner column is not shown: {rev_entry}");
    // The kernel's own jobs see every record.
    let all = run_system_call(&state, "acme", "diary", "mine", serde_json::json!({}), "job").await.map_err(|e| e.message)?;
    assert_eq!(all, serde_json::json!(["ann's too", "bob's", "rev's"]));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn every_organization_reads_shared_records_and_only_the_kernel_writes_them() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_shared_{suffix}");
    aether_orm::migrate_core(&db, &format!("{namespace}core"), "main").await?;
    let databases = aether_core::databases::Databases::new(db.clone(), &namespace);
    for org in ["acme", "beta"] {
        aether_orm::migrate_org(&db, &format!("{namespace}{org}"), "core").await?;
    }
    db.use_ns(format!("{namespace}core")).use_db("main").await?;
    db.query("CREATE org_databases SET db_name = 'acme'; CREATE org_databases SET db_name = 'beta';").await?.check()?;

    let dir = tempfile::tempdir()?;
    let app_dir = dir.path().join("app");
    let packages = dir.path().join("packages");
    let mut config = AetherConfig::default();
    config.app_dir = app_dir.clone();
    config.media = aether_core::config_manager::models::MediaConfig::default_for(&app_dir);
    config.security.secret_key = Some("a long test secret key for shared records 12345".into());

    // `codes` keeps one list of country codes for every organization.
    let codes = write_plugin(
        &packages,
        "codes",
        "capabilities = [\"db::query\", \"db::mutate\"]\naccess_models = [{ name = \"code\", permissions = [\"read\", \"write\"] }]\n\n[data]\nisolation = \"platform\"\napplies_to_models = \"all\"",
        "fn add(input) { db::create(\"code\", #{ title: input.title }) }\n\
         fn all(input) { let out = []; for c in db::find(\"code\", #{ limit: 100 }) { out.push(c.title); } out.sort(); out }\n",
    )
    .await?;
    tokio::fs::create_dir_all(codes.join("models")).await?;
    tokio::fs::write(
        codes.join("models/code.json"),
        r#"{ "model_id": "mdl_p1q2r3s4t5", "name": "code", "fields": [{ "id": "fld_p1q2r3s4t5", "name": "title", "type": "string" }] }"#,
    )
    .await?;
    load_plugin(&databases.platform().await?, &app_dir, &codes).await?;
    for org in ["acme", "beta"] {
        install_plugins(&databases, org, &["codes".parse::<PluginSpec>()?]).await?;
        databases
            .org(org)
            .await?
            .query("UPSERT org_users SET core_user_id = 'users:ann', display_name = 'ann', is_active = true WHERE core_user_id = 'users:ann';")
            .await?
            .check()?;
    }
    let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;

    // The kernel writes from one organization; both read it.
    run_system_call(&state, "acme", "codes", "add", serde_json::json!({ "title": "NG" }), "seed").await.map_err(|e| e.message)?;
    for org in ["acme", "beta"] {
        let seen = run_user_call(&state, org, "users:ann", "codes", "all", serde_json::json!({}), "t").await.map_err(|e| e.message)?;
        assert_eq!(seen, serde_json::json!(["NG"]), "{org}");
    }
    // A person cannot write them, from any organization.
    let refused = run_user_call(&state, "beta", "users:ann", "codes", "add", serde_json::json!({ "title": "XX" }), "t").await;
    assert!(refused.is_err(), "{refused:?}");
    // They are in the shared database, not an organization's.
    let mut response = databases.shared().await?.query("SELECT VALUE fld_p1q2r3s4t5 FROM mdl_p1q2r3s4t5;").await?.check()?;
    let stored: Vec<String> = response.take(0)?;
    assert_eq!(stored, ["NG"]);
    let mut response = databases.org("acme").await?.query("SELECT VALUE fld_p1q2r3s4t5 FROM mdl_p1q2r3s4t5;").await?;
    let in_org: Vec<String> = response.take(0).unwrap_or_default();
    assert!(in_org.is_empty(), "{in_org:?}");
    Ok(())
}
