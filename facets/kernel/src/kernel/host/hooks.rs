//! Save hooks: an organization's Rhai or Lua scripts that run when one of its records is saved
//! (docs/architecture/customization.md, "Hooks").
//!
//! A hook is a script with a function named after its event:
//!
//! ```rhai
//! fn before_save(input) {
//!     if input.record.discount > 30 && !("sales.manager" in input.actor.roles) {
//!         fail("Discounts above 30% need a manager");
//!     }
//!     #{ total: input.record.price * input.record.quantity }   // values to save as well
//! }
//! ```
//!
//! `input` is `{ event, model, id, is_new, record, changes, actor: { id, kind, roles } }`; `record`
//! is the record as it will be saved (its current values with the changes on top), `changes` what
//! this save sets. `before_save` runs before the write is checked: `fail("…")` refuses the save
//! with that message, and a returned map sets more fields, which go through the same field rules
//! and checks as the person's own changes. `after_save` runs once a single write is done; it cannot
//! undo it, and what it returns is ignored.
//!
//! A hook runs **as the person saving**, in the script sandbox (operation and time limits, no files
//! or network), with read access to its own model only and never more capabilities than the
//! writer has: the ones an administrator approved for it, and `db::query` when the writer may read
//! the model. It can never write records, so hooks do not call each other.
//!
//! Every run is logged in `hook_runs`. A hook that fails (not `fail`, an error) refuses the save it
//! was guarding; after [`ERROR_LIMIT`] errors in a row the kernel disables it.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue, json};
use surrealdb::types::SurrealValue;

use super::context::{ModelGrant, PluginHostContext};
use super::error::HostError;
use crate::plugin_manager::script::{ScriptError, ScriptKind, ScriptProgram};

pub const BEFORE_SAVE: &str = "before_save";
pub const AFTER_SAVE: &str = "after_save";
pub const EVENTS: [&str; 2] = [BEFORE_SAVE, AFTER_SAVE];
/// Errors in a row after which a hook is disabled (`hook.error_limit`).
pub const ERROR_LIMIT: i64 = 5;
/// Capabilities an administrator may approve for a hook, beyond reading its model.
pub const ALLOWED_CAPABILITIES: [&str; 4] =
    ["db::query", "notify::send", "events::emit", "report::query"];
/// How long a model's hooks are kept in the cache; saving or switching a hook drops them sooner.
const WARM: Duration = Duration::from_secs(300);

/// An enabled hook, as the kernel runs it.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct Hook {
    pub id: String,
    pub label: String,
    pub event: String,
    pub language: String,
    pub source: String,
    pub capabilities: Vec<String>,
    pub version: i64,
    /// Where it runs among the model's hooks (selected because SurrealDB orders only by selected fields).
    #[serde(default)]
    pub sort: i64,
}

fn cache_key(model: &str) -> String {
    format!("hooks:{model}")
}

/// Forget the cached hooks of `model` (its table id) in `org`.
pub fn invalidate(cache: &crate::cache::Cache, org: &str, model: &str) {
    let _ = cache.kernel_org_invalidate(org, &cache_key(model));
}

/// The enabled hooks of a model, in the order the administrator set.
async fn enabled(ctx: &PluginHostContext, model: &str) -> Result<Vec<Hook>, HostError> {
    let cache = ctx.services.as_ref().map(|services| &services.cache);
    if let Some(cache) = cache
        && let Ok(Some(value)) = cache.kernel_org_get(&ctx.database, &cache_key(model))
        && let Ok(hooks) = serde_json::from_slice::<Vec<Hook>>(value.as_slice())
    {
        return Ok(hooks);
    }
    let mut response = ctx
        .db
        .query(
            "SELECT <string> id AS id, label, event, language, source, capabilities, version, sort \
             FROM hooks WHERE model = $model AND enabled = true ORDER BY sort ASC, id ASC;",
        )
        .bind(("model", model.to_string()))
        .await
        .map_err(HostError::Db)?;
    // An organization whose migrations predate hooks has no table: it has no hooks either.
    let hooks: Vec<Hook> = response.take(0).unwrap_or_default();
    if let Some(cache) = cache
        && let Ok(bytes) = serde_json::to_vec(&hooks)
    {
        let _ = cache.kernel_org_set(&ctx.database, &cache_key(model), bytes, Some(WARM));
    }
    Ok(hooks)
}

