//! Records made before models were kept in company databases (marked by a hidden `_scope` column in the organization's
//! database) move into the company databases (see `host_db_audit.rs` for how to run).

use aether_core::app_dir::AppDir;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::media::build_media_backend;
use aether_core::org_admin::{FirstMember, OrganizationRequest, StorageTarget, create_organization};
use aether_core::company_db;
use aether_core::plugin_manager::company_models::{finish_scopes, migrate_scopes as move_scopes};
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
async fn legacy_records_move_into_their_companys_database_and_the_old_ones_go_on_finish() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_move_{suffix}");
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
    let plugins = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/borjestech");
    let order = ["base/base_ui", "base/currency", "base/country", "base/party", "base/number_sequence", "base/company", "helpdesk/helpdesk"];
    let platform = databases.platform().await?;
    for path in order {
        load_plugin(&platform, &app_dir, &plugins.join(path)).await.map_err(|e| format!("{path}: {e}"))?;
    }
    for path in order {
        let name = path.rsplit('/').next().unwrap_or(path);
        install_plugins(&databases, &org_name, &[name.parse::<PluginSpec>()?]).await?;
    }

    // What the organization looked like before: the tag table in its own database, each row marked with its company.
    let organization = databases.org(&org_name).await?;
    let mut response = organization.query("SELECT VALUE version FROM installed_plugins WHERE plugin_name = 'helpdesk';").await?.check()?;
    let version: Vec<String> = response.take(0)?;
    let version = version.into_iter().next().ok_or("helpdesk not installed")?;
    let defs = aether_core::plugin_manager::model_edit::models_of_version(&platform, "helpdesk", &version).await?;
    let tag = defs.into_iter().find(|def| def.name == "hd_tag").ok_or("no tag model")?;
    let table = tag.model_id.clone().ok_or("no model id")?;
    let plans = aether_core::data_model::apply::plan_models(&organization, "helpdesk", std::slice::from_ref(&tag)).await?;
    aether_core::data_model::apply::apply_plans(&organization, &plans).await?;
    organization.query(format!("DEFINE FIELD IF NOT EXISTS _scope ON TABLE {table} TYPE option<string>;")).await?.check()?;
    let schema = aether_core::data_model::schemas_of(std::slice::from_ref(&tag)).remove("hd_tag").ok_or("no schema")?;
    for (code, company) in [("a1", Some("alpha")), ("a2", Some("alpha")), ("b1", Some("beta")), ("old", None)] {
        let given = json!({ "code": code, "name": code }).as_object().cloned().ok_or("object")?;
        let mut row = schema.encode_create(&given)?;
        if let Some(company) = company {
            row.insert("_scope".into(), json!(company));
        }
        organization.query(format!("CREATE {table} CONTENT $row;")).bind(("row", Value::Object(row))).await?.check()?;
    }

    // Without a company for the unmarked one, nothing is touched.
    let refused = move_scopes(&databases, &org_name, None).await.err().map(|e| e.to_string());
    assert!(refused.is_some_and(|m| m.contains("--default-company")), "refused without a default company");
    assert!(company_db::list(&databases, &org_name).await?.is_empty(), "and no company database was made");

    let moved = move_scopes(&databases, &org_name, Some("alpha")).await?;
    let count = |company: String| {
        let (databases, org, table) = (databases.clone(), org_name.clone(), table.clone());
        async move {
            let company = databases.company(&org, &company).await?;
            let mut response = company.query(format!("SELECT VALUE <string> id FROM {table};")).await?.check()?;
            Ok::<usize, surrealdb::Error>(response.take::<Vec<String>>(0)?.len())
        }
    };
    assert_eq!(count("alpha".into()).await?, 3, "alpha's two and the unmarked one");
    assert_eq!(count("beta".into()).await?, 1);
    assert_eq!(moved.iter().map(|m| m.rows).sum::<u64>(), 4);
    // The old rows are still there, and the move says it is done.
    let mut response = organization.query(format!("SELECT count() AS n FROM {table} GROUP ALL;")).await?.check()?;
    let left: Vec<Value> = response.take(0)?;
    assert_eq!(left[0]["n"], json!(4));
    let again = move_scopes(&databases, &org_name, Some("alpha")).await.err().map(|e| e.to_string());
    assert!(again.is_some_and(|m| m.contains("already")), "a second run is refused");

    finish_scopes(&databases, &org_name).await?;
    let gone = organization.query(format!("SELECT count() AS n FROM {table} GROUP ALL;")).await.and_then(|r| r.check());
    assert!(gone.is_err(), "the table is gone from the organization's database");
    assert_eq!(count("alpha".into()).await?, 3, "and the company's records stay");
    Ok(())
}
