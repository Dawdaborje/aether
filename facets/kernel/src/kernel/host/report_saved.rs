//! Saved reports: `report::save`, `delete`, `list` (capability `report::save`) and `report::run`,
//! `snapshot`, `snapshots` (`report::query`). See docs/architecture/views_reports.md.
//!
//! A saved report is only the query. `run` reads through `report::query` as the caller, so a shared
//! report shows each person only what they may see. A snapshot holds figures, so it is shown only to
//! the person who took it; one taken by a system job is shown to people who hold `ui.customize`.
//! Sharing a report, and changing someone else's shared one, needs `ui.customize`.

use aether_report::ReportQuery;
use serde_json::{Value as JsonValue, json};

use crate::access::audit::Actor;
use crate::roles::permission::UI_CUSTOMIZE;

use super::context::PluginHostContext;
use super::db::require_model;
use super::error::HostError;
use super::guard;
use super::report::{read_setting, report_query};

const MAX_TITLE: usize = 120;
const MAX_QUERY_BYTES: usize = 16 * 1024;
const DEFAULT_PER_USER: i64 = 100;
const DEFAULT_KEEP_DAYS: i64 = 365;
const VIEWS: [&str; 3] = ["table", "pivot", "graph"];

const SELECT: &str = "SELECT <string> id AS id, plugin, owner, title, query, view, visibility, pinned, \
     <string> date_updated AS date_updated FROM saved_reports";

pub(super) struct Caller {
    pub(super) name: String,
    pub(super) system: bool,
}

pub(super) fn caller(ctx: &PluginHostContext) -> Result<Caller, HostError> {
    match &ctx.audit.actor {
        Actor::User(user) => Ok(Caller { name: user.clone(), system: false }),
        Actor::System(name) => Ok(Caller { name: name.clone(), system: true }),
        _ => Err(HostError::Denied("saved reports are for a signed-in person or the system".into())),
    }
}

/// Whether the person this call acts for may share reports. The system may.
async fn may_share(ctx: &PluginHostContext, caller: &Caller) -> Result<bool, HostError> {
    if caller.system {
        return Ok(true);
    }
    let Some(databases) = ctx.services.as_ref().and_then(|s| s.databases.clone()) else {
        return Ok(false);
    };
    crate::org_admin::has_permission(&databases, &ctx.database, &caller.name, UI_CUSTOMIZE)
        .await
        .map_err(|error| HostError::Message(format!("permission check: {error}")))
}

pub(super) fn text<'a>(payload: &'a JsonValue, key: &str) -> Result<&'a str, HostError> {
    payload
        .get(key)
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| HostError::InvalidPayload(format!("`{key}` is required")))
}

/// The record key of `saved_reports:<key>`, or of the key itself.
pub(super) fn key(raw: &str) -> String {
    raw.strip_prefix("saved_reports:")
        .unwrap_or(raw)
        .trim_start_matches(['⟨', '`'])
        .trim_end_matches(['⟩', '`'])
        .to_string()
}

fn check_visibility(visibility: &str) -> Result<(), HostError> {
    let role = |name: &str| {
        !name.is_empty()
            && name.len() <= 64
            && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    };
    if matches!(visibility, "private" | "org") || visibility.strip_prefix("role:").is_some_and(role) {
        return Ok(());
    }
    Err(HostError::InvalidPayload("`visibility` is \"private\", \"org\" or \"role:<role>\"".into()))
}

/// Whether `caller` sees a report: theirs, shared with everyone, or shared with a role they hold.
fn visible(row: &JsonValue, caller: &Caller, roles: &[String]) -> bool {
    if caller.system || row["owner"].as_str() == Some(caller.name.as_str()) {
        return true;
    }
    match row["visibility"].as_str() {
        Some("org") => true,
        Some(other) => other
            .strip_prefix("role:")
            .is_some_and(|role| roles.iter().any(|held| held == role)),
        None => false,
    }
}