/// The context a hook runs in: the writer's, narrowed to reading its model and the capabilities
/// approved for it that the writer also has.
pub fn hook_context(ctx: &PluginHostContext, grant: &ModelGrant, hook: &Hook) -> PluginHostContext {
    let mut host = ctx.clone();
    let mut granted: HashSet<String> = hook
        .capabilities
        .iter()
        .filter(|cap| ALLOWED_CAPABILITIES.contains(&cap.as_str()))
        .filter(|cap| ctx.granted_capabilities.contains(*cap))
        .cloned()
        .collect();
    host.models.clear();
    if grant.can_read {
        granted.insert("db::query".into());
        let mut read_only = grant.clone();
        read_only.can_write = false;
        host.models.insert(grant.name.clone(), read_only);
    }
    host.granted_capabilities = granted;
    host.dependencies.clear();
    host.http_hosts.clear();
    host.caller = None;
    host.function = format!("hook:{}", hook.label);
    host.call_trail.push(format!("hook:{}", hook.id));
    host
}

async fn actor(ctx: &PluginHostContext) -> JsonValue {
    let roles = match ctx.audit.actor.id() {
        Some(user) if ctx.audit.actor.kind() == "user" => match ctx.services.as_ref() {
            Some(services) => {
                crate::roles::roles_of_cached(&services.cache, &ctx.database, &ctx.db, user)
                    .await
                    .unwrap_or_default()
            }
            None => crate::roles::roles_of(&ctx.db, user).await.unwrap_or_default(),
        },
        _ => Vec::new(),
    };
    json!({ "id": ctx.audit.actor.id(), "kind": ctx.audit.actor.kind(), "roles": roles })
}

/// Run one hook's function on a blocking thread.
async fn run(host: PluginHostContext, hook: &Hook, input: JsonValue) -> Result<JsonValue, ScriptError> {
    let kind = ScriptKind::from_extension(&hook.language)
        .ok_or_else(|| ScriptError::Failed(format!("`{}` is not a hook language", hook.language)))?;
    let source = hook.source.clone();
    let event = hook.event.clone();
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let program = ScriptProgram::compile(kind, &source)?;
        if !program.has_function(&event) {
            return Err(ScriptError::NoSuchFunction(event));
        }
        program.call(&event, input, host, runtime)
    })
    .await
    .map_err(|error| ScriptError::Failed(error.to_string()))?
}

