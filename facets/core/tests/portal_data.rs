//! Who works in which company decides which company's database a helpdesk call reads and writes: a customer of one
//! company's portal, a staff member of that company, and an administrator of both (see `host_db_audit.rs` for how to run).

use aether_core::app_dir::AppDir;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::media::build_media_backend;
use aether_core::org_admin::{FirstMember, OrganizationRequest, StorageTarget, assign_user, create_organization, create_user};
use aether_core::plugin_manager::api::{run_system_call, run_user_call};
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, load_plugin};
use aether_core::state::AppState;
use serde_json::{Value, json};
use surrealdb::{
    Surreal,
    engine::any::Any as Client,
    opt::auth::Root,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

async fn id_of(db: &Surreal<Client>, login: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut response = db.query("SELECT VALUE <string> id FROM users WHERE username = $n LIMIT 1;").bind(("n", login.to_string())).await?.check()?;
    let ids: Vec<String> = response.take(0)?;
    ids.into_iter().next().ok_or_else(|| format!("{login} is missing").into())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn people_reach_the_database_of_the_company_they_work_in() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_portaldata_{suffix}");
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
    for (login, mail) in [("sam", "sam@acme.io"), ("cust", "cust@shop.io")] {
        create_user(&databases, login, mail, "correct horse").await?;
        assign_user(&databases, login, &org_name).await?;
    }
    db.use_ns(format!("{}core", namespace)).use_db("main").await?;
    let (ada, sam, cust) = (id_of(&db, "ada").await?, id_of(&db, "sam").await?, id_of(&db, "cust").await?);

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
    let system = |plugin: &'static str, function: &'static str, payload: Value| {
        let (state, org) = (state.clone(), org_name.clone());
        async move {
            run_system_call(&state, &org, plugin, function, payload, "portal-data")
                .await
                .map_err(|error| format!("{plugin}.{function}: {}", error.message))
        }
    };
    let as_user = |user: String, function: &'static str, payload: Value| {
        let (state, org) = (state.clone(), org_name.clone());
        async move { run_user_call(&state, &org, &user, "helpdesk", function, payload, "portal-data").await }
    };
    system("currency", "seed_currencies", json!({})).await?;
    system("company", "seed_default_company", json!({})).await?;
    let first = system("company", "get_default_company", json!({})).await?["id"].as_str().ok_or("no default")?.to_string();
    let second = system("company", "create_company", json!({ "name": "Shop Two", "currency_code": "USD" })).await?["id"]
        .as_str()
        .ok_or("no second company")?
        .to_string();
    let key = |id: &str| id.split_once(':').map_or(id.to_string(), |(_, rest)| rest.to_string());

    // Shop Two lists the plugins it has (a company that lists none has none); the helpdesk is one of them.
    system("company", "add_company_plugin", json!({ "company": second, "plugin": "helpdesk" })).await?;
    // Sam works for Shop Two only; the customer is a portal user of Shop Two; Ada is an administrator of both.
    system("company", "assign_company_user", json!({ "user": sam, "company": second })).await?;
    let party = system("party", "create_person", json!({ "name": "Cu Stomer" })).await?["id"].as_str().ok_or("no party")?.to_string();
    let invited = system(
        "company",
        "on_member_added",
        json!({ "payload": { "user_id": cust, "email": "cust@shop.io", "org": org_name,
            "extra": { "companies": [second], "portal": true, "party": party },
            "invited_by": ada, "invited_by_roles": ["org_admin"] } }),
    )
    .await?;
    assert_eq!(invited["added"], 1, "{invited}");
    aether_core::roles::grant(&databases, &org_name, "sam", "helpdesk.hd_admin").await?;
    aether_core::roles::grant(&databases, &org_name, "ada", "helpdesk.hd_admin").await?;

    let in_company = |company: String, id: String| {
        let (databases, org) = (databases.clone(), org_name.clone());
        async move {
            let company = databases.company(&org, &company).await?;
            let mut response = company.query("SELECT VALUE id FROM type::record($id);").bind(("id", id)).await?.check()?;
            Ok::<usize, surrealdb::Error>(response.take::<Vec<surrealdb::types::RecordId>>(0)?.len())
        }
    };

    // The default company is open to every member, so Sam starts in it; switching to Shop Two (as the shell does)
    // sends what Sam writes to that company's database and no other.
    let org = state.org(&org_name).await?;
    aether_core::company_context::remember(&org, &sam, &second).await?;
    let by_sam = as_user(sam.clone(), "create_tag", json!({ "code": "sam", "name": "Sam" })).await.map_err(|e| e.message)?;
    let sam_tag = by_sam["id"].as_str().ok_or("no tag id")?.to_string();
    assert_eq!(in_company(key(&second), sam_tag.clone()).await?, 1, "in Shop Two");
    assert_eq!(in_company(key(&first), sam_tag).await?, 0, "not in the default company");

    // Ada, working in the default company, writes there and not in Shop Two.
    let by_ada = as_user(ada.clone(), "create_tag", json!({ "code": "ada", "name": "Ada" })).await.map_err(|e| e.message)?;
    let ada_tag = by_ada["id"].as_str().ok_or("no tag id")?.to_string();
    assert_eq!(in_company(key(&first), ada_tag.clone()).await?, 1, "in the default company");
    assert_eq!(in_company(key(&second), ada_tag).await?, 0, "not in Shop Two");

    // The customer can work in Shop Two only, so that is where anything they are allowed to do is routed.
    let theirs = aether_core::plugin_manager::api::working_choices(&state, &org_name, &cust).await.ok_or("no choices")?;
    assert_eq!(theirs.len(), 1, "{theirs:?}");
    assert_eq!(key(&theirs[0].id), key(&second));

    // The customer has no helpdesk staff rights: refused, and nothing is written anywhere.
    let refused = as_user(cust.clone(), "create_tag", json!({ "code": "cust", "name": "Customer" })).await;
    assert!(refused.is_err(), "a portal customer cannot create a helpdesk master: {refused:?}");
    for company in [key(&first), key(&second)] {
        let company = databases.company(&org_name, &company).await?;
        let mut response = company.query("SELECT VALUE <string> (code ?? '') FROM mdl_hnaxfhqet3;").await?.check()?;
        let codes: Vec<String> = response.take(0)?;
        assert!(!codes.iter().any(|code| code == "cust"), "{codes:?}");
    }
    Ok(())
}
