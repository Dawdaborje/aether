//! `automation::*`: what is installed and what ran, switching automations off and on, and (handed
//! to the server, which loads the plugin that owns the record) a manual run and a dry run.

use serde_json::{Value as JsonValue, json};

use crate::scheduler::queue::{self, NewJob};

use super::context::PluginHostContext;
use super::db::{Access, Extra, RECORD_ID, run_audited};
use super::error::HostError;

/// `None`: an administrator, who sees and steers every automation. Otherwise the person, who has
/// only the ones they saved.
async fn own_only(ctx: &PluginHostContext) -> Result<Option<String>, HostError> {
    if super::settings_cmd::caller_may_change(ctx).await? {
        return Ok(None);
    }
    match &ctx.audit.actor {
        crate::access::audit::Actor::User(user) => Ok(Some(user.clone())),
        _ => Err(HostError::Denied("automations are looked after by a signed-in person".into())),
    }
}

/// Only administrators dry-run any automation and retry runs.
async fn require_admin(ctx: &PluginHostContext) -> Result<(), HostError> {
    match super::settings_cmd::caller_may_change(ctx).await? {
        true => Ok(()),
        false => Err(HostError::Denied("automations are looked after by an administrator".into())),
    }
}

fn text<'a>(payload: &'a JsonValue, key: &str) -> Result<&'a str, HostError> {
    payload
        .get(key)
        .and_then(JsonValue::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| HostError::InvalidPayload(format!("`{key}` is required")))
}

/// Whether a definition bound to one scope key (`{ spec, key }`) is of the key the caller works in; an unbound one is.
async fn here(ctx: &PluginHostContext, scope: &JsonValue) -> Result<bool, HostError> {
    let (Some(spec), Some(key)) = (scope["spec"].as_str(), scope["key"].as_str()) else {
        return Ok(true);
    };
    Ok(super::guard::current_scope(ctx, spec).await?.as_deref() == Some(key))
}

pub async fn list(ctx: &PluginHostContext) -> Result<JsonValue, HostError> {
    ctx.require_cap("automation::read")?;
    let own = own_only(ctx).await?;
    let mine = if own.is_some() { " AND creator = $creator" } else { "" };
    let mut query = ctx
        .db
        .query(format!(
            "SELECT plugin, name, model, version, body, creator, scope, \
             (SELECT VALUE enabled FROM ONLY type::record('automation_state', [$parent.plugin, $parent.name])) ?? true AS enabled \
             FROM automation_definitions WHERE active = true{mine} ORDER BY plugin, name;"
        ));
    if let Some(creator) = own {
        query = query.bind(("creator", creator));
    }
    let mut response = query.await?.check()?;
    let mut rows: Vec<JsonValue> = Vec::new();
    for row in response.take::<Vec<JsonValue>>(0)? {
        if here(ctx, &row["scope"]).await? {
            rows.push(row);
        }
    }
    Ok(json!({ "ok": true, "data": rows }))
}