/// Record a run; count an error, and disable the hook at the limit.
async fn log_run(
    ctx: &PluginHostContext,
    model: &str,
    hook: &Hook,
    record: Option<&str>,
    outcome: &str,
    message: Option<String>,
    took: Duration,
) {
    if ctx.dry_run {
        return;
    }
    let actor = ctx.audit.actor.id().unwrap_or(ctx.audit.actor.kind()).to_string();
    let key = hook.id.strip_prefix("hooks:").unwrap_or(&hook.id).to_string();
    let counted = if outcome == "error" {
        "UPDATE type::record('hooks', $key) SET errors += 1 RETURN VALUE errors;"
    } else {
        "UPDATE type::record('hooks', $key) SET errors = 0 WHERE errors > 0 RETURN VALUE errors;"
    };
    let written = ctx
        .db
        .query(
            "CREATE hook_runs SET hook = type::record('hooks', $key), version = $version, event = $event, \
             record = $record, actor = $actor, outcome = $outcome, message = $message, ms = $ms;",
        )
        .query(counted)
        .bind(("key", key.clone()))
        .bind(("version", hook.version))
        .bind(("event", hook.event.clone()))
        .bind(("record", record.map(str::to_string)))
        .bind(("actor", actor))
        .bind(("outcome", outcome.to_string()))
        .bind(("message", message))
        .bind(("ms", took.as_millis().min(i64::MAX as u128) as i64))
        .await;
    let errors: Vec<i64> = match written {
        Ok(mut response) => response.take(1).unwrap_or_default(),
        Err(error) => {
            log::error!("hook `{}` run log: {error}", hook.label);
            return;
        }
    };
    if errors.first().is_some_and(|count| *count >= ERROR_LIMIT) {
        let reason = format!("disabled after {ERROR_LIMIT} errors in a row");
        let disabled = ctx
            .db
            .query(
                "BEGIN TRANSACTION; \
                 UPDATE type::record('hooks', $key) SET enabled = false, disabled_reason = $reason; \
                 CREATE hook_versions SET hook = type::record('hooks', $key), version = $version, \
                     source = $source, capabilities = $capabilities, action = 'auto_disable', \
                     author = 'system:hooks', reason = $reason; \
                 COMMIT TRANSACTION;",
            )
            .bind(("key", key))
            .bind(("reason", reason))
            .bind(("version", hook.version))
            .bind(("source", hook.source.clone()))
            .bind(("capabilities", hook.capabilities.clone()))
            .await;
        if let Err(error) = disabled {
            log::error!("hook `{}` could not be disabled: {error}", hook.label);
        } else {
            log::warn!("hook `{}` on `{model}` in `{}` disabled after {ERROR_LIMIT} errors", hook.label, ctx.database);
        }
        if let Some(services) = ctx.services.as_ref() {
            invalidate(&services.cache, &ctx.database, model);
        }
    }
}

/// The record as it is now, read as the hook would read it; `None` when it cannot be read.
async fn current(ctx: &PluginHostContext, grant: &ModelGrant, hook: &Hook, model: &str, id: &str) -> Option<Map<String, JsonValue>> {
    if !grant.can_read {
        return None;
    }
    let reader = hook_context(ctx, grant, hook);
    let reply = super::db::db_get(&reader, &json!({ "model": model, "id": id })).await.ok()?;
    reply.get("data").and_then(JsonValue::as_object).cloned()
}

/// Run the model's `before_save` hooks on a create (`id` none) or update. Each sees the record as
/// the hooks before it left it; values a hook returns are added to `data`.
pub async fn before_save(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    model: &str,
    id: Option<&str>,
    data: &mut Map<String, JsonValue>,
) -> Result<(), HostError> {
    let table = grant.table.as_str();
    let hooks: Vec<Hook> = enabled(ctx, table)
        .await?
        .into_iter()
        .filter(|hook| hook.event == BEFORE_SAVE)
        .collect();
    let Some(first) = hooks.first() else {
        return Ok(());
    };
    let mut record = match id {
        Some(id) => current(ctx, grant, first, model, id).await.unwrap_or_default(),
        None => Map::new(),
    };
    for (name, value) in data.iter() {
        record.insert(name.clone(), value.clone());
    }
    let actor = actor(ctx).await;
    for hook in &hooks {
        let input = json!({
            "event": BEFORE_SAVE,
            "model": model,
            "id": id,
            "is_new": id.is_none(),
            "record": record,
            "changes": data,
            "actor": actor,
        });
        let started = Instant::now();
        let outcome = run(hook_context(ctx, grant, hook), hook, input).await;
        match outcome {
            Ok(JsonValue::Null) => log_run(ctx, table, hook, id, "ok", None, started.elapsed()).await,
            Ok(JsonValue::Object(set)) => {
                for (name, value) in set {
                    record.insert(name.clone(), value.clone());
                    data.insert(name, value);
                }
                log_run(ctx, table, hook, id, "ok", None, started.elapsed()).await;
            }
            Ok(_) => {
                let message = "a before_save hook returns a map of fields to set, or nothing".to_string();
                log_run(ctx, table, hook, id, "error", Some(message.clone()), started.elapsed()).await;
                return Err(failed(hook));
            }
            Err(ScriptError::User(message)) => {
                log_run(ctx, table, hook, id, "refused", Some(message.clone()), started.elapsed()).await;
                return Err(HostError::Refused(message));
            }
            Err(error) => {
                log::warn!("hook `{}` on `{table}` failed: {error}", hook.label);
                log_run(ctx, table, hook, id, "error", Some(error.to_string()), started.elapsed()).await;
                return Err(failed(hook));
            }
        }
    }
    Ok(())
}

