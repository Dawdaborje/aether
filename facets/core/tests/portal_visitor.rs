//! A visitor on a company's own support address (`/support/for/<address>`) is served in that company: the request they
//! make, and the one they follow with its key, are in that company's database and no other (see `host_db_audit.rs` for how
//! to run).

use aether_core::app_dir::AppDir;
use aether_core::config_manager::models::{AetherConfig, MediaConfig};
use aether_core::media::build_media_backend;
use aether_core::org_admin::{FirstMember, OrganizationRequest, StorageTarget, create_organization};
use aether_core::plugin_manager::api::{run_system_call, run_visitor_call};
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
async fn a_visitor_on_a_companys_address_is_served_in_that_company() -> TestResult {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(());
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let namespace = format!("aether_visitor_{suffix}");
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
        "helpdesk/helpdesk", "helpdesk/helpdesk_ticket", "helpdesk/helpdesk_kb", "helpdesk/helpdesk_portal", "helpdesk/helpdesk_sla", "helpdesk/helpdesk_canned",
        "helpdesk/helpdesk_email", "helpdesk/helpdesk_csat", "helpdesk/helpdesk_automation",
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
            run_system_call(&state, &org, plugin, function, payload, "visitor")
                .await
                .map_err(|error| format!("{plugin}.{function}: {}", error.message))
        }
    };
    let visitor = |function: &'static str, payload: Value| {
        let (state, org) = (state.clone(), org_name.clone());
        async move { run_visitor_call(&state, &org, "visitors:v1", "helpdesk_portal", function, payload, "visitor").await }
    };
    system("currency", "seed_currencies", json!({})).await?;
    system("company", "seed_default_company", json!({})).await?;
    let first = system("company", "get_default_company", json!({})).await?["id"].as_str().ok_or("no default")?.to_string();
    let second = system("company", "create_company", json!({ "name": "Shop Two", "currency_code": "USD" })).await?["id"]
        .as_str()
        .ok_or("no second company")?
        .to_string();
    let key = |id: &str| id.split_once(':').map_or(id.to_string(), |(_, rest)| rest.to_string());
    // Shop Two has public pages at /support/for/shop-two and lists the helpdesk among its plugins.
    system("company", "update_company", json!({ "id": second, "portal_slug": "Shop-Two" })).await?;
    let clash = system("company", "update_company", json!({ "id": first, "portal_slug": "shop-two" })).await;
    assert!(clash.is_err_and(|e| e.contains("already has that portal address")), "an address belongs to one company");
    let odd = system("company", "update_company", json!({ "id": first, "portal_slug": "no spaces" })).await;
    assert!(odd.is_err(), "only letters, digits and hyphens");
    system("company", "add_company_plugin", json!({ "company": second, "plugin": "helpdesk" })).await?;

    // How many tickets the company's database holds.
    let tickets_in = |company: String| {
        let (databases, org) = (databases.clone(), org_name.clone());
        async move {
            let company = databases.company(&org, &company).await?;
            let mut response = company.query("SELECT VALUE model_id FROM model_schema WHERE name = 'hd_ticket';").await?.check()?;
            let table: Vec<String> = response.take(0)?;
            let table = table.into_iter().next().ok_or("no ticket table")?;
            let mut response = company.query(format!("SELECT VALUE <string> id FROM {table};")).await?.check()?;
            Ok::<usize, Box<dyn std::error::Error>>(response.take::<Vec<String>>(0)?.len())
        }
    };

    // A visitor on Shop Two's address asks for help: the request is in Shop Two's database.
    let made = visitor("portal_submit", json!({ "company": "shop-two", "subject": "Parcel late", "email": "buyer@shop.io", "description": "Where is it?" }))
        .await
        .map_err(|e| e.message)?;
    let (reference, access) = (made["reference"].as_str().ok_or("no reference")?.to_string(), made["key"].as_str().ok_or("no key")?.to_string());
    assert_eq!(made["company"], "shop-two", "the page goes on under the same address: {made}");
    assert_eq!(tickets_in(key(&second)).await?, 1, "in Shop Two");
    assert_eq!(tickets_in(key(&first)).await?, 0, "not in the default company");

    // The background job the submission queues serves the same company: it finds the ticket there and gives it its company.
    let ticket_id = {
        let company = databases.company(&org_name, &key(&second)).await?;
        let mut response = company.query("SELECT VALUE model_id FROM model_schema WHERE name = 'hd_ticket';").await?.check()?;
        let table: Vec<String> = response.take(0)?;
        let mut response = company.query(format!("SELECT VALUE <string> id FROM {};", table[0])).await?.check()?;
        response.take::<Vec<String>>(0)?.into_iter().next().ok_or("no ticket")?
    };
    // The submission queued the job in Shop Two (the kernel stamps a job with the key its request was in), and the worker
    // runs it there.
    let org = state.org(&org_name).await?;
    let mut response = org.query("SELECT scope, payload FROM jobs WHERE function_name = 'intake_finish';").await?.check()?;
    let queued: Vec<Value> = response.take(0)?;
    assert_eq!(queued.len(), 1, "one job: {queued:?}");
    assert_eq!(queued[0]["scope"], json!(format!("company.company:{}", key(&second))), "{queued:?}");
    let job = aether_core_base::scheduler::queue::Job {
        key: "j1".into(),
        kind: "plugin".into(),
        plugin: Some("helpdesk_ticket".into()),
        function: Some("intake_finish".into()),
        payload: Some(queued[0]["payload"].clone()),
        queue: "default".into(),
        attempts: 1,
        max_attempts: 3,
        backoff_secs: 30,
        enqueued_by: None,
        run_as: None,
        scope: queued[0]["scope"].as_str().map(str::to_string),
        task: None,
        request_id: None,
    };
    let finished = aether_core::scheduler::worker::run_plugin_job(&state, &org_name, &job, "helpdesk_ticket", "intake_finish", queued[0]["payload"].clone(), "job-j1")
        .await
        .map_err(|e| e.message)?;
    assert_eq!(finished["company"], json!(second), "the job gave the ticket Shop Two as its company: {finished}");
    assert_eq!(finished["intake_done"], json!(true));

    // The same visitor follows it with the key under Shop Two's address, and not under any other.
    let seen = visitor("portal_view", json!({ "company": "shop-two", "reference": reference, "key": access })).await.map_err(|e| e.message)?;
    assert_eq!(seen["subject"], "Parcel late", "{seen}");
    let elsewhere = visitor("portal_view", json!({ "reference": reference, "key": access })).await;
    assert!(elsewhere.is_err(), "the default company has no such request: {elsewhere:?}");
    let nowhere = visitor("portal_view", json!({ "company": "nope", "reference": reference, "key": access })).await;
    assert!(nowhere.is_err_and(|e| e.message.contains("no help centre")), "an address no company has");
    // A company that has not given itself an address cannot be entered by its name.
    let named = visitor("portal_view", json!({ "company": "acme", "reference": reference, "key": access })).await;
    assert!(named.is_err(), "{named:?}");

    // Shop Two's help centre: an article written there is read and voted on under its address only.
    let in_shop_two = |plugin: &'static str, function: &'static str, payload: Value| {
        let (state, org, second) = (state.clone(), org_name.clone(), second.clone());
        async move {
            let entry = json!({ "key": key(&second), "id": second, "name": "Shop Two" });
            aether_core::plugin_manager::api::run_system_call_in_scope(&state, &org, plugin, function, payload, "kb", ("company.company".into(), key(&second), entry))
                .await
                .map_err(|e| e.message)
        }
    };
    let article = in_shop_two("helpdesk_kb", "create_article", json!({ "title": "Returns", "body": "Send it back within 30 days.", "visibility": "public" })).await?;
    let article_id = article["id"].as_str().ok_or("no article id")?.to_string();
    in_shop_two("helpdesk_kb", "publish_article", json!({ "id": article_id })).await?;
    let slug = in_shop_two("helpdesk_kb", "kb_article", json!({ "slug": article["slug"] })).await?["slug"].as_str().ok_or("no slug")?.to_string();
    let read = visitor("portal_article", json!({ "company": "shop-two", "slug": slug })).await.map_err(|e| e.message)?;
    assert_eq!(read["title"], "Returns", "{read}");
    assert!(visitor("portal_article", json!({ "slug": slug })).await.is_err(), "the default company has no such article");
    visitor("portal_article_helpful", json!({ "company": "shop-two", "slug": slug })).await.map_err(|e| e.message)?;
    let voted = in_shop_two("helpdesk_kb", "kb_article", json!({ "slug": slug })).await?;
    assert_eq!(voted["helpful_yes"], json!(1), "{voted}");
    // A survey link names the company too; a token the company never sent is refused there.
    let survey = visitor("portal_survey", json!({ "company": "shop-two", "token": "not-a-token" })).await;
    assert!(survey.is_err(), "{survey:?}");

    // Without an address the visitor is in the default company.
    let plain = visitor("portal_submit", json!({ "subject": "Hello", "email": "x@y.io" })).await.map_err(|e| e.message)?;
    let plain_ref = plain["reference"].as_str().ok_or("no reference")?.to_string();
    assert!(!plain_ref.is_empty());
    assert_eq!(tickets_in(key(&first)).await?, 1, "in the default company");
    assert_eq!(tickets_in(key(&second)).await?, 1, "and Shop Two still has only its own");
    Ok(())
}
