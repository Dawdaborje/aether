//! The helpdesk keeps its data per company: the real helpdesk plugins load with the `company` scope, and a caller that is
//! in no company (a visitor, a background job) is served by the default one (see `host_db_audit.rs` for how to run).

use aether_core::app_dir::AppDir;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::media::build_media_backend;
use aether_core::org_admin::{FirstMember, OrganizationRequest, StorageTarget, create_organization};
use aether_core::plugin_manager::api::run_system_call;
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, load_plugin};
use aether_core::state::AppState;
use serde_json::{Value, json};
use surrealdb::{
    Surreal,
    engine::any::Any as Client,
    opt::auth::Root,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_helpdesk_keeps_its_data_per_company_and_visitors_get_the_default_one() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_helpdesk_{suffix}");
    aether_orm::migrate_core(&db, &format!("{namespace}core"), "main").await?;
    let databases = aether_core::databases::Databases::new(db.clone(), &namespace);
    let dir = tempfile::tempdir()?;
    let app_dir = dir.path().join("app");
    let media = build_media_backend(&MediaConfig::default_for(&app_dir)).await?;
    let storage = StorageTarget { app_dir: AppDir::new(&app_dir), media };
    let request = OrganizationRequest {
        name: "Acme",
        email: "hello@acme.io",
        db_name: None,
        member: FirstMember::User { username: "ada", email: "ada@acme.io", password: "correct horse" },
        description: None,
    };
    let (org_name, _) = create_organization(&databases, &request, &storage).await?;
    db.use_ns(format!("{}core", namespace)).use_db("main").await?;

    let plugins = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/borjestech");
    let order = [
        "base/base_ui", "base/currency", "base/country", "base/party", "base/number_sequence", "base/company",
        "helpdesk/helpdesk", "helpdesk/helpdesk_ticket", "helpdesk/helpdesk_sla", "helpdesk/helpdesk_canned",
        "helpdesk/helpdesk_kb", "helpdesk/helpdesk_email", "helpdesk/helpdesk_csat", "helpdesk/helpdesk_automation",
    ];
    for path in order {
        load_plugin(&aether_core::databases::Databases::new(db.clone(), &namespace).platform().await?, &app_dir, &plugins.join(path)).await.map_err(|e| format!("{path}: {e}"))?;
    }
    for path in order {
        let name = path.rsplit('/').next().unwrap_or(path);
        install_plugins(&aether_core::databases::Databases::new(db.clone(), &namespace), &org_name, &[name.parse::<PluginSpec>()?]).await?;
    }

    let mut config = AetherConfig::default();
    config.app_dir = app_dir.clone();
    config.media = MediaConfig::default_for(&app_dir);
    config.security.secret_key = Some("a long test secret key for the portal 123456".into());
    let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;
    let call = |plugin: &'static str, function: &'static str, payload: Value| {
        let (state, org) = (state.clone(), org_name.clone());
        async move {
            run_system_call(&state, &org, plugin, function, payload, "helpdesk-test")
                .await
                .map_err(|error| format!("{plugin}.{function}: {}", error.message))
        }
    };
    call("currency", "seed_currencies", json!({})).await?;
    call("company", "seed_default_company", json!({})).await?;
    let default = call("company", "get_default_company", json!({})).await?["id"].as_str().ok_or("no default company")?.to_string();
    let key = default.split_once(':').map_or(default.clone(), |(_, rest)| rest.to_string());

    // A background job is in no company: it is served by the default one, for what it may see and where it writes.
    assert_eq!(call("company", "rule_scope_company_allowed", json!({})).await?, json!([key]));
    assert_eq!(call("company", "rule_scope_company_current", json!({})).await?, json!(key));

    // A record made by that job lives in the default company's own database, not in the organization's.
    let made = call("helpdesk", "create_tag", json!({ "code": "bug", "name": "Bug" })).await?;
    let id = made["id"].as_str().ok_or("no tag id")?.to_string();
    let company = databases.company(&org_name, &key).await?;
    let mut response = company.query("SELECT VALUE id FROM type::record($id);").bind(("id", id.clone())).await?.check()?;
    let found: Vec<surrealdb::types::RecordId> = response.take(0)?;
    assert_eq!(found.len(), 1, "the tag is in the default company's database");
    let org = state.org(&org_name).await?;
    let in_org = org.query("SELECT VALUE id FROM type::record($id);").bind(("id", id)).await.and_then(|r| r.check());
    assert!(
        in_org.is_err() || in_org?.take::<Vec<surrealdb::types::RecordId>>(0)?.is_empty(),
        "and not in the organization's"
    );
    Ok(())
}
