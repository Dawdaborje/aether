//! `schedule` triggers. No task is registered anywhere: the worker's sweep asks each scheduled
//! automation whether its slot has come, and queues its matching records through the outbox.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::application::settings::{Scope, get_setting_plain_in};
use crate::data_model::automations::{AutomationDef, Trigger};
use crate::kernel::host::automation::automation_context;
use crate::kernel::kernel_command;
use crate::scheduler::schedule::Recurrence;
use crate::state::AppState;
use crate::tenancy::OrgRef;

use super::place::{Bound, Company};
use super::dispatch::Stored;
use super::{AutomationError, fill, setting};

/// The organization's time zone (`org.timezone`), UTC when none is set.
pub(super) async fn zone(state: &AppState, org_db: &str) -> String {
    let org = OrgRef { slug: org_db.to_string(), db_name: org_db.to_string() };
    for scope in [Scope::Org(&org), Scope::Global] {
        if let Ok(Some(value)) = get_setting_plain_in(state, "org.timezone", scope).await
            && let Some(zone) = value.as_str().filter(|zone| !zone.is_empty())
        {
            return zone.to_string();
        }
    }
    "UTC".into()
}

/// Queue the records of every schedule whose slot has come by `now`, and the repeats whose day has. Answers how many.
pub async fn schedule(state: &AppState, org_db: &str, now: DateTime<Utc>) -> Result<usize, AutomationError> {
    let mut queued = super::repeat::due(state, org_db, now).await.unwrap_or_else(|error| {
        log::warn!("{org_db}: repeats could not be checked: {error}");
        0
    });
    let db = state.org(org_db).await.map_err(|error| AutomationError::Other(error.to_string()))?;
    let mut response = db
        .query(
            "SELECT plugin, name, model, model_table, version, body, creator, scope FROM automation_definitions \
             WHERE active = true AND body.on.schedule != NONE ORDER BY plugin, name;\
             SELECT VALUE [plugin, name] FROM automation_state WHERE enabled = false;",
        )
        .await?
        .check()?;
    let definitions: Vec<Stored> = response.take(0)?;
    if definitions.is_empty() {
        return Ok(queued);
    }
    let off: Vec<(String, String)> = response.take(1)?;
    let zone = zone(state, org_db).await;
    for stored in definitions {
        if off.iter().any(|(plugin, name)| *plugin == stored.plugin && *name == stored.name) {
            continue;
        }
        match one(state, org_db, &stored, &zone, now).await {
            Ok(count) => queued += count,
            // One that cannot run does not stop the others.
            Err(error) => log::warn!("{org_db}: schedule of {}.{}: {error}", stored.plugin, stored.name),
        }
    }
    Ok(queued)
}

