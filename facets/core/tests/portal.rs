//! A customer invited to one company's portal: the real `company` plugin (and the plugins it builds on) runs the kernel's
//! `aether.member_added` listener against a real SurrealDB (see `host_db_audit.rs` for how to run).

use aether_core::app_dir::AppDir;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::media::build_media_backend;
use aether_core::org_admin::{FirstMember, OrganizationRequest, StorageTarget, assign_user, create_organization, create_user};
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

async fn id_of(db: &Surreal<Client>, username: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut response = db
        .query("SELECT VALUE <string> id FROM users WHERE username = $name LIMIT 1;")
        .bind(("name", username.to_string()))
        .await?
        .check()?;
    let ids: Vec<String> = response.take(0)?;
    ids.into_iter().next().ok_or_else(|| format!("{username} is missing").into())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_customer_gets_the_portal_of_one_company_and_nothing_else() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_portal_{suffix}");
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
    create_user(&databases, "cust", "cust@shop.io", "correct horse").await?;
    assign_user(&databases, "cust", &org_name).await?;
    db.use_ns(format!("{}core", namespace)).use_db("main").await?;
    let customer = id_of(&db, "cust").await?;
    let admin = id_of(&db, "ada").await?;

    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/borjestech/base");
    let names = ["base_ui", "currency", "country", "party", "company"];
    for name in names {
        load_plugin(&aether_core::databases::Databases::new(db.clone(), &namespace).platform().await?, &app_dir, &base.join(name)).await?;
    }
    for name in names {
        install_plugins(&aether_core::databases::Databases::new(db.clone(), &namespace), &org_name, &[name.parse::<PluginSpec>()?]).await?;
    }

    let mut config = AetherConfig::default();
    config.app_dir = app_dir.clone();
    config.media = MediaConfig::default_for(&app_dir);
    config.security.secret_key = Some("a long test secret key for the portal 123456".into());
    let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;
    let call = |function: &'static str, payload: Value| {
        let (state, org) = (state.clone(), org_name.clone());
        async move {
            run_system_call(&state, &org, "company", function, payload, "portal-test")
                .await
                .map_err(|error| format!("{function}: {}", error.message))
        }
    };

    // The seeds the CLI runs on install.
    run_system_call(&state, &org_name, "currency", "seed_currencies", json!({}), "portal-test").await.map_err(|e| e.message)?;
    call("seed_default_company", json!({})).await?;
    let made = call("create_company", json!({ "name": "Shop Two", "currency_code": "USD" })).await?;
    let second = made["id"].as_str().ok_or("no id for the second company")?.to_string();
    let first = call("get_default_company", json!({})).await?["id"].as_str().ok_or("no default company")?.to_string();
    let key = |id: &str| id.split_once(':').map_or(id.to_string(), |(_, rest)| rest.to_string());

    let party = run_system_call(&state, &org_name, "party", "create_person", json!({ "name": "Cu Stomer" }), "portal-test")
        .await
        .map_err(|e| e.message)?;
    let party = party["id"].as_str().ok_or("no party id")?.to_string();
    // A customer is invited to the second company only.
    let joined = |by: Option<&str>, roles: &[&str], companies: &[&str]| {
        json!({ "payload": {
            "user_id": customer, "email": "cust@shop.io", "org": org_name,
            "extra": { "companies": companies, "portal": true, "party": party },
            "invited_by": by, "invited_by_roles": roles,
        } })
    };
    // An administrator may name any company.
    let done = call("on_member_added", joined(Some(&admin), &["org_admin"], &[&second])).await?;
    assert_eq!(done["added"], 1, "{done}");

    let org = state.org(&org_name).await?;
    let rows: Vec<Value> = call("list_company_users", json!({ "user": customer })).await?.as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 1, "one company, no default-company fallback: {rows:?}");
    assert_eq!(rows[0]["portal"], true);
    assert!(rows[0]["company"].as_str().is_some_and(|company| key(company) == key(&second)));
    let grants = aether_core::roles::scoped_grants(&org, &customer).await?;
    assert_eq!(grants, [("company.portal".to_string(), format!("company.company:{}", key(&second)))]);
    assert!(!aether_core::roles::roles_of(&org, &customer).await?.iter().any(|role| role == "company.portal"), "never an organization-wide right");

    let linked = run_system_call(&state, &org_name, "party", "get_party", json!({ "id": party }), "portal-test")
        .await
        .map_err(|e| e.message)?;
    assert_eq!(linked["user"], customer.as_str(), "the party record points at the login: {linked}");

    // The shell offers the customer their one company and the administrator both: the plugin answers, not the kernel.
    use aether_core::plugin_manager::api::working_choices;
    let theirs = working_choices(&state, &org_name, &customer).await.ok_or("no choices for the customer")?;
    assert_eq!(theirs.len(), 1, "{theirs:?}");
    assert_eq!(key(&theirs[0].id), key(&second));
    let all = working_choices(&state, &org_name, &admin).await.ok_or("no choices for the administrator")?;
    assert_eq!(all.len(), 2, "{all:?}");

    // Someone who may reach only the first company cannot give the second.
    call("assign_company_user", json!({ "user": admin, "company": first })).await.ok();
    let refused = call("on_member_added", joined(Some("users:nobody"), &[], &[&second])).await?;
    assert_eq!(refused["added"], 0, "{refused}");

    // Taking the access away takes the grant with it.
    call("remove_company_user", json!({ "id": rows[0]["id"] })).await?;
    assert!(aether_core::roles::scoped_grants(&org, &customer).await?.is_empty());
    assert!(call("list_company_users", json!({ "user": customer })).await?.as_array().is_some_and(Vec::is_empty));
    Ok(())
}
