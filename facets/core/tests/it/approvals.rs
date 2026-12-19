//! Approvals of workflow moves (docs/architecture/approvals.md): the request, its answers, voiding,
//! delegation and deadlines, on a purchase (see `host_db_audit.rs` for how to run).

use aether_core::approvals::Refusal;
use aether_core::config_manager::models::AetherConfig;
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, load_plugin, upgrade_plugins};
use aether_core::state::AppState;
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Res<T> = Result<T, Box<dyn std::error::Error>>;

const PURCHASE: &str = r#"{ "model_id": "mdl_a1b2c3d4f1", "name": "purchase", "label": "Purchase", "title_field": "title", "chatter": { "enabled": true }, "fields": [
    { "id": "fld_a1b2c3d4f1", "name": "title", "type": "string" },
    { "id": "fld_a1b2c3d4f2", "name": "amount", "type": "int" },
    { "id": "fld_a1b2c3d4f3", "name": "manager", "type": "string" },
    { "id": "fld_a1b2c3d4f5", "name": "shipping", "type": "decimal", "scale": 2 },
    { "id": "fld_a1b2c3d4f6", "name": "due", "type": "date" },
    { "id": "fld_a1b2c3d4f7", "name": "asked", "type": "datetime" },
    { "id": "fld_a1b2c3d4f8", "name": "urgent", "type": "bool" },
    { "id": "fld_a1b2c3d4f4", "name": "state", "type": "select", "default": "draft", "options": [
        { "id": "opt_a1b2c3d4f1", "value": "draft" }, { "id": "opt_a1b2c3d4f2", "value": "submitted" },
        { "id": "opt_a1b2c3d4f3", "value": "approved" }, { "id": "opt_a1b2c3d4f4", "value": "rejected" } ] } ] }"#;

/// The spec's purchase approval: the manager, and above 5 000 two finance managers.
pub const SPEC_APPROVAL: &str = r#"{
    "steps": [
        { "name": "manager", "approvers": [{ "field": "manager" }], "min": 1 },
        { "name": "finance", "when": { "amount": { "gt": 5000 } }, "approvers": [{ "role": "finance_manager" }], "min": 2 }
    ],
    "timeout": "3d",
    "on_timeout": { "escalate": [{ "role": "finance_director" }] },
    "on_reject": "reject" }"#;

fn rules(approval: Option<&str>) -> String {
    let approval = approval.map(|a| format!(r#", "approval": {a}"#)).unwrap_or_default();
    format!(
        r#"{{ "model": "purchase", "workflow": {{ "field": "state", "transitions": [
        {{ "name": "submit", "from": ["draft"], "to": "submitted" }},
        {{ "name": "approve", "from": ["submitted"], "to": "approved"{approval} }},
        {{ "name": "reject", "from": ["submitted"], "to": "rejected" }},
        {{ "name": "reopen", "from": ["rejected"], "to": "draft" }} ] }} }}"#
    )
}

const SCRIPT: &str = "fn add(input) { db::create(\"purchase\", input) }\n\
    fn change(input) { db::update(\"purchase\", input.id, input.data) }\n\
    fn read(input) { db::get(\"purchase\", input.id) }\n";

pub struct World {
    pub state: AppState,
    pub db: std::sync::Arc<Surreal<Client>>,
    package: std::path::PathBuf,
    app_dir: std::path::PathBuf,
    databases: aether_core::databases::Databases,
    _directory: tempfile::TempDir,
}

async fn write_plugin(dir: &std::path::Path, approval: Option<&str>, version: &str) -> std::io::Result<()> {
    for folder in ["models", "rules", "pages"] {
        tokio::fs::create_dir_all(dir.join(folder)).await?;
    }
    let manifest = format!(
        "[plugin]\nname = \"buy\"\nlabel = \"Buy\"\nversion = \"{version}\"\nscript = \"main.rhai\"\n\
         capabilities = [\"db::query\", \"db::mutate\"]\naccess_models = [{{ name = \"purchase\", permissions = [\"read\", \"write\"] }}]\n\
         [[roles]]\nname = \"writer\"\n[[roles]]\nname = \"finance_manager\"\n[[roles]]\nname = \"finance_director\"\n\
         [[roles]]\nname = \"lead\"\n"
    );
    tokio::fs::write(dir.join("plugin.toml"), manifest).await?;
    tokio::fs::write(dir.join("main.rhai"), SCRIPT).await?;
    tokio::fs::write(dir.join("models/purchase.json"), PURCHASE).await?;
    let page = "<page route=\"/purchases/{id}\" title=\"Purchase\" model=\"purchase\"><text>A purchase</text></page>";
    tokio::fs::write(dir.join("pages/purchase.xml"), page).await?;
    tokio::fs::write(dir.join("rules/purchase.json"), rules(approval)).await
}