async fn one(
    state: &AppState,
    org_db: &str,
    stored: &Stored,
    zone: &str,
    now: DateTime<Utc>,
) -> Result<usize, AutomationError> {
    let other = |error: String| AutomationError::Other(error);
    let mut definition = AutomationDef::stored(&stored.model, &stored.model_table, &stored.version, stored.body.clone())
        .map_err(other)?;
    definition.creator.clone_from(&stored.creator);
    let Some((cron, every)) = definition.on.iter().find_map(|trigger| match trigger {
        Trigger::Schedule { cron, every } => Some((cron.as_deref(), every.as_deref())),
        _ => None,
    }) else {
        return Ok(0);
    };
    let recurrence =
        Recurrence::parse(cron, every, Some(zone)).map_err(|error| AutomationError::Other(error.to_string()))?;
    // A changed rule or time zone starts over from now.
    let rule = format!("{}|{}|{zone}", cron.unwrap_or(""), every.unwrap_or(""));
    let Some(next) = recurrence.next_after(now).map(|next| next.to_rfc3339()) else {
        return Ok(0);
    };
    let db = state.org(org_db).await.map_err(|error| AutomationError::Other(error.to_string()))?;
    let id = [stored.plugin.clone(), stored.name.clone()];
    let mut response = db
        .query("SELECT VALUE [counters.rule ?? '', counters.next ?? ''] FROM type::record('automation_state', $id);")
        .bind(("id", id.to_vec()))
        .await?
        .check()?;
    let kept: Vec<(String, String)> = response.take(0)?;
    let due = match kept.into_iter().next() {
        Some((kept_rule, at)) if kept_rule == rule => at,
        _ => {
            db.query(
                "UPSERT type::record('automation_state', $id) SET plugin = $plugin, name = $name, \
                 counters.rule = $rule, counters.next = $next;",
            )
            .bind(("id", id.to_vec()))
            .bind(("plugin", stored.plugin.clone()))
            .bind(("name", stored.name.clone()))
            .bind(("rule", rule))
            .bind(("next", next))
            .await?
            .check()?;
            return Ok(0);
        }
    };
    if DateTime::parse_from_rfc3339(&due).is_ok_and(|due| due > now) {
        return Ok(0);
    }
    // Whoever moves the slot on has it: two workers never both run it.
    let mut response = db
        .query(
            "UPDATE type::record('automation_state', $id) SET counters.next = $next \
             WHERE counters.next = $due RETURN VALUE name;",
        )
        .bind(("id", id.to_vec()))
        .bind(("next", next))
        .bind(("due", due))
        .await?
        .check()?;
    let taken: Vec<String> = response.take(0)?;
    if taken.is_empty() {
        return Ok(0);
    }

    let request = format!("automation-{}.{}", stored.plugin, stored.name);
    let (_, base) = crate::plugin_manager::api::host_for_automation(state, org_db, &stored.plugin, "automation", &request)
        .await
        .map_err(|error| AutomationError::Other(error.message))?;
    let schema = base
        .models
        .get(&definition.model)
        .and_then(|grant| grant.schema.clone())
        .ok_or_else(|| AutomationError::Other(format!("no model `{}`", definition.model)))?;
    // A model kept per company is walked one company at a time.
    let mut keys: Vec<Option<String>> = match schema.scope {
        Some(_) => crate::company_db::list(state.databases(), org_db)
            .await
            .map_err(|error| AutomationError::Other(error.to_string()))?
            .into_iter()
            .map(Some)
            .collect(),
        None => vec![None],
    };
    keys.retain(|key| Bound::holds(&stored.scope, key.as_deref()));
    // shortcut: over the limit, the rest wait for the next slot and are picked only if the first
    // ones stopped matching; page through them when an organization needs more per slot.
    let limit = setting(state, org_db, "automation.max_records_per_run", 500).await.max(1);
    let mut queued = 0;
    for key in keys {
        let ctx = automation_context(&base, &definition, None, 0, Vec::new())
            .await
            .map_err(|error| AutomationError::Other(error.to_string()))?;
        if let Some(company) = Company::of(state, org_db, &schema, key.as_deref()).await {
            company.enter(&ctx);
        }
        let mut find = json!({ "model": definition.model, "limit": limit });
        if let Some(when) = definition.body.get("when") {
            let known = std::collections::HashMap::from([("now".to_string(), Value::from(now.to_rfc3339()))]);
            find["filter"] = fill(when, &known);
        }
        let reply = kernel_command(&ctx, "db::find", find)
            .await
            .map_err(|error| AutomationError::Other(error.to_string()))?;
        let records: Vec<String> = reply["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["id"].as_str().map(str::to_string))
            .collect();
        if records.len() as i64 >= limit {
            log::warn!("{org_db}: schedule of {}.{}: stopped at {limit} records", stored.plugin, stored.name);
        }
        let data = super::place::database(state, org_db, &schema, key.as_deref()).await?;
        for record in &records {
            data.query(
                "CREATE automation_outbox SET model = $table, record = $record, op = 'schedule', \
                 automation = $automation, record_after = (SELECT * FROM ONLY type::record($record)), \
                 changed = [], depth = 0, chain = [], org = $org, request_id = $request;",
            )
            .bind(("table", stored.model_table.clone()))
            .bind(("record", record.clone()))
            .bind(("automation", format!("{}.{}", stored.plugin, stored.name)))
            .bind(("org", org_db.to_string()))
            .bind(("request", request.clone()))
            .await?
            .check()?;
        }
        queued += records.len();
    }
    Ok(queued)
}