/// The newest runs. The record values that started them are not given out.
pub async fn runs(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("automation::read")?;
    let own = own_only(ctx).await?;
    let limit = payload.get("limit").and_then(JsonValue::as_u64).unwrap_or(50).clamp(1, 200);
    let mut filter = String::new();
    let mut binds = Vec::new();
    for key in ["plugin", "name", "record", "outcome"] {
        if let Some(value) = payload.get(key).and_then(JsonValue::as_str) {
            filter.push_str(if binds.is_empty() { " WHERE " } else { " AND " });
            filter.push_str(&format!("{key} = ${key}"));
            binds.push((key, value.to_string()));
        }
    }
    if let Some(creator) = own {
        filter.push_str(if binds.is_empty() { " WHERE " } else { " AND " });
        filter.push_str("[plugin, name] IN (SELECT VALUE [plugin, name] FROM automation_definitions WHERE creator = $creator)");
        binds.push(("creator", creator));
    }
    // Not those of automations that belong to another scope key than the caller's.
    let mut response = ctx
        .db
        .query("SELECT plugin, name, scope FROM automation_definitions WHERE active = true AND scope != NONE;")
        .await?
        .check()?;
    let mut elsewhere: Vec<JsonValue> = Vec::new();
    for row in response.take::<Vec<JsonValue>>(0)? {
        if !here(ctx, &row["scope"]).await? {
            elsewhere.push(json!([row["plugin"], row["name"]]));
        }
    }
    if !elsewhere.is_empty() {
        filter.push_str(if binds.is_empty() { " WHERE " } else { " AND " });
        filter.push_str("[plugin, name] NOT IN $elsewhere");
    }
    let mut query = ctx.db.query(format!(
        "SELECT <string> record::id(id) AS id, plugin, name, version, outcome, error, record, actions, \
         on_behalf_of, <string> queued_at AS queued_at, duration_ms, queued_at AS order \
         FROM automation_runs{filter} ORDER BY order DESC LIMIT {limit};"
    ));
    for bind in binds {
        query = query.bind(bind);
    }
    if !elsewhere.is_empty() {
        query = query.bind(("elsewhere", elsewhere));
    }
    let mut response = query.await?.check()?;
    let mut rows: Vec<JsonValue> = response.take(0)?;
    for row in &mut rows {
        if let Some(row) = row.as_object_mut() {
            row.remove("order");
        }
    }
    Ok(json!({ "ok": true, "data": rows }))
}

/// `automation::enable` / `disable`, for this organization; upgrades do not undo it.
pub async fn switch(ctx: &PluginHostContext, payload: &JsonValue, enabled: bool) -> Result<JsonValue, HostError> {
    ctx.require_cap("automation::manage")?;
    let own = own_only(ctx).await?;
    let (plugin, name) = (text(payload, "plugin")?, text(payload, "name")?);
    let mut response = ctx
        .db
        .query("SELECT VALUE creator ?? '' FROM automation_definitions WHERE plugin = $plugin AND name = $name AND active = true;")
        .bind(("plugin", plugin.to_string()))
        .bind(("name", name.to_string()))
        .await?
        .check()?;
    let found: Vec<String> = response.take(0)?;
    if found.is_empty() || own.as_ref().is_some_and(|me| !found.contains(me)) {
        return Err(HostError::Message(format!("there is no automation `{plugin}.{name}` of yours")));
    }
    audited(
        ctx,
        "automation_state",
        "LET $rows = UPSERT type::record('automation_state', [$plugin, $name]) \
         SET plugin = $plugin, name = $name, enabled = $enabled RETURN AFTER;",
        vec![
            ("plugin".into(), plugin.into()),
            ("name".into(), name.into()),
            ("enabled".into(), enabled.into()),
        ],
    )
    .await?;
    Ok(json!({ "ok": true }))
}

/// The series `repeat` keeps, for the caller's automations: of one `record` (the first or the newest), or all.
pub async fn repeats(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("automation::read")?;
    let own = own_only(ctx).await?;
    let mut filter = String::new();
    if own.is_some() {
        filter.push_str(" AND [plugin, name] IN (SELECT VALUE [plugin, name] FROM automation_definitions WHERE creator = $creator AND active = true)");
    }
    let record = payload.get("record").and_then(JsonValue::as_str);
    if record.is_some() {
        filter.push_str(" AND (source = $record OR last = $record)");
    }
    let mut response = ctx
        .db
        .query(format!(
            "SELECT <string> record::id(id) AS id, plugin, name, source, last, scope, start, next, active, made \
             FROM repeat_series WHERE true{filter} ORDER BY next LIMIT 200;"
        ))
        .bind(("creator", own))
        .bind(("record", record.map(str::to_string)))
        .await?
        .check()?;
    let mut rows: Vec<JsonValue> = Vec::new();
    for row in response.take::<Vec<JsonValue>>(0)? {
        if here(ctx, &row["scope"]).await? {
            rows.push(row);
        }
    }
    Ok(json!({ "ok": true, "data": rows }))
}