/// Run a script once on `input` with no capabilities and no models, so it can read nothing and
/// write nothing: `{ outcome, result?, message?, ms }`. For trying a hook before switching it on.
pub async fn preview(db: crate::databases::Db, org: &str, event: &str, language: &str, source: &str, input: JsonValue) -> JsonValue {
    let mut host = PluginHostContext::new(
        "hooks",
        HashSet::new(),
        std::collections::HashMap::new(),
        db,
        crate::kernel::DbScope::new("", org),
        crate::notifications::NotificationHub::default(),
        crate::kernel::CallInfo::new(
            crate::access::audit::AuditContext {
                actor: crate::access::audit::Actor::System("system:hook_preview".into()),
                request_id: "hook-preview".into(),
                ip: None,
                user_agent: None,
            },
            "hook:preview",
        ),
    );
    host.dry_run = true;
    let hook = Hook {
        id: "hooks:preview".into(),
        label: "preview".into(),
        event: event.into(),
        language: language.into(),
        source: source.into(),
        capabilities: Vec::new(),
        version: 0,
        sort: 0,
    };
    let started = Instant::now();
    let outcome = run(host, &hook, input).await;
    let ms = started.elapsed().as_millis().min(i64::MAX as u128) as i64;
    match outcome {
        Ok(result) => json!({ "outcome": "ok", "result": result, "ms": ms }),
        Err(ScriptError::User(message)) => json!({ "outcome": "refused", "message": message, "ms": ms }),
        Err(error) => json!({ "outcome": "error", "message": error.to_string(), "ms": ms }),
    }
}

fn failed(hook: &Hook) -> HostError {
    HostError::Refused(format!(
        "the save hook “{}” failed, so nothing was saved; an administrator can see why in its run log",
        hook.label
    ))
}

/// Run the model's `after_save` hooks for a record just written. Their errors are logged only:
/// the write is done.
pub async fn after_save(ctx: &PluginHostContext, grant: &ModelGrant, model: &str, is_new: bool, record: &JsonValue) {
    let table = grant.table.as_str();
    let hooks: Vec<Hook> = match enabled(ctx, table).await {
        Ok(hooks) => hooks.into_iter().filter(|hook| hook.event == AFTER_SAVE).collect(),
        Err(error) => {
            log::error!("after_save hooks of `{table}`: {error}");
            return;
        }
    };
    if hooks.is_empty() {
        return;
    }
    let id = super::db::record_id_of(record).map(str::to_string);
    let actor = actor(ctx).await;
    for hook in &hooks {
        let input = json!({
            "event": AFTER_SAVE,
            "model": model,
            "id": id,
            "is_new": is_new,
            "record": record,
            "changes": record,
            "actor": actor,
        });
        let started = Instant::now();
        let (outcome, message) = match run(hook_context(ctx, grant, hook), hook, input).await {
            Ok(_) => ("ok", None),
            Err(ScriptError::User(message)) => ("refused", Some(message)),
            Err(error) => {
                log::warn!("hook `{}` on `{table}` failed: {error}", hook.label);
                ("error", Some(error.to_string()))
            }
        };
        log_run(ctx, table, hook, id.as_deref(), outcome, message, started.elapsed()).await;
    }
}

