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
    engine::remote::ws::{Client, Ws},
    opt::auth::Root,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NAMESPACE: &str = "aether_export_run_test";

/// Databases are made one at a time within this test binary (see `data_models.rs`).
static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let db = Surreal::<Client>::init();
        db.connect::<Ws>(address).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let model = invoice();
        let org = {
            let _one_at_a_time = SETUP.lock().await;
            let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.subsec_nanos();
            let org = format!("org_{label}_{suffix}");
            aether_orm::migrate_org(&db, NAMESPACE, &org).await?;
            org
        };
        db.use_ns(NAMESPACE).use_db(&org).await?;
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
                let mut grant = ModelGrant::from_access(&name, &["read".into()], Some(&schema.table));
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
            bridges: None,
            core: None,
            public_base: String::new(),
            open_session: None,
            overlays: None,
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