/// Stop one series, or let it go on.
pub async fn repeat(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("automation::manage")?;
    let own = own_only(ctx).await?;
    let id = text(payload, "id")?;
    let active = payload
        .get("active")
        .and_then(JsonValue::as_bool)
        .ok_or_else(|| HostError::InvalidPayload("`active` is required".into()))?;
    let mut response = ctx
        .db
        .query(
            "SELECT scope, (SELECT VALUE creator FROM automation_definitions WHERE plugin = $parent.plugin \
             AND name = $parent.name AND active = true)[0] AS creator FROM type::record('repeat_series', $id);",
        )
        .bind(("id", id.to_string()))
        .await?
        .check()?;
    let found: Vec<JsonValue> = response.take(0)?;
    let mine = |row: &JsonValue| own.as_ref().is_none_or(|me| row["creator"] == me.as_str());
    match found.first() {
        Some(row) if mine(row) && here(ctx, &row["scope"]).await? => {}
        _ => return Err(HostError::Message("there is no such series of yours".into())),
    }
    audited(
        ctx,
        "repeat_series",
        "LET $rows = UPDATE type::record('repeat_series', $series) SET active = $active RETURN AFTER;",
        vec![("series".into(), id.into()), ("active".into(), active.into())],
    )
    .await?;
    Ok(json!({ "ok": true }))
}

/// Queue a run that used up its attempts once more.
pub async fn retry(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("automation::manage")?;
    require_admin(ctx).await?;
    let run = text(payload, "run")?.to_string();
    // Only a dead run turns back, so two calls queue one job.
    let turned = audited(
        ctx,
        "automation_runs",
        "LET $rows = UPDATE type::record('automation_runs', $run) SET outcome = 'queued', error = NONE \
         WHERE outcome = 'dead' RETURN AFTER;",
        vec![("run".into(), run.clone().into())],
    )
    .await?;
    let Some(plugin) = turned.first().and_then(|row| row.get("plugin")).and_then(JsonValue::as_str) else {
        return Err(HostError::Message("there is no dead run with this id".into()));
    };
    let mut job = NewJob::new("automation", "default");
    job.plugin = Some(plugin.to_string());
    job.payload = Some(json!({ "run": run }));
    job.unique_key = Some(format!("auto:retry:{run}:{}", chrono::Utc::now().timestamp_micros()));
    queue::enqueue(&ctx.db, job).await.map_err(|error| HostError::Message(error.to_string()))?;
    if let Some(scheduler) = &ctx.services()?.scheduler {
        scheduler.wake(&ctx.database);
    }
    Ok(json!({ "ok": true }))
}

async fn audited(
    ctx: &PluginHostContext,
    table: &str,
    body: &str,
    binds: Vec<(String, JsonValue)>,
) -> Result<Vec<JsonValue>, HostError> {
    let access = Access { operation: "update", model: table.into(), table };
    run_audited(ctx, access, body, RECORD_ID, binds, Extra::default()).await
}

/// `automation::delete`: a saved automation only; a plugin's own are switched off instead.
pub async fn delete(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("automation::write")?;
    let own = own_only(ctx).await?;
    let (plugin, name) = (text(payload, "plugin")?, text(payload, "name")?);
    let mine = if own.is_some() { " AND creator = $creator" } else { " AND creator != NONE" };
    let removed = audited(
        ctx,
        "automation_definitions",
        &format!(
            "LET $rows = UPDATE automation_definitions SET active = false \
             WHERE plugin = $plugin AND name = $name AND active = true{mine} RETURN AFTER;"
        ),
        vec![
            ("plugin".into(), plugin.into()),
            ("name".into(), name.into()),
            ("creator".into(), own.clone().into()),
        ],
    )
    .await?;
    if removed.is_empty() {
        return Err(HostError::Message(format!("there is no automation `{plugin}.{name}` of yours")));
    }
    Ok(json!({ "ok": true }))
}