pub(super) async fn rows(ctx: &PluginHostContext, sql: String, binds: Vec<(&'static str, JsonValue)>) -> Result<Vec<JsonValue>, HostError> {
    let mut query = ctx.db.query(sql);
    for bind in binds {
        query = query.bind(bind);
    }
    let mut response = query.await.and_then(|r| r.check()).map_err(HostError::Db)?;
    response.take(0).map_err(HostError::Db)
}

/// The report `id` of this plugin, when the caller may see it.
pub(super) async fn load(ctx: &PluginHostContext, caller: &Caller, id: &str) -> Result<JsonValue, HostError> {
    let found = rows(
        ctx,
        format!("{SELECT} WHERE id = type::record('saved_reports', $id) AND plugin = $plugin;"),
        vec![("id", json!(key(id))), ("plugin", json!(ctx.plugin_name))],
    )
    .await?;
    let held = guard::roles(ctx).await?;
    found
        .into_iter()
        .next()
        .filter(|row| visible(row, caller, held))
        // Not found and not allowed answer the same, so ids cannot be probed.
        .ok_or_else(|| HostError::Refused("no such report".into()))
}

/// The report, when the caller may change it.
async fn editable(ctx: &PluginHostContext, caller: &Caller, id: &str) -> Result<JsonValue, HostError> {
    let row = load(ctx, caller, id).await?;
    let mine = row["owner"].as_str() == Some(caller.name.as_str());
    let private = row["visibility"].as_str() == Some("private");
    if caller.system || (mine && private) || may_share(ctx, caller).await? {
        return Ok(row);
    }
    Err(HostError::Denied("changing a shared report needs the ui.customize permission".into()))
}

async fn number_setting(ctx: &PluginHostContext, name: &str, fallback: i64) -> i64 {
    let mut value = read_setting(&ctx.db, "settings_items", name).await;
    if value.is_none()
        && let Some(core) = ctx.services.as_ref().and_then(|s| s.core.as_ref())
    {
        value = read_setting(core, "gl_settings_items", name).await;
    }
    value
        .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
        .filter(|n| *n > 0)
        .unwrap_or(fallback)
}

/// The reports of this plugin the caller may see, newest first.
pub(super) async fn visible_reports(ctx: &PluginHostContext, caller: &Caller) -> Result<Vec<JsonValue>, HostError> {
    let found = rows(
        ctx,
        format!("{SELECT} WHERE plugin = $plugin ORDER BY date_updated DESC;"),
        vec![("plugin", json!(ctx.plugin_name))],
    )
    .await?;
    let held = guard::roles(ctx).await?;
    Ok(found.into_iter().filter(|row| visible(row, caller, held)).collect())
}

/// `{ id?, title, query, view?, visibility?, pinned? }` → `{ id }`. `query` is a `report::query` payload.
pub async fn save(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::save")?;
    let caller = caller(ctx)?;
    let title = text(payload, "title")?;
    if title.chars().count() > MAX_TITLE {
        return Err(HostError::InvalidPayload(format!("`title` is at most {MAX_TITLE} characters")));
    }
    let query = payload
        .get("query")
        .filter(|q| q.is_object())
        .ok_or_else(|| HostError::InvalidPayload("`query` is required: a report::query payload".into()))?;
    if query.to_string().len() > MAX_QUERY_BYTES {
        return Err(HostError::InvalidPayload("`query` is too large".into()));
    }
    let parsed = ReportQuery::parse(query).map_err(|e| HostError::InvalidPayload(e.to_string()))?;
    require_model(ctx, &parsed.model, false)?;
    let view = payload.get("view").and_then(JsonValue::as_str).unwrap_or("table");
    if !VIEWS.contains(&view) {
        return Err(HostError::InvalidPayload("`view` is \"table\", \"pivot\" or \"graph\"".into()));
    }
    let visibility = payload.get("visibility").and_then(JsonValue::as_str).unwrap_or("private");
    check_visibility(visibility)?;
    if visibility != "private" && !may_share(ctx, &caller).await? {
        return Err(HostError::Denied("sharing a report needs the ui.customize permission".into()));
    }
    let mut binds = vec![
        ("title", json!(title)),
        ("query", query.clone()),
        ("view", json!(view)),
        ("visibility", json!(visibility)),
        ("pinned", json!(payload.get("pinned").and_then(JsonValue::as_bool).unwrap_or(false))),
    ];
    let sql = match payload.get("id").and_then(JsonValue::as_str) {
        Some(id) => {
            editable(ctx, &caller, id).await?;
            binds.push(("id", json!(key(id))));
            "LET $id = type::record('saved_reports', $id); \
             UPDATE $id SET title = $title, query = $query, view = $view, visibility = $visibility, pinned = $pinned; \
             SELECT <string> id AS id FROM $id;"
        }
        None => {
            let max = number_setting(ctx, "report.max_saved_per_user", DEFAULT_PER_USER).await;
            let owned = rows(
                ctx,
                "SELECT count() AS n FROM saved_reports WHERE owner = $owner GROUP ALL;".into(),
                vec![("owner", json!(caller.name))],
            )
            .await?;
            if owned.first().and_then(|r| r["n"].as_i64()).unwrap_or(0) >= max {
                return Err(HostError::Refused(format!("you already keep {max} reports; delete one first")));
            }
            binds.push(("plugin", json!(ctx.plugin_name)));
            binds.push(("owner", json!(caller.name)));
            "LET $made = (CREATE saved_reports SET plugin = $plugin, owner = $owner, title = $title, \
             query = $query, view = $view, visibility = $visibility, pinned = $pinned); \
             SELECT <string> id AS id FROM $made;"
        }
    };
    // The answer of the last statement: LET and UPDATE come first.
    let mut query = ctx.db.query(sql);
    for bind in binds {
        query = query.bind(bind);
    }
    let mut response = query.await.and_then(|r| r.check()).map_err(HostError::Db)?;
    let last = response.num_statements().saturating_sub(1);
    let made: Vec<JsonValue> = response.take(last).map_err(HostError::Db)?;
    let id = made.first().and_then(|r| r["id"].as_str()).map(key);
    Ok(json!({ "ok": true, "data": { "id": id } }))
}

/// `{}` → `{ reports }`: the ones the caller may see, newest first.
pub async fn list(ctx: &PluginHostContext, _payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::save")?;
    let caller = caller(ctx)?;
    let found = visible_reports(ctx, &caller).await?;
    let mail = rows(
        ctx,
        "SELECT report, every FROM report_mail WHERE user = $user;".into(),
        vec![("user", json!(caller.name))],
    )
    .await?;
    let can_share = may_share(ctx, &caller).await?;
    let reports: Vec<JsonValue> = found
        .into_iter()
        .map(|mut row| {
            let mine = row["owner"].as_str() == Some(caller.name.as_str());
            row["id"] = json!(key(row["id"].as_str().unwrap_or_default()));
            row["mine"] = json!(mine);
            row["every"] = mail
                .iter()
                .find(|m| m["report"] == row["id"])
                .map_or_else(|| json!("never"), |m| m["every"].clone());
            row["can_edit"] = json!(can_share || mine && row["visibility"] == "private");
            row
        })
        .collect();
    Ok(json!({ "ok": true, "data": { "reports": reports, "can_share": can_share } }))
}

/// The stored report `saved`, when this caller may see it.
pub async fn stored(ctx: &PluginHostContext, saved: &str) -> Result<JsonValue, HostError> {
    let caller = caller(ctx)?;
    load(ctx, &caller, saved).await
}

/// `{ id }`.
pub async fn delete(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::save")?;
    let caller = caller(ctx)?;
    let id = text(payload, "id")?;
    editable(ctx, &caller, id).await?;
    rows(
        ctx,
        "DELETE report_snapshots WHERE report = $id; DELETE report_mail WHERE report = $id; \
         DELETE type::record('saved_reports', $id);".into(),
        vec![("id", json!(key(id)))],
    )
    .await?;
    Ok(json!({ "ok": true, "data": { "deleted": true } }))
}

/// `{ saved }` → what `report::query` answers for the stored query, run as the caller.
pub async fn run(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::query")?;
    let caller = caller(ctx)?;
    let report = load(ctx, &caller, text(payload, "saved")?).await?;
    report_query(ctx, &report["query"]).await
}

/// `{ saved }` → `{ id }`: keep what the report says now.
pub async fn snapshot(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::query")?;
    let caller = caller(ctx)?;
    let saved = text(payload, "saved")?;
    let report = load(ctx, &caller, saved).await?;
    let mut query = report["query"].clone();
    query["preview"] = json!(false);
    let answer = report_query(ctx, &query).await?;
    let keep = number_setting(ctx, "report.snapshot_keep_days", DEFAULT_KEEP_DAYS).await;
    let made = rows(
        ctx,
        "CREATE report_snapshots SET report = $report, taken_by = $by, system = $system, rows = $rows, \
         total = $total RETURN <string> id AS id;"
            .into(),
        vec![
            ("report", json!(key(saved))),
            ("by", json!(caller.name)),
            ("system", json!(caller.system)),
            ("rows", answer["data"]["rows"].clone()),
            ("total", answer["data"]["total"].clone()),
        ],
    )
    .await?;
    rows(
        ctx,
        "DELETE report_snapshots WHERE taken_at < time::now() - duration::from_days($days);".into(),
        vec![("days", json!(keep))],
    )
    .await?;
    let id = made.first().and_then(|r| r["id"].as_str()).map(str::to_string);
    Ok(json!({ "ok": true, "data": { "id": id } }))
}

/// `{ saved }` → `{ snapshots: [{ id, taken_at, rows, total }] }`, newest first (at most 50).
pub async fn snapshots(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::query")?;
    let caller = caller(ctx)?;
    let saved = text(payload, "saved")?;
    load(ctx, &caller, saved).await?;
    let admin = may_share(ctx, &caller).await?;
    let found = rows(
        ctx,
        "SELECT <string> id AS id, taken_at, rows, total, system FROM report_snapshots \
         WHERE report = $report AND (taken_by = $by OR ($admin AND system) OR $all) \
         ORDER BY taken_at DESC LIMIT 50;"
            .into(),
        vec![
            ("report", json!(key(saved))),
            ("by", json!(caller.name)),
            ("admin", json!(admin)),
            ("all", json!(caller.system)),
        ],
    )
    .await?;
    Ok(json!({ "ok": true, "data": { "snapshots": found } }))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::dummy_ctx;
    use super::*;

    fn person(name: &str) -> Caller {
        Caller { name: name.into(), system: false }
    }

    #[test]
    fn a_report_is_seen_by_its_owner_and_those_it_is_shared_with() {
        let ann = person("user:ann");
        let roles = vec!["sales.lead".to_string()];
        let row = |visibility: &str| json!({ "owner": "user:bo", "visibility": visibility });
        assert!(!visible(&row("private"), &ann, &roles));
        assert!(visible(&row("org"), &ann, &roles));
        assert!(visible(&row("role:sales.lead"), &ann, &roles));
        assert!(!visible(&row("role:hr.lead"), &ann, &roles));
        assert!(visible(&row("private"), &person("user:bo"), &[]));
    }

    #[test]
    fn keys_and_visibilities_are_checked() {
        assert_eq!(key("saved_reports:⟨ab-1⟩"), "ab-1");
        assert_eq!(key("ab1"), "ab1");
        assert!(check_visibility("role:sales.lead").is_ok());
        for bad in ["", "role:", "everyone", "role:a b"] {
            assert!(check_visibility(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn commands_need_their_capability_and_a_known_caller() {
        let ctx = dummy_ctx(&[]);
        for refused in [
            save(&ctx, &json!({})).await,
            list(&ctx, &json!({})).await,
            delete(&ctx, &json!({})).await,
            run(&ctx, &json!({})).await,
            snapshot(&ctx, &json!({})).await,
            snapshots(&ctx, &json!({})).await,
        ] {
            assert!(matches!(refused, Err(HostError::Capability(_))), "{refused:?}");
        }
        let ctx = dummy_ctx(&["report::save"]);
        assert!(matches!(list(&ctx, &json!({})).await, Err(HostError::Denied(_))));
    }

    #[test]
    fn a_report_is_kept_listed_changed_and_deleted() -> Result<(), Box<dyn std::error::Error>> {
        // The in-memory database runs inside the test and needs more stack than a test thread has.
        let run = || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
            runtime.block_on(keep_and_delete()).map_err(|e| e.to_string())
        };
        std::thread::Builder::new().stack_size(16 << 20).spawn(run)?.join().map_err(|_| "the test panicked")??;
        Ok(())
    }

    async fn keep_and_delete() -> Result<(), Box<dyn std::error::Error>> {
        let db = surrealdb::engine::any::connect("mem://").await?;
        db.use_ns("aether").use_db("org_acme").await?;
        db.query(include_str!("../../../../../migrations/org/061_saved_reports.surql")).await?.check()?;
        db.query(include_str!("../../../../../migrations/org/062_report_mail.surql")).await?.check()?;
        db.query("DEFINE TABLE base_partner; CREATE base_partner SET city = 'Banjul';").await?.check()?;
        let mut ctx = dummy_ctx(&["report::save", "report::query"]);
        ctx.db = std::sync::Arc::new(db);
        ctx.audit.actor = Actor::User("user:ann".into());
        ctx.roles_cache = std::sync::Arc::new(tokio::sync::OnceCell::new_with(Some(Vec::new())));
        let report = json!({ "title": "By city", "query": { "model": "partner", "dimensions": ["city"], "measures": { "value": "count" } } });
        let id = save(&ctx, &report).await?["data"]["id"].as_str().map(str::to_string).ok_or("no id")?;

        let mine = list(&ctx, &json!({})).await?;
        assert_eq!(mine["data"]["reports"][0]["id"], id.as_str(), "{mine}");
        assert_eq!(mine["data"]["reports"][0]["query"]["measures"]["value"], "count");
        assert_eq!(mine["data"]["reports"][0]["can_edit"], true);

        let mut shared = report.clone();
        shared["id"] = json!(id);
        shared["visibility"] = json!("org");
        assert!(matches!(save(&ctx, &shared).await, Err(HostError::Denied(_))), "sharing needs ui.customize");
        shared["visibility"] = json!("private");
        shared["title"] = json!("Towns");
        save(&ctx, &shared).await?;
        assert_eq!(list(&ctx, &json!({})).await?["data"]["reports"][0]["title"], "Towns");

        // A snapshot keeps the figures, and only for the person who took it.
        snapshot(&ctx, &json!({ "saved": id })).await?;
        let taken = snapshots(&ctx, &json!({ "saved": id })).await?;
        assert_eq!(taken["data"]["snapshots"][0]["rows"][0]["value"], 1, "{taken}");

        // Pinned, it is on the board.
        shared["pinned"] = json!(true);
        save(&ctx, &shared).await?;
        let board = super::super::report_jobs::board(&ctx, &json!({})).await?;
        assert_eq!(board["data"]["items"][0]["card"]["rows"][0]["cells"]["value"], 1, "{board}");
        assert_eq!(list(&ctx, &json!({})).await?["data"]["reports"][0]["every"], "never");

        ctx.audit.actor = Actor::User("user:bo".into());
        assert_eq!(list(&ctx, &json!({})).await?["data"]["reports"], json!([]), "a private report is hidden");
        assert!(matches!(delete(&ctx, &json!({ "id": id })).await, Err(HostError::Refused(_))));

        ctx.audit.actor = Actor::User("user:ann".into());
        delete(&ctx, &json!({ "id": id })).await?;
        assert_eq!(list(&ctx, &json!({})).await?["data"]["reports"], json!([]));
        Ok(())
    }
}