/// Check a hook before it is saved: its language, event, that it compiles and has the event's
/// function, and that it asks only for capabilities a hook may have. Errors are `(path, message)`.
pub fn check(language: &str, event: &str, source: &str, capabilities: &[String]) -> Vec<(String, String)> {
    let mut problems = Vec::new();
    if !EVENTS.contains(&event) {
        problems.push(("/event".into(), format!("one of {}", EVENTS.join(", "))));
    }
    for (index, cap) in capabilities.iter().enumerate() {
        if !ALLOWED_CAPABILITIES.contains(&cap.as_str()) {
            problems.push((
                format!("/capabilities/{index}"),
                format!("a hook may have {}", ALLOWED_CAPABILITIES.join(", ")),
            ));
        }
    }
    let Some(kind) = ScriptKind::from_extension(language) else {
        problems.push(("/language".into(), "`rhai` or `lua`".into()));
        return problems;
    };
    if source.len() as u64 > crate::plugin_manager::script::MAX_SCRIPT_BYTES {
        problems.push(("/source".into(), "the script is too long".into()));
        return problems;
    }
    match ScriptProgram::compile(kind, source) {
        Ok(program) if EVENTS.contains(&event) && !program.has_function(event) => {
            problems.push(("/source".into(), format!("the script has no `{event}` function")));
        }
        Ok(_) => {}
        Err(error) => problems.push(("/source".into(), error.to_string())),
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::host::test_support::dummy_ctx;

    fn hook(source: &str, language: &str, caps: &[&str]) -> Hook {
        Hook {
            id: "hooks:h1".into(),
            label: "Discount check".into(),
            event: BEFORE_SAVE.into(),
            language: language.into(),
            source: source.into(),
            capabilities: caps.iter().map(|c| c.to_string()).collect(),
            version: 1,
            sort: 0,
        }
    }

    #[test]
    fn a_hook_is_checked_before_it_is_saved() {
        assert!(check("rhai", BEFORE_SAVE, "fn before_save(input) { () }", &[]).is_empty());
        assert!(check("lua", AFTER_SAVE, "function after_save(input) return nil end", &[]).is_empty());
        let wrong = check("rhai", BEFORE_SAVE, "fn other(input) { () }", &["db::mutate".into()]);
        let paths: Vec<&str> = wrong.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(paths, ["/capabilities/0", "/source"]);
        assert_eq!(check("python", "on_delete", "", &[]).len(), 2);
        assert_eq!(check("rhai", BEFORE_SAVE, "fn before_save(input) {", &[])[0].0, "/source");
    }

    #[test]
    fn a_hook_reads_its_model_only_and_never_has_more_than_the_writer() {
        let writer = dummy_ctx(&["db::query", "db::mutate", "notify::send"]);
        let grant = writer.models.get("partner").unwrap().clone();
        let host = hook_context(&writer, &grant, &hook("", "rhai", &["notify::send", "events::emit", "db::mutate"]));
        let mut caps: Vec<&str> = host.granted_capabilities.iter().map(String::as_str).collect();
        caps.sort();
        // events::emit was approved but the writer lacks it; db::mutate is never a hook's.
        assert_eq!(caps, ["db::query", "notify::send"]);
        assert_eq!(host.models.len(), 1);
        assert!(!host.models["partner"].can_write);
        assert!(host.caller.is_none() && host.dependencies.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_hook_can_refuse_or_add_values() {
        let ctx = dummy_ctx(&[]);
        let grant = ctx.models.get("partner").unwrap().clone();
        let refuse = hook(
            r#"fn before_save(input) { if input.record.discount > 30 { fail("Discounts above 30% need a manager"); } #{ total: input.record.price * 2 } }"#,
            "rhai",
            &[],
        );
        let input = |discount: i64| json!({ "record": { "discount": discount, "price": 5 }, "actor": { "roles": [] } });
        let refused = run(hook_context(&ctx, &grant, &refuse), &refuse, input(40)).await.unwrap_err();
        assert!(matches!(refused, ScriptError::User(ref m) if m == "Discounts above 30% need a manager"), "{refused:?}");
        let set = run(hook_context(&ctx, &grant, &refuse), &refuse, input(10)).await.unwrap();
        assert_eq!(set, json!({ "total": 10 }));
        let lua = hook(
            "function before_save(input) if input.record.discount > 30 then fail('no') end return { total = input.record.price * 3 } end",
            "lua",
            &[],
        );
        assert_eq!(run(hook_context(&ctx, &grant, &lua), &lua, input(1)).await.unwrap(), json!({ "total": 15 }));
    }
}