impl World {
    /// An organization with the `buy` plugin, its approve move needing `approval` (none: a plain move).
    pub async fn new(label: &str, approval: Option<&str>) -> Res<Option<Self>> {
        let Ok(address) = std::env::var("AETHER_TEST_DB") else {
            eprintln!("AETHER_TEST_DB is not set; skipping");
            return Ok(None);
        };
        let db = Surreal::<Client>::init();
        db.connect(format!("ws://{address}")).await?;
        db.signin(Root { username: "root".into(), password: "root".into() }).await?;
        let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let namespace = format!("aether_appr_{label}_{suffix}");
        aether_orm::migrate_core(&db, &format!("{namespace}core"), "main").await?;
        let databases = aether_core::databases::Databases::new(db.clone(), &namespace);
        aether_orm::migrate_org(&db, &format!("{namespace}acme"), "core").await?;
        db.use_ns(format!("{namespace}core")).use_db("main").await?;
        db.query("CREATE org_databases SET db_name = 'acme';").await?.check()?;

        let directory = tempfile::tempdir()?;
        let app_dir = directory.path().join("app");
        let mut config = AetherConfig::default();
        config.app_dir = app_dir.clone();
        config.tenancy.single_org_db_name = "acme".into();
        config.media = aether_core::config_manager::models::MediaConfig::default_for(&app_dir);
        config.security.secret_key = Some("a long test secret key for approvals 1234567890".into());

        let package = directory.path().join("packages/buy");
        write_plugin(&package, approval, "0.1.0").await?;
        load_plugin(&databases.platform().await?, &app_dir, &package).await?;
        install_plugins(&databases, "acme", &["buy".parse::<PluginSpec>()?]).await?;
        let state = AppState::with_prefix(db.clone(), config, &namespace, None).await?;
        let db = state.org("acme").await?;
        Ok(Some(Self { state, db, package, app_dir, databases, _directory: directory }))
    }

    /// Install a new version of `buy` with this approval (none: the move no longer needs one).
    pub async fn reinstall(&self, approval: Option<&str>, version: &str) -> TestResult {
        write_plugin(&self.package, approval, version).await?;
        load_plugin(&self.databases.platform().await?, &self.app_dir, &self.package).await?;
        upgrade_plugins(&self.databases, "acme", &[format!("buy@{version}").parse::<PluginSpec>()?]).await?;
        Ok(())
    }

