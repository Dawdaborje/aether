//! `export::run` against a real SurrealDB (see `host_db_audit.rs` for how to run): format tiers,
//! `auto`, preview, writing page by page, background jobs, who may see a job, and expiry.

use std::collections::HashSet;
use std::sync::Arc;

use aether_core::access::audit::{Actor, AuditContext};
use aether_core::data_model::{
    ModelDef, RuleSet,
    apply::{apply_plans, plan_models},
    schemas_of, sync_ids,
};
use aether_core::kernel::{CallInfo, DbScope, ModelGrant, PluginHostContext, kernel_command};
use aether_core::notifications::NotificationHub;
use aether_core::scheduler::queue;
use aether_storage::{MediaBackend, MediaKey};
use serde_json::{Value, json};
use surrealdb::{
    Surreal,
    engine::any::Any as Client,
    opt::auth::Root,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NAMESPACE: &str = "aether_export_run_test";

/// Databases are made one at a time within this test binary (see `data_models.rs`).
use crate::SETUP;
/// The tests that hold or use the process-wide export permits run one at a time.
static PERMITS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct World {
    session: Arc<Surreal<Client>>,
    org: String,
    model: ModelDef,
    media: Arc<dyn MediaBackend>,
    /// The plugin's rules for `invoice`, if any.
    rules: Option<Arc<RuleSet>>,
}

fn invoice() -> ModelDef {
    let mut model: ModelDef = serde_json::from_value(json!({
        "name": "invoice",
        "fields": [
            { "name": "title", "type": "string" },
            { "name": "amount", "type": "int" }
        ]
    }))
    .unwrap_or_else(|error| panic!("{error}"));
    sync_ids(&mut model);
    model
}

impl World {
    /// An organization with the `invoice` model and `records` invoices, `amount` = 1..=records.
    async fn new(label: &str, records: u32) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        Self::of(invoice(), label, records).await
    }

    /// [`World::new`] with a model of the test's own; it needs `title` and `amount`.
    async fn of(model: ModelDef, label: &str, records: u32) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let org = {
            let _one_at_a_time = SETUP.lock().await;
            let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.subsec_nanos();
            let org = format!("org_{label}_{suffix}");
            aether_orm::migrate_org(&db, &format!("{NAMESPACE}_{org}"), "core").await?;
            org
        };
        db.use_ns(format!("{NAMESPACE}_{org}")).use_db("core").await?;
        let session = Arc::new(db);
        let plans = plan_models(&session, "notes", std::slice::from_ref(&model)).await?;
        apply_plans(&session, &plans).await?;
        let field = |name: &str| model.fields.iter().find(|f| f.name == name).and_then(|f| f.id.clone()).unwrap_or_default();
        session
            .query(format!("FOR $i IN 1..={records} {{ CREATE type::table($table) SET {} = 'Invoice ' + <string> $i, {} = $i; }};", field("title"), field("amount")))
            .bind(("table", model.model_id.clone().unwrap_or_default()))
            .await?
            .check()?;
        let media: Arc<dyn MediaBackend> = Arc::new(aether_storage::ObjectStoreBackend::new(object_store::memory::InMemory::new()));
        Ok(Some(Self { session, org, model, media, rules: None }))
    }

    async fn set(&self, key: &str, value: Value) -> TestResult {
        self.session
            .query("CREATE settings_items SET label = $key, s_key = $key, s_value = $value, is_secret = false;")
            .bind(("key", key.to_string()))
            .bind(("value", value))
            .await?
            .check()?;
        Ok(())
    }

    fn ctx(&self) -> PluginHostContext {
        self.ctx_as("users:u1")
    }

    fn ctx_as(&self, user: &str) -> PluginHostContext {
        let grants = schemas_of(std::slice::from_ref(&self.model))
            .into_iter()
            .map(|(name, schema)| {
                let mut grant = ModelGrant::from_access(&name, &["read".into(), "write".into()], Some(&schema.table));
                grant.schema = Some(schema);
                grant.rules = self.rules.clone();
                (name, grant)
            })
            .collect();
        let mut ctx = PluginHostContext::new(
            "notes",
            ["export::run".to_string()].into_iter().collect::<HashSet<_>>(),
            grants,
            self.session.clone(),
            DbScope::new(NAMESPACE, &self.org),
            NotificationHub::default(),
            CallInfo::new(
                AuditContext { actor: Actor::User(user.into()), request_id: "r".into(), ip: None, user_agent: None },
                "f",
            ),
        );
        ctx.services = Some(aether_core::kernel::HostServices {
            cache: aether_core::cache::Cache::from_config(&aether_core::cache::CacheConfig {
                default_ttl_secs: None,
                coherence_signals: false,
                ..Default::default()
            })
            .expect("cache"),
            media: self.media.clone(),
            scheduler: None,
            files_root: None,
            package: None,
            bridges: None,
            core: None,
            public_base: String::new(),
            databases: None,
            overlays: None,
            secrets: None,
        });
        ctx
    }

    async fn export(&self, payload: Value) -> Result<Value, Box<dyn std::error::Error>> {
        Ok(kernel_command(&self.ctx(), "export::run", payload).await?["data"].clone())
    }

    async fn status(&self, user: &str, job: &str) -> Result<Value, aether_core::kernel::HostError> {
        Ok(kernel_command(&self.ctx_as(user), "export::status", json!({ "job": job })).await?["data"].clone())
    }

    /// Take the queued export off the scheduler's queue and run it as the person who asked (the
    /// scheduler's `run` builds that person's context from an installed plugin; here it is `ctx`).
    async fn run_queued(&self) -> Result<String, Box<dyn std::error::Error>> {
        let taken = queue::claim(&self.session, "test", &[], 5, 60).await?;
        let job = taken.into_iter().find(|j| j.kind == aether_core::export::job::KIND).ok_or("no export queued")?;
        let ulid = job.payload.as_ref().and_then(|p| p["job"].as_str()).ok_or("the job names no export")?.to_string();
        let row = aether_core::export::job::find(&self.session, &ulid).await?.ok_or("no job row")?;
        let mut reader = self.ctx();
        reader.granted_capabilities.insert("db::query".into());
        aether_core::export::job::execute(&reader, &row).await?;
        Ok(ulid)
    }

    /// The app state the scheduler's `run` gets, over this test database (see `scheduler.rs`).
    async fn app_state(&self) -> Result<(aether_core::state::AppState, tempfile::TempDir), Box<dyn std::error::Error>> {
        let root = (*self.session).clone();
        {
            let _one_at_a_time = SETUP.lock().await;
            aether_orm::migrate_core(&root, &format!("{NAMESPACE}_core"), "main").await?;
        }
        let dir = tempfile::tempdir()?;
        let mut config = aether_core::config_manager::models::AetherConfig::default();
        config.app_dir = dir.path().to_path_buf();
        config.media = aether_core::config_manager::models::MediaConfig::default_for(dir.path());
        config.security.secret_key = Some("a long test secret key for export runs 123456".into());
        let state = aether_core::state::AppState::with_prefix(root, config, format!("{NAMESPACE}_"), None).await?;
        Ok((state, dir))
    }

    /// The queued export job, taken off the queue as a worker would.
    async fn claim_export(&self) -> Result<queue::Job, Box<dyn std::error::Error>> {
        let taken = queue::claim(&self.session, "test", &[], 5, 60).await?;
        Ok(taken.into_iter().find(|j| j.kind == aether_core::export::job::KIND).ok_or("no export queued")?)
    }

    async fn row(&self, ulid: &str) -> Result<Value, Box<dyn std::error::Error>> {
        Ok(aether_core::export::job::find(&self.session, ulid).await?.ok_or("no job row")?)
    }

    fn field(&self, name: &str) -> String {
        self.model.fields.iter().find(|f| f.name == name).and_then(|f| f.id.clone()).unwrap_or_default()
    }

    async fn file(&self, answer: &Value) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let name = answer["storage_key"].as_str().ok_or("no storage_key")?;
        Ok(self.media.get(&MediaKey::parse(&format!("plugins/notes/{name}"))?).await?.to_vec())
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn preview_counts_everything_but_returns_fifty_rows() -> TestResult {
    let Some(world) = World::new("preview", 120).await? else {
        return Ok(());
    };
    let answer = world.export(json!({ "model": "invoice", "preview": true })).await?;
    assert_eq!(answer["preview"], true);
    assert_eq!(answer["count"], 120);
    assert_eq!(answer["rows"].as_array().map(Vec::len), Some(50));
    assert_eq!(answer["totals"]["amount"].as_f64(), Some(7260.0), "{answer}");
    assert!(answer["totals"].get("title").is_none(), "only numeric fields are summed: {answer}");
    assert_eq!(answer["format"], "csv");
    assert!(answer["switched_from"].is_null());
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn preview_leaves_hidden_columns_out_of_the_totals() -> TestResult {
    let Some(mut world) = World::new("hidden", 120).await? else {
        return Ok(());
    };
    let rules = RuleSet::parse(
        &json!({
            "model": "invoice",
            "access": [ { "name": "everyone", "operations": ["read"] } ],
            "fields": [ { "fields": ["amount"], "read_roles": ["approver"] } ]
        })
        .to_string(),
    )?;
    world.rules = Some(Arc::new(rules));
    let answer = world.export(json!({ "model": "invoice", "preview": true })).await?;
    assert_eq!(answer["count"], 120);
    assert_eq!(answer["rows"].as_array().map(Vec::len), Some(50));
    assert!(answer["rows"][0]["amount"].is_null(), "{answer}");
    assert_eq!(answer["totals"], json!({}), "{answer}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn preview_of_nothing_is_empty_not_an_error() -> TestResult {
    let Some(world) = World::new("empty", 120).await? else {
        return Ok(());
    };
    let answer = world.export(json!({ "model": "invoice", "preview": true, "filter": { "amount": 9999 } })).await?;
    assert_eq!(answer["count"], 0);
    assert_eq!(answer["rows"], json!([]));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn default_format_is_still_csv() -> TestResult {
    let Some(world) = World::new("csv", 120).await? else {
        return Ok(());
    };
    let answer = world.export(json!({ "model": "invoice" })).await?;
    assert_eq!(answer["format"], "csv");
    assert_eq!(answer["rows"], 120);
    assert!(answer["switched_from"].is_null());
    let file = world.file(&answer).await?;
    assert_eq!(answer["bytes"].as_u64(), Some(file.len() as u64));
    assert!(file.starts_with("\u{feff}title,amount\n".as_bytes()), "{:?}", String::from_utf8_lossy(&file[..20]));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_locale_or_notation_decides_how_numbers_and_dates_are_written() -> TestResult {
    let mut model: ModelDef = serde_json::from_value(json!({
        "name": "invoice",
        "fields": [
            { "name": "title", "type": "string" },
            { "name": "amount", "type": "int" },
            { "name": "price", "type": "decimal", "scale": 2 },
            { "name": "due", "type": "date" },
            { "name": "sent", "type": "datetime" }
        ]
    }))?;
    sync_ids(&mut model);
    let Some(world) = World::of(model, "notation", 0).await? else {
        return Ok(());
    };
    let mut writer = world.ctx();
    writer.granted_capabilities.insert("db::mutate".into());
    let data = json!({ "title": "One; two, 2.5", "amount": 1200, "price": "1234.50", "due": "2026-03-01", "sent": "2026-03-01T14:30:00Z" });
    kernel_command(&writer, "db::create", json!({ "model": "invoice", "data": data })).await?;
    let text = async |payload: Value| -> Result<String, Box<dyn std::error::Error>> {
        let answer = world.export(payload).await?;
        Ok(String::from_utf8(world.file(&answer).await?)?.trim_start_matches('\u{feff}').to_string())
    };

    let german = text(json!({ "model": "invoice", "locale": "de-DE" })).await?;
    assert_eq!(german, "title;amount;price;due;sent\n\"One; two, 2.5\";1200;1234,50;01/03/2026;01/03/2026 14:30:00\n");
    let american = text(json!({ "model": "invoice", "notation": { "date_order": "mdy" } })).await?;
    assert!(american.ends_with(",1200,1234.50,03/01/2026,03/01/2026 14:30:00\n"), "{american}");
    let stored = text(json!({ "model": "invoice" })).await?;
    assert!(stored.contains(",1234.50,2026-03-01,2026-03-01T14:30:00Z"), "{stored}");

    for refused in [json!({ "locale": "tlh" }), json!({ "locale": "fr", "notation": {} }), json!({ "notation": { "decimal": "," } })] {
        let mut payload = refused.clone();
        payload["model"] = json!("invoice");
        assert!(world.export(payload).await.is_err(), "{refused}");
    }

    // A background export keeps the notation in its job.
    world.set("export.sync_max_rows", json!(0)).await?;
    let queued = world.export(json!({ "model": "invoice", "locale": "de-DE" })).await?;
    let ulid = queued["job"].as_str().ok_or("no job")?;
    assert_eq!(world.run_queued().await?, ulid);
    let status = world.status("users:u1", ulid).await?;
    assert!(String::from_utf8(world.file(&status).await?)?.contains(";1234,50;01/03/2026;"), "{status}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn auto_switches_tier_by_settings() -> TestResult {
    let Some(world) = World::new("auto", 120).await? else {
        return Ok(());
    };
    world.set("export.xlsx_max_rows", json!(10)).await?;
    world.set("export.csv_max_rows", json!("100")).await?;
    let auto = world.export(json!({ "model": "invoice", "format": "auto" })).await?;
    assert_eq!(auto["format"], "csv.gz", "{auto}");
    assert!(auto["switched_from"].is_null());
    assert!(auto["storage_key"].as_str().is_some_and(|k| k.ends_with(".csv.gz")));
    let xlsx = world.export(json!({ "model": "invoice", "format": "xlsx" })).await?;
    assert_eq!(xlsx["format"], "csv.gz");
    assert_eq!(xlsx["switched_from"], "xlsx");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn exported_csv_has_every_row_once() -> TestResult {
    let Some(world) = World::new("pages", 1234).await? else {
        return Ok(());
    };
    let answer = world.export(json!({ "model": "invoice", "include_id": true, "filter": { "amount": { "gt": 0 } } })).await?;
    assert_eq!(answer["rows"], 1234);
    let text = String::from_utf8(world.file(&answer).await?)?;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1235);
    assert_eq!(lines[0], "\u{feff}id,title,amount");
    let ids: HashSet<&str> = lines[1..].iter().filter_map(|line| line.split(',').next()).collect();
    assert_eq!(ids.len(), 1234, "every id appears once");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn find_after_pages_by_id_without_reading_from_the_start() -> TestResult {
    let Some(world) = World::new("after", 25).await? else {
        return Ok(());
    };
    let mut reader = world.ctx();
    reader.granted_capabilities.insert("db::query".into());
    let find = async |payload: Value| kernel_command(&reader, "db::find", payload).await;
    let filter = json!({ "title": { "like": "invoice" }, "amount": { "gt": 5 } });
    let whole = find(json!({ "model": "invoice", "filter": filter, "order": "id" })).await?["data"].clone();
    assert_eq!(whole.as_array().map(Vec::len), Some(20));

    let mut paged: Vec<Value> = Vec::new();
    loop {
        let after = paged.last().map(|row| row["id"].clone());
        let page = find(json!({ "model": "invoice", "filter": filter, "after": after, "order": "id", "limit": 7 })).await?["data"].clone();
        let page = page.as_array().cloned().unwrap_or_default();
        paged.extend(page.iter().cloned());
        if page.len() < 7 {
            break;
        }
    }
    assert_eq!(Value::Array(paged), whole, "the pages are the whole list, in order, each record once");

    let refused = find(json!({ "model": "invoice", "after": whole[0]["id"], "order": "amount" })).await.err().ok_or("another order was taken")?;
    assert!(refused.to_string().contains("pages by record id"), "{refused}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn large_exports_run_in_the_background() -> TestResult {
    let Some(world) = World::new("background", 120).await? else {
        return Ok(());
    };
    world.set("export.sync_max_rows", json!(10)).await?;
    let answer = world.export(json!({ "model": "invoice" })).await?;
    assert_eq!(answer["status"], "queued", "{answer}");
    assert_eq!(answer["count"], 120);
    assert_eq!(answer["format"], "csv");
    assert!(answer.get("storage_key").is_none(), "nothing is written yet: {answer}");
    let ulid = answer["job"].as_str().ok_or("no job")?;
    assert_eq!(world.status("users:u1", ulid).await?["status"], "queued");

    assert_eq!(world.run_queued().await?, ulid);
    let status = world.status("users:u1", ulid).await?;
    assert_eq!(status["status"], "done", "{status}");
    assert_eq!(status["rows"], 120);
    assert_eq!(status["download"], format!("/api/ui/exports/{ulid}"));
    let file = world.file(&status).await?;
    assert_eq!(status["bytes"].as_u64(), Some(file.len() as u64));
    assert_eq!(String::from_utf8(file)?.lines().count(), 121);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_pdf_is_written_now_or_in_the_background() -> TestResult {
    let Some(world) = World::new("pdf", 120).await? else {
        return Ok(());
    };
    let now = world.export(json!({ "model": "invoice", "format": "pdf", "title": "Invoices" })).await?;
    assert_eq!((&now["format"], &now["rows"]), (&json!("pdf"), &json!(120)), "{now}");
    assert!(world.file(&now).await?.starts_with(b"%PDF"));

    world.set("export.sync_max_rows", json!(10)).await?;
    let answer = world.export(json!({ "model": "invoice", "format": "pdf" })).await?;
    assert_eq!(answer["status"], "queued", "{answer}");
    let ulid = answer["job"].as_str().ok_or("no job")?;
    assert_eq!(world.run_queued().await?, ulid);
    let status = world.status("users:u1", ulid).await?;
    assert_eq!((&status["status"], &status["rows"]), (&json!("done"), &json!(120)), "{status}");
    assert!(world.file(&status).await?.starts_with(b"%PDF"));

    let refused = world.export(json!({ "model": "invoice", "format": "csv", "title": "Invoices" })).await.err().ok_or("a csv took a title")?;
    assert!(refused.to_string().contains("for the pdf format"), "{refused}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn another_member_cannot_see_the_job() -> TestResult {
    let Some(world) = World::new("others", 120).await? else {
        return Ok(());
    };
    let answer = world.export(json!({ "model": "invoice" })).await?;
    let ulid = answer["job"].as_str().ok_or("no job")?;
    assert_eq!(answer["download"], format!("/api/ui/exports/{ulid}"), "{answer}");
    assert_eq!(world.status("users:u1", ulid).await?["status"], "done");

    let theirs = world.status("users:u2", ulid).await.err().ok_or("another member saw the job")?.to_string();
    let unknown = world.status("users:u1", "01JUNKNOWN0000000000000000").await.err().ok_or("an unknown job was found")?.to_string();
    assert_eq!(theirs, unknown, "the same answer for someone else's job and for none");

    world
        .session
        .query("UPDATE export_jobs SET expires_at = time::now() - 1s WHERE ulid = $ulid;")
        .bind(("ulid", ulid.to_string()))
        .await?
        .check()?;
    let expired = world.status("users:u1", ulid).await.err().ok_or("an expired job was shown")?.to_string();
    assert_eq!(expired, unknown, "an expired job is not found either");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn rows_deleted_before_the_job_runs_are_skipped_not_duplicated() -> TestResult {
    let Some(world) = World::new("shrink", 1234).await? else {
        return Ok(());
    };
    world.set("export.sync_max_rows", json!(10)).await?;
    let answer = world.export(json!({ "model": "invoice", "include_id": true })).await?;
    assert_eq!(answer["count"], 1234);
    let ulid = answer["job"].as_str().ok_or("no job")?;
    world
        .session
        .query(format!("DELETE type::table($table) WHERE {} <= 10;", world.field("amount")))
        .bind(("table", world.model.model_id.clone().unwrap_or_default()))
        .await?
        .check()?;

    world.run_queued().await?;
    let status = world.status("users:u1", ulid).await?;
    assert_eq!(status["rows"], 1224, "what was written, not the earlier count: {status}");
    let text = String::from_utf8(world.file(&status).await?)?;
    let ids: HashSet<&str> = text.lines().skip(1).filter_map(|line| line.split(',').next()).collect();
    assert_eq!(ids.len(), 1224, "every id once");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_background_export_stops_past_max_rows() -> TestResult {
    let Some(world) = World::new("growth", 1234).await? else {
        return Ok(());
    };
    world.set("export.sync_max_rows", json!(10)).await?;
    let answer = world.export(json!({ "model": "invoice" })).await?;
    assert_eq!(answer["status"], "queued");
    // The limit is lowered after it was queued, as if records had been added meanwhile.
    world.set("export.max_rows", json!(1000)).await?;
    let error = world.run_queued().await.err().ok_or("the export ran past the limit")?.to_string();
    assert!(error.contains("more than 1000 records match; narrow the filter"), "{error}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn expired_jobs_are_purged() -> TestResult {
    let Some(world) = World::new("purge", 120).await? else {
        return Ok(());
    };
    let answer = world.export(json!({ "model": "invoice" })).await?;
    let ulid = answer["job"].as_str().ok_or("no job")?;
    assert!(world.file(&answer).await.is_ok());
    world
        .session
        .query("UPDATE export_jobs SET expires_at = time::now() - 1s WHERE ulid = $ulid;")
        .bind(("ulid", ulid.to_string()))
        .await?
        .check()?;

    world.export(json!({ "model": "invoice", "preview": true })).await?;
    assert!(aether_core::export::job::find(&world.session, ulid).await?.is_none(), "the row is deleted");
    assert!(world.file(&answer).await.is_err(), "and its file");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_background_export_past_its_deadline_fails_and_says_why() -> TestResult {
    let Some(world) = World::new("deadline", 120).await? else {
        return Ok(());
    };
    world.set("export.sync_max_rows", json!(10)).await?;
    let ulid = world.export(json!({ "model": "invoice" })).await?["job"].as_str().ok_or("no job")?.to_string();
    let (state, _dir) = world.app_state().await?;
    let job = world.claim_export().await?;
    let _permits = PERMITS.lock().await;
    aether_core::export::job::run_within(&state, &world.org, &job, std::time::Duration::ZERO)
        .await
        .map_err(|(message, _)| message)?;
    let row = world.row(&ulid).await?;
    assert_eq!(row["status"], "failed", "{row}");
    assert_eq!(row["error"], "too large to export within 0 s; narrow the filter");
    Ok(())
}

#[test]
fn the_export_deadline_leaves_room_before_the_scheduler_limit() {
    use aether_core::export::job::deadline;
    assert_eq!(deadline(120).as_secs(), 105);
    assert_eq!(deadline(20).as_secs(), 10, "never under 10 s");
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_background_export_waits_when_two_are_running() -> TestResult {
    let Some(world) = World::new("busy", 120).await? else {
        return Ok(());
    };
    world.set("export.sync_max_rows", json!(10)).await?;
    let ulid = world.export(json!({ "model": "invoice" })).await?["job"].as_str().ok_or("no job")?.to_string();
    let (state, _dir) = world.app_state().await?;
    let job = world.claim_export().await?;
    let _permits = PERMITS.lock().await;
    let held = aether_core::export::job::RUNNING.acquire_many(aether_core::export::job::MAX_RUNNING as u32).await?;
    aether_core::export::job::run(&state, &world.org, &job).await.map_err(|(message, _)| message)?;
    drop(held);
    assert_eq!(world.row(&ulid).await?["status"], "queued");
    let mut response = world
        .session
        .query("SELECT VALUE payload.job FROM jobs WHERE kind = 'export' AND state = 'queued' AND run_at > time::now() + 20s;")
        .await?
        .check()?;
    let later: Vec<Value> = response.take(0)?;
    assert_eq!(later, vec![json!(ulid)], "the same export is queued again, about 30 s later");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_failed_enqueue_fails_the_job_row() -> TestResult {
    let Some(world) = World::new("noqueue", 120).await? else {
        return Ok(());
    };
    world.set("export.sync_max_rows", json!(10)).await?;
    world.session.query("DEFINE EVENT OVERWRITE refuse ON jobs WHEN $event = 'CREATE' THEN { THROW 'the queue is closed' };").await?.check()?;
    let error = world.export(json!({ "model": "invoice" })).await.err().ok_or("the export was queued")?.to_string();
    assert!(error.contains("the export could not be queued"), "{error}");
    let mut response = world.session.query("SELECT status, error FROM export_jobs;").await?.check()?;
    let rows: Vec<Value> = response.take(0)?;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["status"], "failed", "{rows:?}");
    assert!(rows[0]["error"].as_str().is_some_and(|e| e.starts_with("the export could not be queued")), "{rows:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn an_export_past_max_mb_is_stopped() -> TestResult {
    let Some(world) = World::new("megabytes", 120).await? else {
        return Ok(());
    };
    world.set("export.max_mb", json!(0)).await?;
    let error = world.export(json!({ "model": "invoice" })).await.err().ok_or("the export was written")?.to_string();
    assert!(error.contains("the export is larger than 0 MB; narrow the filter or choose fewer fields"), "{error}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn json_is_refused_above_the_csv_tier() -> TestResult {
    let Some(world) = World::new("json", 120).await? else {
        return Ok(());
    };
    world.set("export.csv_max_rows", json!(100)).await?;
    let error = world.export(json!({ "model": "invoice", "format": "json" })).await.err().ok_or("json was written")?.to_string();
    assert!(error.contains("json exports are limited to 100 rows; use csv or csv.gz"), "{error}");
    assert!(world.export(json!({ "model": "invoice", "format": "json", "filter": { "amount": { "lte": 100 } } })).await.is_ok());
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn an_export_not_started_by_a_person_is_refused_above_the_sync_limit() -> TestResult {
    let Some(world) = World::new("system", 120).await? else {
        return Ok(());
    };
    world.set("export.sync_max_rows", json!(10)).await?;
    let mut ctx = world.ctx();
    ctx.audit.actor = Actor::System("system:scheduler".into());
    let error = kernel_command(&ctx, "export::run", json!({ "model": "invoice" })).await.err().ok_or("the export ran")?.to_string();
    assert!(
        error.contains("more than 10 records match; an export that is not started by a person can write at most 10 rows; narrow the filter"),
        "{error}"
    );
    ctx.audit.actor = Actor::Anonymous;
    let small = kernel_command(&ctx, "export::run", json!({ "model": "invoice", "filter": { "amount": { "lte": 10 } } })).await?["data"].clone();
    assert_eq!(small["rows"], 10);
    assert!(small.get("job").is_none() && small.get("download").is_none(), "no link nobody can follow: {small}");
    assert!(small["storage_key"].is_string());
    Ok(())
}