/// `automation::save`: the server checks the definition as the person would be allowed it, the
/// kernel writes it. Whom it runs for is the caller, never the payload.
pub async fn save(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("automation::write")?;
    let own = own_only(ctx).await?;
    // For every company: an administrator's to make.
    if own.is_some() && payload["everywhere"] == true {
        return Err(HostError::Denied("only an administrator saves an automation for every company".into()));
    }
    let checked = on_server(ctx, "automation::save", payload).await?["data"].clone();
    let (plugin, name) = (text(&checked, "plugin")?.to_string(), text(&checked, "name")?.to_string());
    let user = ctx.audit.actor.person().unwrap_or_default().to_string();
    let mut response = ctx
        .db
        .query(
            "SELECT VALUE creator ?? '' FROM automation_definitions WHERE plugin = $plugin AND name = $name AND active = true;\
             SELECT VALUE scope.key ?? '' FROM automation_definitions WHERE plugin = $plugin AND name = $name AND active = true;",
        )
        .bind(("plugin", plugin.clone()))
        .bind(("name", name.clone()))
        .await?
        .check()?;
    let held: Vec<String> = response.take(0)?;
    let bound: Vec<String> = response.take(1)?;
    // Saving from somewhere else would move it there without saying so.
    if let Some(key) = checked["scope"]["key"].as_str()
        && bound.iter().any(|held| !held.is_empty() && held != key)
    {
        return Err(HostError::Denied(format!("`{name}` belongs elsewhere: switch to where it was made")));
    }
    // A shipped name is never taken over; another person's only by an administrator.
    if held.iter().any(|by| by.is_empty() || (own.is_some() && *by != user)) {
        return Err(HostError::Denied(format!("the name `{name}` is taken")));
    }
    audited(
        ctx,
        "automation_definitions",
        "UPDATE automation_definitions SET active = false WHERE plugin = $plugin AND name = $name;\
         UPSERT type::record('automation_state', [$plugin, $name]) SET plugin = $plugin, name = $name;\
         LET $rows = UPSERT type::record('automation_definitions', [$plugin, $name, $definition.version]) SET \
         plugin = $plugin, name = $name, model = $definition.model, model_table = $definition.model_table, \
         version = $definition.version, body = $definition.body, scope = $definition.scope, creator = $creator, active = true RETURN AFTER;",
        vec![
            ("plugin".into(), plugin.clone().into()),
            ("name".into(), name.clone().into()),
            ("definition".into(), checked.clone()),
            ("creator".into(), user.into()),
        ],
    )
    .await?;
    Ok(json!({ "ok": true, "data": { "plugin": plugin, "name": name, "version": checked["version"] } }))
}

/// `automation::run`, `automation::simulate` and `automation::sources`: what needs the server.
pub async fn on_server(ctx: &PluginHostContext, command: &str, payload: &JsonValue) -> Result<JsonValue, HostError> {
    if command == "automation::run" {
        ctx.require_cap("automation::run")?;
    } else if command == "automation::save" {
        ctx.require_cap("automation::write")?;
    } else {
        // The server holds it to the caller's own, unless they are an administrator.
        ctx.require_cap("automation::read")?;
    }
    let user = ctx
        .audit
        .actor
        .id()
        .filter(|_| ctx.audit.actor.kind() == "user")
        .ok_or_else(|| HostError::Denied("a signed-in person runs an automation".into()))?;
    let scheduler = ctx
        .services()?
        .scheduler
        .clone()
        .ok_or_else(|| HostError::Message("automations are not available here".into()))?;
    let data = scheduler
        .automation(&ctx.database, user, command, payload)
        .await
        .map_err(HostError::Message)?;
    Ok(json!({ "ok": true, "data": data }))
}

/// `approval::*`: always as the signed-in person who is calling, never as the plugin.
pub async fn approval(ctx: &PluginHostContext, command: &str, mut payload: JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("approval::answer")?;
    let JsonValue::Object(fields) = &mut payload else {
        return Err(HostError::Message(format!("`{command}` takes an object")));
    };
    // A model is the calling plugin's unless it says whose.
    fields.entry("plugin").or_insert_with(|| ctx.plugin_name.clone().into());
    let user = ctx
        .audit
        .actor
        .id()
        .filter(|_| ctx.audit.actor.kind() == "user")
        .ok_or_else(|| HostError::Denied("approvals are for a signed-in person".into()))?;
    let scheduler = ctx
        .services()?
        .scheduler
        .clone()
        .ok_or_else(|| HostError::Message("approvals are not available here".into()))?;
    let data = scheduler.approval(&ctx.database, user, command, &payload).await.map_err(HostError::Message)?;
    Ok(json!({ "ok": true, "data": data }))
}