    pub async fn query(&self, sql: &str) -> Res<Vec<Value>> {
        let mut response = self.db.query(sql).await?.check()?;
        Ok(response.take(0)?)
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_approval_tables_exist_after_migration() -> TestResult {
    let Some(world) = World::new("tables", None).await? else {
        return Ok(());
    };
    for table in ["approval_requests", "approval_answers", "approval_away"] {
        let info = world.query(&format!("INFO FOR TABLE {table};")).await?;
        let fields = &info[0]["fields"];
        assert!(fields.as_object().is_some_and(|f| !f.is_empty()), "{table}: {info:?}");
    }
    // The state is one of the request states.
    let bad = world
        .db
        .query("CREATE approval_requests SET plugin = 'p', model = 'm', model_table = 't', record = 'r', transition = 'x', requester = 'u', version = 'v', state = 'maybe';")
        .await?
        .check();
    assert!(bad.is_err());
    // Both settings are off unless an organization turns them on.
    let org = aether_core::tenancy::OrgRef { slug: "acme".into(), db_name: "acme".into() };
    for key in ["approval.allow_self", "approval.email"] {
        assert!(!aether_core::scheduler::worker::bool_setting(&world.state, &org, key, false).await);
    }
    let seed: Value = serde_json::from_str(include_str!("../../../../seeds/settings/approval.json"))?;
    let items = &seed["groups"][0]["items"];
    for key in ["approval.allow_self", "approval.email"] {
        let item = items.as_array().into_iter().flatten().find(|item| item["s_key"] == key);
        assert_eq!(item.map(|item| &item["s_value"]), Some(&json!(false)), "{key}");
    }
    Ok(())
}

impl World {
    pub async fn member(&self, user: &str, role: &str) -> TestResult {
        self.db
            .query("IF array::len(SELECT id FROM org_users WHERE core_user_id = $user) = 0 { CREATE org_users SET core_user_id = $user, is_active = true; };")
            .bind(("user", user.to_string()))
            .await?
            .check()?;
        aether_core::roles::grant_by_id(&self.db, user, role).await?;
        Ok(())
    }

    pub async fn as_user(&self, user: &str) -> Res<aether_core::kernel::PluginHostContext> {
        let (_, host) = aether_core::plugin_manager::api::host_for_user(&self.state, "acme", user, "buy", "t", &aether_core::access::audit::new_request_id())
            .await
            .map_err(|error| error.message)?;
        Ok(host)
    }

    /// The kernel's own jobs, which rules do not hold.
    pub async fn system(&self) -> Res<aether_core::kernel::PluginHostContext> {
        let (_, host) = aether_core::plugin_manager::api::host_for_automation(&self.state, "acme", "buy", "t", "r-sys")
            .await
            .map_err(|error| error.message)?;
        Ok(host)
    }

    /// A purchase `user` makes (in `draft`); its id.
    pub async fn purchase(&self, user: &str, amount: i64, manager: &str) -> Res<String> {
        let ctx = self.as_user(user).await?;
        let made = aether_core::kernel::kernel_command(
            &ctx,
            "db::create",
            json!({ "model": "purchase", "data": { "title": "chairs", "amount": amount, "manager": manager,
                "shipping": "12.50", "due": "2027-01-31", "asked": "2026-12-18T09:30:00Z", "urgent": false } }),
        )
        .await?;
        Ok(made["data"]["id"].as_str().ok_or_else(|| format!("no id in {made}"))?.to_string())
    }

    pub async fn update(&self, user: &str, id: &str, data: Value) -> Result<Value, String> {
        let ctx = self.as_user(user).await.map_err(|error| error.to_string())?;
        aether_core::kernel::kernel_command(&ctx, "db::update", json!({ "model": "purchase", "id": id, "data": data }))
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn record(&self, id: &str) -> Res<Value> {
        let ctx = self.system().await?;
        Ok(aether_core::kernel::kernel_command(&ctx, "db::get", json!({ "model": "purchase", "id": id })).await?["data"].clone())
    }

    pub async fn state_of(&self, id: &str) -> Res<String> {
        Ok(self.record(id).await?["state"].as_str().unwrap_or_default().to_string())
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn nobody_can_move_into_an_approval_state_directly() -> TestResult {
    let Some(world) = World::new("direct", Some(SPEC_APPROVAL)).await? else {
        return Ok(());
    };
    world.member("users:ann", "buy.writer").await?;
    world.member("users:bob", "org_admin").await?;
    let id = world.purchase("users:ann", 4000, "users:mia").await?;
    world.update("users:ann", &id, json!({ "state": "submitted" })).await?;
    for user in ["users:ann", "users:bob"] {
        let refused = world.update(user, &id, json!({ "state": "approved" })).await;
        assert!(refused.as_ref().is_err_and(|e| e.contains("approval")), "{user}: {refused:?}");
    }
    let system = world.system().await?;
    let refused = aether_core::kernel::kernel_command(
        &system,
        "db::update",
        json!({ "model": "purchase", "id": id, "data": { "state": "approved" } }),
    )
    .await;
    assert!(refused.is_err(), "the kernel's other jobs too: {refused:?}");
    let created = aether_core::kernel::kernel_command(
        &system,
        "db::create",
        json!({ "model": "purchase", "data": { "title": "x", "state": "approved" } }),
    )
    .await;
    assert!(created.is_err(), "nor can a record start there: {created:?}");
    assert_eq!(world.state_of(&id).await?, "submitted");
    // Writing a record that is already there with its state again is not a move.
    world.update("users:ann", &id, json!({ "title": "desks", "state": "submitted" })).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn transitions_do_not_offer_an_approval_move() -> TestResult {
    let Some(world) = World::new("offer", Some(SPEC_APPROVAL)).await? else {
        return Ok(());
    };
    world.member("users:ann", "buy.writer").await?;
    world.member("users:bob", "org_admin").await?;
    let id = world.purchase("users:ann", 4000, "users:mia").await?;
    world.update("users:ann", &id, json!({ "state": "submitted" })).await?;
    for user in ["users:ann", "users:bob"] {
        let ctx = world.as_user(user).await?;
        let moves = aether_core::kernel::kernel_command(&ctx, "db::transitions", json!({ "model": "purchase", "id": id })).await?;
        let names: Vec<&str> = moves["data"].as_array().into_iter().flatten().filter_map(|m| m["name"].as_str()).collect();
        assert_eq!(names, ["reject"], "{user}: {moves}");
    }
    Ok(())
}

/// A single step the holders of `buy.lead` answer.
const LEADS: &str = r#"{ "approvers": [{ "role": "lead" }] }"#;

impl World {
    /// Ann writes; mia is the manager; leo and kim are members; fay, fin and flo are finance managers.
    async fn staffed(label: &str, approval: &str) -> Res<Option<Self>> {
        let Some(world) = Self::new(label, Some(approval)).await? else {
            return Ok(None);
        };
        for (user, role) in [
            ("users:ann", "buy.writer"),
            ("users:mia", "buy.writer"),
            ("users:leo", "buy.writer"),
            ("users:kim", "buy.writer"),
            ("users:fay", "buy.finance_manager"),
            ("users:fin", "buy.finance_manager"),
            ("users:flo", "buy.finance_manager"),
            ("users:bob", "org_admin"),
        ] {
            world.member(user, role).await?;
        }
        Ok(Some(world))
    }

    async fn settle(&self) -> TestResult {
        while aether_core::automation::drain(&self.state, "acme", 100).await? > 0 {}
        Ok(())
    }

    /// A purchase ann made and submitted, its request opened.
    async fn submitted(&self, amount: i64) -> Res<String> {
        let id = self.purchase("users:ann", amount, "users:mia").await?;
        self.update("users:ann", &id, json!({ "state": "submitted" })).await?;
        self.settle().await?;
        Ok(id)
    }

    async fn command(&self, user: &str, command: &str, payload: Value) -> Result<Value, Refusal> {
        aether_core::approvals::command(&self.state, "acme", user, &format!("approval::{command}"), &payload).await
    }

    /// The newest request of the record, as stored.
    async fn request(&self, record: &str) -> Res<Value> {
        let rows = self
            .query(&format!(
                "SELECT *, <string> record::id(id) AS id, <string> created_at AS created_at, <string> deadline AS deadline \
                 FROM approval_requests WHERE record = '{record}' ORDER BY created_at DESC LIMIT 1;"
            ))
            .await?;
        rows.into_iter().next().ok_or_else(|| "no request".into())
    }

    async fn approve(&self, user: &str, record: &str) -> Result<Value, Refusal> {
        self.answer(user, record, json!({ "decision": "approve" })).await
    }

    async fn answer(&self, user: &str, record: &str, mut payload: Value) -> Result<Value, Refusal> {
        payload["request"] = self.request(record).await.map_err(|error| Refusal::Failed(error.to_string()))?["id"].clone();
        self.command(user, "answer", payload).await
    }

    /// Titles of the notices `user` got, oldest first.
    async fn told(&self, user: &str) -> Res<Vec<String>> {
        let rows = self.query(&format!("SELECT title, audience_actors, created_at FROM notifications WHERE audience_actors CONTAINS '{user}' ORDER BY created_at;")).await?;
        Ok(rows.iter().filter_map(|row| row["title"].as_str().map(str::to_string)).collect())
    }

    async fn setting(&self, key: &str) -> TestResult {
        self.db
            .query("CREATE settings_items SET label = $key, s_key = $key, s_value = true, is_secret = false;")
            .bind(("key", key.to_string()))
            .await?
            .check()?;
        Ok(())
    }

    async fn events(&self, name: &str) -> Res<Vec<Value>> {
        self.query(&format!("SELECT statement, actor_id, date_created FROM data_access WHERE model = 'approval_requests' AND operation = '{name}' ORDER BY date_created;")).await
    }

    /// The lines in the record's thread.
    async fn lines(&self, record: &str) -> Res<Vec<String>> {
        let key = record.split_once(':').map_or(record, |(_, key)| key);
        let rows = self.query(&format!("SELECT body, created_at FROM chatter_messages WHERE record_key = '{key}' AND kind = 'system' ORDER BY created_at;")).await?;
        Ok(rows.iter().filter_map(|row| row["body"].as_str().map(str::to_string)).collect())
    }
}

fn days(count: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now() + chrono::Duration::days(count)
}

macro_rules! world {
    ($label:expr, $approval:expr) => {
        match World::staffed($label, $approval).await? {
            Some(world) => world,
            None => return Ok(()),
        }
    };
}

// --- opening --------------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn submitting_opens_a_request_for_the_manager() -> TestResult {
    let world = world!("open", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    let request = world.request(&id).await?;
    assert_eq!(request["state"], "open", "{request}");
    assert_eq!(request["steps"][0]["name"], "manager");
    assert_eq!(request["approvers"], json!(["users:mia"]));
    assert_eq!(request["requester"], "users:ann");
    assert_eq!(request["barred"], json!(["users:ann"]));
    assert_eq!(world.told("users:mia").await?.len(), 1);
    // Handling the same writes again asks nobody twice.
    world.settle().await?;
    assert_eq!(world.query("SELECT VALUE { id: <string> id } FROM approval_requests;").await?.len(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_step_applies_only_when_its_condition_holds() -> TestResult {
    let world = world!("when", SPEC_APPROVAL);
    for (amount, steps) in [(4000, 1), (9000, 2)] {
        let id = world.submitted(amount).await?;
        let request = world.request(&id).await?;
        assert_eq!(request["steps"].as_array().map(Vec::len), Some(steps), "{amount}: {request}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_step_without_enough_approvers_is_stuck() -> TestResult {
    let world = world!("stuck", r#"{ "approvers": [{ "role": "lead" }], "min": 2 }"#);
    world.member("users:kim", "buy.lead").await?;
    let id = world.submitted(10).await?;
    let request = world.request(&id).await?;
    assert_eq!(request["state"], "stuck", "{request}");
    assert_eq!(world.told("users:ann").await?, ["An approval is stuck"]);
    assert!(matches!(world.approve("users:kim", &id).await, Err(Refusal::Conflict(_))));
    // An administrator fixes the roles and has it looked at again.
    world.member("users:leo", "buy.lead").await?;
    let payload = json!({ "request": request["id"] });
    assert!(matches!(world.command("users:ann", "recheck", payload.clone()).await, Err(Refusal::Denied(_))));
    let after = world.command("users:bob", "recheck", payload).await?;
    assert_eq!(after["state"], "open", "{after}");
    assert_eq!(world.told("users:leo").await?.len(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_requester_creator_and_last_editor_are_never_approvers() -> TestResult {
    let world = world!("barred", LEADS);
    for user in ["users:ann", "users:leo", "users:mia", "users:kim"] {
        world.member(user, "buy.lead").await?;
    }
    let id = world.purchase("users:ann", 10, "").await?;
    world.update("users:leo", &id, json!({ "title": "desks" })).await?;
    world.update("users:mia", &id, json!({ "state": "submitted" })).await?;
    world.settle().await?;
    let request = world.request(&id).await?;
    assert_eq!(request["approvers"], json!(["users:kim"]), "{request}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_removed_approval_withdraws_open_requests() -> TestResult {
    let world = world!("removed", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    world.reinstall(None, "0.2.0").await?;
    aether_core::approvals::sweep(&world.state, "acme", chrono::Utc::now()).await?;
    let request = world.request(&id).await?;
    assert_eq!((&request["state"], &request["reason"]), (&json!("withdrawn"), &json!("the approval was removed")), "{request}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn writes_to_models_without_automations_or_approvals_add_no_outbox_rows() -> TestResult {
    for (label, approval, rows) in [("plain", None, 0), ("asks", Some(SPEC_APPROVAL), 1)] {
        let Some(world) = World::new(label, approval).await? else {
            return Ok(());
        };
        world.member("users:ann", "buy.writer").await?;
        world.purchase("users:ann", 10, "").await?;
        assert_eq!(world.query("SELECT op FROM automation_outbox;").await?.len(), rows, "{label}");
    }
    Ok(())
}

// --- answering ------------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_manager_approves_and_the_purchase_moves() -> TestResult {
    let world = world!("approve", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    let reply = world.approve("users:mia", &id).await?;
    assert_eq!(reply["state"], "approved", "{reply}");
    assert_eq!(world.state_of(&id).await?, "approved");
    assert_eq!(world.told("users:ann").await?, ["Your request was approved"]);
    let lines = world.lines(&id).await?;
    assert!(lines.iter().any(|line| line.contains("approved the step \"manager\"")), "{lines:?}");
    assert_eq!(world.events("request").await?.len(), 1);
    let answered = world.events("approve").await?;
    assert_eq!(answered[0]["actor_id"], "users:mia", "{answered:?}");
    // The kernel's own move is not a change of the record that asks again.
    world.settle().await?;
    assert_eq!(world.request(&id).await?["state"], "approved");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn above_the_limit_finance_must_approve_too_two_of_three() -> TestResult {
    let world = world!("quorum", SPEC_APPROVAL);
    let id = world.submitted(9000).await?;
    assert!(matches!(world.approve("users:fay", &id).await, Err(Refusal::Denied(_))), "not her step yet");
    world.approve("users:mia", &id).await?;
    let request = world.request(&id).await?;
    assert_eq!((&request["step"], &request["approvers"]), (&json!(1), &json!(["users:fay", "users:fin", "users:flo"])));
    for user in ["users:fay", "users:fin", "users:flo"] {
        assert_eq!(world.told(user).await?.len(), 1, "{user}");
    }
    world.approve("users:fay", &id).await?;
    assert_eq!(world.state_of(&id).await?, "submitted");
    assert!(matches!(world.approve("users:fay", &id).await, Err(Refusal::Conflict(_))), "once each");
    world.approve("users:flo", &id).await?;
    assert_eq!(world.state_of(&id).await?, "approved");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn one_rejection_ends_the_request_and_makes_on_reject() -> TestResult {
    let world = world!("reject", SPEC_APPROVAL);
    let id = world.submitted(9000).await?;
    world.approve("users:mia", &id).await?;
    assert!(matches!(world.answer("users:fay", &id, json!({ "decision": "reject" })).await, Err(Refusal::Invalid(_))));
    world.answer("users:fay", &id, json!({ "decision": "reject", "reason": "too dear" })).await?;
    let request = world.request(&id).await?;
    assert_eq!((&request["state"], &request["reason"]), (&json!("rejected"), &json!("too dear")));
    assert_eq!(world.state_of(&id).await?, "rejected");
    assert_eq!(world.told("users:ann").await?, ["Your request was rejected"]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn an_approver_cannot_answer_twice_or_in_two_steps() -> TestResult {
    let world = world!("twice", SPEC_APPROVAL);
    world.member("users:mia", "buy.finance_manager").await?;
    let id = world.submitted(9000).await?;
    world.approve("users:mia", &id).await?;
    assert_eq!(world.request(&id).await?["approvers"], json!(["users:fay", "users:fin", "users:flo"]));
    assert!(matches!(world.approve("users:mia", &id).await, Err(Refusal::Conflict(_))));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn an_administrator_cannot_answer_but_can_withdraw() -> TestResult {
    let world = world!("admin", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    assert!(matches!(world.approve("users:bob", &id).await, Err(Refusal::Denied(_))));
    let payload = json!({ "request": world.request(&id).await?["id"] });
    assert!(matches!(world.command("users:leo", "withdraw", payload.clone()).await, Err(Refusal::Denied(_))));
    assert_eq!(world.command("users:bob", "withdraw", payload.clone()).await?["state"], "withdrawn");
    assert!(matches!(world.command("users:bob", "withdraw", payload).await, Err(Refusal::Conflict(_))));
    assert_eq!(world.state_of(&id).await?, "submitted");
    // It can be asked for again, by someone who could have submitted it.
    let seen = world.command("users:ann", "of", json!({ "plugin": "buy", "model": "purchase", "id": id })).await?;
    assert_eq!(seen["askable"][0]["name"], "approve", "{seen}");
    let again = json!({ "plugin": "buy", "model": "purchase", "id": id, "transition": "approve" });
    assert_eq!(world.command("users:ann", "request", again.clone()).await?["state"], "open");
    assert!(world.command("users:ann", "request", again).await.is_err(), "one at a time");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn allow_self_lets_the_requester_approve_and_flags_it() -> TestResult {
    let world = world!("self", LEADS);
    world.member("users:ann", "buy.lead").await?;
    let id = world.submitted(10).await?;
    assert_eq!(world.request(&id).await?["state"], "stuck", "off: she is nobody's approver here");
    world.setting("approval.allow_self").await?;
    world.command("users:bob", "recheck", json!({ "request": world.request(&id).await?["id"] })).await?;
    let reply = world.approve("users:ann", &id).await?;
    assert_eq!(reply["steps"][0]["answers"][0]["self_approved"], true, "{reply}");
    let audit = world.events("approve").await?;
    assert!(audit[0]["statement"].as_str().is_some_and(|text| text.contains("\"self_approved\":true")), "{audit:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn two_last_approvals_at_once_make_one_move() -> TestResult {
    let world = world!("race", SPEC_APPROVAL);
    let id = world.submitted(9000).await?;
    world.approve("users:mia", &id).await?;
    world.approve("users:fay", &id).await?;
    let (a, b) = tokio::join!(world.approve("users:fin", &id), world.approve("users:flo", &id));
    assert!(a.is_ok() != b.is_ok(), "{a:?} {b:?}");
    assert!(matches!(a.and(b), Err(Refusal::Conflict(_))));
    let moves = world.query("SELECT op FROM automation_outbox WHERE actor = 'approval';").await?;
    assert_eq!(moves.len(), 1);
    assert_eq!(world.state_of(&id).await?, "approved");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn two_first_approvals_at_once_both_count() -> TestResult {
    let world = world!("both", SPEC_APPROVAL);
    let id = world.submitted(9000).await?;
    world.approve("users:mia", &id).await?;
    let (a, b) = tokio::join!(world.approve("users:fin", &id), world.approve("users:flo", &id));
    assert!(a.is_ok() && b.is_ok(), "{a:?} {b:?}");
    assert_eq!(world.state_of(&id).await?, "approved");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn an_edit_between_the_last_answer_and_the_move_is_not_approved() -> TestResult {
    let world = world!("slip", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    // The amount is raised at the very moment the answer is written, after the version was checked.
    world
        .query(&format!(
            "DEFINE EVENT slip ON TABLE approval_answers WHEN $event = 'CREATE' THEN {{ UPDATE type::record('{id}') SET fld_a1b2c3d4f2 = 9000 }};"
        ))
        .await?;
    world.approve("users:mia", &id).await?;
    assert_eq!(world.record(&id).await?["amount"], 9000);
    assert_eq!(world.state_of(&id).await?, "submitted");
    let request = world.request(&id).await?;
    assert_eq!(request["state"], "failed", "{request}");
    assert!(request["reason"].as_str().is_some_and(|reason| reason.contains("changed")), "{request}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn an_approver_who_lost_the_role_is_refused() -> TestResult {
    let world = world!("lost", LEADS);
    world.member("users:kim", "buy.lead").await?;
    let id = world.submitted(10).await?;
    world.query("UPDATE org_user_roles SET deleted_at = time::now() WHERE org_user.core_user_id = 'users:kim' AND role.name = 'buy.lead' RETURN NONE;").await?;
    assert!(matches!(world.approve("users:kim", &id).await, Err(Refusal::Denied(_))));
    assert_eq!(world.state_of(&id).await?, "submitted");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn delegating_one_request_hands_over_the_place() -> TestResult {
    let world = world!("hand", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    let request = world.request(&id).await?["id"].clone();
    for (to, why) in [("users:ann", "she asked for it"), ("users:mia", "herself"), ("users:nobody", "not a member")] {
        let refused = world.command("users:mia", "delegate", json!({ "request": request, "to": to })).await;
        assert!(matches!(refused, Err(Refusal::Invalid(_))), "{why}: {refused:?}");
    }
    world.command("users:mia", "delegate", json!({ "request": request, "to": "users:leo" })).await?;
    assert_eq!(world.told("users:leo").await?.len(), 1);
    let back = world.command("users:leo", "delegate", json!({ "request": request, "to": "users:mia" })).await;
    assert!(matches!(back, Err(Refusal::Invalid(_))), "a circle: {back:?}");
    assert!(matches!(world.approve("users:mia", &id).await, Err(Refusal::Denied(_))));
    let reply = world.approve("users:leo", &id).await?;
    assert_eq!(reply["steps"][0]["answers"][0]["delegated_from"]["id"], "users:mia", "{reply}");
    assert_eq!(world.state_of(&id).await?, "approved");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn pending_lists_what_waits_on_me() -> TestResult {
    let world = world!("pending", SPEC_APPROVAL);
    world.submitted(4000).await?;
    let waits = world.command("users:mia", "pending", json!({})).await?;
    assert_eq!(waits["requests"][0]["title"], "chairs", "{waits}");
    assert_eq!(waits["requests"][0]["label"], "approve");
    let key = waits["requests"][0]["record"].as_str().and_then(|record| record.split(':').nth(1)).unwrap_or_default();
    assert_eq!(waits["requests"][0]["link"], format!("/purchases/{key}"));
    assert_eq!(waits["requests"][0]["can"], json!({ "answer": true, "delegate": true, "withdraw": false, "recheck": false }));
    assert_eq!(world.command("users:ann", "pending", json!({})).await?["requests"], json!([]));
    let asked = world.command("users:ann", "pending", json!({ "mine": true })).await?;
    assert_eq!(asked["requests"][0]["can"]["withdraw"], true, "{asked}");
    assert_eq!(world.command("users:mia", "pending", json!({ "count": true })).await?, json!({ "count": 1 }));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn approval_email_goes_only_when_turned_on() -> TestResult {
    let world = world!("mail", SPEC_APPROVAL);
    world
        .db
        .query(
            "CREATE settings_items SET label = 'p', s_key = 'communications.email.provider', s_value = 'resend', is_secret = false;\
             CREATE settings_items SET label = 'k', s_key = 'bridge.resend.api_key', s_value = 'test-key', is_secret = false;",
        )
        .await?
        .check()?;
    world.state.core().await?.query("UPSERT users:mia SET username = 'mia', email = 'mia@example.com';").await?.check()?;
    world.submitted(4000).await?;
    let emails = "SELECT payload FROM jobs WHERE queue = 'email';";
    assert!(world.query(emails).await?.is_empty());
    world.setting("approval.email").await?;
    world.submitted(4000).await?;
    let sent = world.query(emails).await?;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["payload"]["to"], "mia@example.com");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_plugin_answers_only_with_the_capability() -> TestResult {
    let world = world!("cap", SPEC_APPROVAL);
    let ctx = world.as_user("users:mia").await?;
    let refused = aether_core::kernel::kernel_command(&ctx, "approval::pending", json!({})).await;
    assert!(refused.as_ref().is_err_and(|error| error.to_string().contains("approval::answer")), "{refused:?}");
    Ok(())
}

// --- changes --------------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_change_voids_the_answers_and_asks_again() -> TestResult {
    let world = world!("void", SPEC_APPROVAL);
    let id = world.submitted(9000).await?;
    let before = world.request(&id).await?;
    world.approve("users:mia", &id).await?;
    world.update("users:leo", &id, json!({ "amount": 9500 })).await?;
    // Before the request has heard of it, nobody can answer for what they did not see.
    assert!(matches!(world.approve("users:fay", &id).await, Err(Refusal::Conflict(_))));
    world.settle().await?;
    let after = world.request(&id).await?;
    assert_eq!((&after["state"], &after["step"], &after["approvers"]), (&json!("open"), &json!(0), &json!(["users:mia"])));
    assert_ne!(after["version"], before["version"]);
    assert_eq!(after["barred"], json!(["users:ann", "users:leo"]));
    assert_eq!(world.query("SELECT void FROM approval_answers;").await?, [json!({ "void": true })]);
    assert!(world.told("users:mia").await?.iter().any(|title| title.contains("changed")));
    let lines = world.lines(&id).await?;
    assert!(lines.iter().any(|line| line.contains("(amount)")), "{lines:?}");
    // An answer for what it was is refused; for what it is, taken.
    let old = world.answer("users:mia", &id, json!({ "decision": "approve", "version": before["version"] })).await;
    assert!(matches!(old, Err(Refusal::Conflict(_))), "{old:?}");
    world.answer("users:mia", &id, json!({ "decision": "approve", "version": after["version"] })).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn writing_the_same_values_voids_nothing() -> TestResult {
    let world = world!("same", SPEC_APPROVAL);
    let id = world.submitted(9000).await?;
    world.approve("users:mia", &id).await?;
    world.update("users:ann", &id, json!({ "amount": 9000, "title": "chairs", "state": "submitted" })).await?;
    world.settle().await?;
    assert_eq!(world.request(&id).await?["step"], 1);
    assert_eq!(world.query("SELECT void FROM approval_answers;").await?, [json!({ "void": false })]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn moving_out_by_another_transition_withdraws() -> TestResult {
    let world = world!("out", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    world.update("users:ann", &id, json!({ "state": "rejected" })).await?;
    world.settle().await?;
    assert_eq!(world.request(&id).await?["state"], "withdrawn");
    assert!(world.told("users:mia").await?.contains(&"An approval request was withdrawn".to_string()));
    Ok(())
}

// --- away -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn away_sends_new_and_waiting_approvals_to_the_delegate() -> TestResult {
    let world = world!("away", SPEC_APPROVAL);
    let waiting = world.submitted(4000).await?;
    world.command("users:mia", "away", json!({ "to": "users:leo", "until": days(1).to_rfc3339() })).await?;
    assert_eq!(world.request(&waiting).await?["approvers"], json!(["users:leo"]));
    assert_eq!(world.told("users:leo").await?.len(), 1);
    let new = world.submitted(4000).await?;
    assert_eq!(world.request(&new).await?["approvers"], json!(["users:leo"]));
    // Back early: what nobody answered is hers again.
    world.command("users:mia", "back", json!({})).await?;
    assert_eq!(world.request(&new).await?["approvers"], json!(["users:mia"]));
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn away_follows_a_chain_and_refuses_a_circle() -> TestResult {
    let world = world!("chain", SPEC_APPROVAL);
    let until = days(1).to_rfc3339();
    world.command("users:mia", "away", json!({ "to": "users:leo", "until": until })).await?;
    world.command("users:leo", "away", json!({ "to": "users:kim", "until": until })).await?;
    let circle = world.command("users:kim", "away", json!({ "to": "users:mia", "until": until })).await;
    assert!(matches!(circle, Err(Refusal::Invalid(_))), "{circle:?}");
    let id = world.submitted(4000).await?;
    assert_eq!(world.request(&id).await?["approvers"], json!(["users:kim"]));
    let past = world.command("users:kim", "away", json!({ "to": "users:fay", "until": days(-1).to_rfc3339() })).await;
    assert!(matches!(past, Err(Refusal::Invalid(_))), "{past:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn away_ends_on_its_own() -> TestResult {
    let world = world!("ends", SPEC_APPROVAL);
    world.command("users:mia", "away", json!({ "to": "users:leo", "until": days(1).to_rfc3339() })).await?;
    let id = world.submitted(4000).await?;
    world.query("UPDATE approval_away SET until = time::now() - 1s RETURN NONE;").await?;
    aether_core::approvals::sweep(&world.state, "acme", chrono::Utc::now()).await?;
    assert_eq!(world.request(&id).await?["approvers"], json!(["users:mia"]));
    world.approve("users:mia", &id).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_barred_delegate_is_skipped() -> TestResult {
    let world = world!("skip", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    world.command("users:mia", "away", json!({ "to": "users:ann", "until": days(1).to_rfc3339() })).await?;
    let request = world.request(&id).await?;
    assert_eq!((&request["state"], &request["approvers"]), (&json!("stuck"), &json!([])), "{request}");
    world.command("users:mia", "back", json!({})).await?;
    assert_eq!(world.request(&id).await?["state"], "open");
    Ok(())
}

/// The requester is an approver too, and away: the person they picked may not approve in a place they cannot use.
#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_requester_does_not_pick_who_approves_for_them() -> TestResult {
    let world = world!("picks", LEADS);
    world.member("users:ann", "buy.lead").await?;
    world.command("users:ann", "away", json!({ "to": "users:leo", "until": days(1).to_rfc3339() })).await?;
    let id = world.submitted(10).await?;
    let request = world.request(&id).await?;
    assert_eq!((&request["state"], &request["approvers"]), (&json!("stuck"), &json!([])), "{request}");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_place_is_used_once_by_the_delegate_or_the_person() -> TestResult {
    let world = world!("once", r#"{ "approvers": [{ "role": "lead" }], "min": 2 }"#);
    world.member("users:mia", "buy.lead").await?;
    world.member("users:kim", "buy.lead").await?;
    world.command("users:mia", "away", json!({ "to": "users:leo", "until": days(1).to_rfc3339() })).await?;
    let id = world.submitted(10).await?;
    world.approve("users:leo", &id).await?;
    world.command("users:mia", "back", json!({})).await?;
    assert!(world.approve("users:mia", &id).await.is_err(), "leo answered for her");
    assert_eq!(world.state_of(&id).await?, "submitted");
    world.approve("users:kim", &id).await?;
    assert_eq!(world.state_of(&id).await?, "approved");
    Ok(())
}

// --- deadlines ------------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_late_step_reminds_once_per_period() -> TestResult {
    let world = world!("remind", r#"{ "approvers": [{ "field": "manager" }], "timeout": "2d" }"#);
    world.submitted(10).await?;
    for (day, told) in [(1, 1), (3, 2), (4, 2), (5, 3)] {
        aether_core::approvals::sweep(&world.state, "acme", days(day)).await?;
        assert_eq!(world.told("users:mia").await?.len(), told, "day {day}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_late_step_escalates_to_the_listed_approvers() -> TestResult {
    let world = world!("late", SPEC_APPROVAL);
    world.member("users:kim", "buy.finance_director").await?;
    let id = world.submitted(4000).await?;
    assert_eq!(aether_core::approvals::sweep(&world.state, "acme", days(4)).await?, 1);
    assert_eq!(world.request(&id).await?["approvers"], json!(["users:kim", "users:mia"]));
    assert_eq!(world.told("users:kim").await?.len(), 1);
    assert_eq!(aether_core::approvals::sweep(&world.state, "acme", days(5)).await?, 0, "the deadline starts over");
    world.approve("users:kim", &id).await?;
    assert_eq!(world.state_of(&id).await?, "approved");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_late_step_rejects_when_told_to_and_two_sweeps_act_once() -> TestResult {
    let world = world!("lapse", r#"{ "approvers": [{ "field": "manager" }], "timeout": "2d", "on_timeout": "reject", "on_reject": "reject" }"#);
    let id = world.submitted(10).await?;
    let now = days(3);
    let (a, b) = tokio::join!(
        aether_core::approvals::sweep(&world.state, "acme", now),
        aether_core::approvals::sweep(&world.state, "acme", now)
    );
    assert_eq!(a? + b?, 1);
    let request = world.request(&id).await?;
    assert_eq!((&request["state"], &request["reason"]), (&json!("rejected"), &json!("the deadline passed")));
    assert_eq!(world.state_of(&id).await?, "rejected");
    assert_eq!(world.told("users:ann").await?, ["Your request was rejected"]);
    Ok(())
}

// --- the web app ----------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_web_routes_answer_for_the_signed_in_person() -> TestResult {
    use aether_core::access::identity::SESSION_COOKIE;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    let world = world!("web", SPEC_APPROVAL);
    let id = world.submitted(4000).await?;
    let core = world.state.core().await?;
    core.query(
        "UPSERT users:mia SET username = 'mia', is_active = true; \
         CREATE organization_users SET organization_id = 'organizations:acme', user_id = 'users:mia';",
    )
    .await?
    .check()?;
    let user = surrealdb::types::RecordId::new("users", "mia");
    let session = aether_orm::create_session(&core, user, "local", Some("acme".into()), 1, false).await?.raw_token;
    let call = async |method: &str, path: &str, body: Value, signed: bool| -> Res<(StatusCode, Value)> {
        let mut request = Request::builder().method(method).uri(path).header(header::CONTENT_TYPE, "application/json");
        if signed {
            request = request.header(header::COOKIE, format!("{SESSION_COOKIE}={session}"));
        }
        let app = aether_core::approvals::api::routes().with_state(world.state.clone());
        let response = app.oneshot(request.body(axum::body::Body::from(body.to_string()))?).await?;
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024).await?;
        Ok((status, serde_json::from_slice(&bytes).unwrap_or_default()))
    };
    let (status, body) = call("GET", "/api/ui/approvals/count", json!({}), false).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(call("GET", "/api/ui/approvals/count", json!({}), true).await?, (StatusCode::OK, json!({ "count": 1 })));
    let path = format!("/api/ui/approvals/{}/answer", world.request(&id).await?["id"].as_str().unwrap_or_default());
    let approve = json!({ "decision": "approve" });
    let (status, body) = call("POST", &path, approve.clone(), true).await?;
    assert_eq!((status, &body["state"]), (StatusCode::OK, &json!("approved")), "{body}");
    assert_eq!(call("POST", &path, approve, true).await?.0, StatusCode::CONFLICT);
    let (status, body) = call("GET", &format!("/api/ui/approvals/record?plugin=buy&model=purchase&id={id}"), json!({}), true).await?;
    assert_eq!((status, &body["requests"][0]["steps"][0]["answers"][0]["person"]["id"]), (StatusCode::OK, &json!("users:mia")), "{body}");
    let away = call("POST", "/api/ui/approvals/away", json!({}), true).await?;
    assert_eq!(away.0, StatusCode::UNPROCESSABLE_ENTITY, "{away:?}");
    Ok(())
}
