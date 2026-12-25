//! `repeat`: a record that is made again on the calendar. The action starts a series; when its
//! date comes, [`due`] sends the newest record of the series through the outbox, and [`copy`]
//! makes the next one from it.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use surrealdb::types::SurrealValue;

use crate::data_model::ModelSchema;
use crate::data_model::automations::{AutomationDef, REPEAT_OF, Repeat, copied};
use crate::data_model::definition::FieldType;
use crate::kernel::host::automation::hidden_fields;
use crate::kernel::{HostError, PluginHostContext, kernel_command};
use crate::scheduler::schedule::day_in;
use crate::scheduler::tasks::CatchUp;
use crate::state::AppState;

use super::dispatch::Stored;
use super::place::Bound;
use super::{AutomationError, fill, setting};

/// The operation of an outbox row that asks for the next copy.
pub(super) const OP: &str = "repeat";

#[derive(Debug, Deserialize, SurrealValue)]
struct Series {
    key: String,
    plugin: String,
    name: String,
    source: String,
    last: String,
    scope: Option<Bound>,
    start: String,
    next: String,
}

/// The day it is in the organization's time zone.
pub(super) async fn today(state: &AppState, org_db: &str, now: DateTime<Utc>) -> NaiveDate {
    day_in(&super::schedule::zone(state, org_db).await, now)
}

/// The day of the first copy of a record whose series starts today.
pub(super) fn first(repeat: &Repeat, today: NaiveDate) -> Option<NaiveDate> {
    repeat.step.next(today, today).filter(|next| repeat.until.is_none_or(|until| *next <= until))
}

/// The record one run is about.
pub(super) struct Subject<'a> {
    pub(super) plugin: &'a str,
    pub(super) record: &'a str,
    pub(super) scope: Option<&'a str>,
    /// The automations that led to the write, this one last.
    pub(super) chain: &'a [String],
}

impl Subject<'_> {
    /// What `repeat_records` keeps a record of this automation under.
    fn member(&self, definition: &AutomationDef, record: &str) -> Vec<String> {
        vec![self.plugin.into(), definition.name.clone(), self.scope.unwrap_or_default().into(), record.into()]
    }
}

/// Start the record's series. `Some(why)` when there is nothing to start.
pub(super) async fn begin(
    state: &AppState,
    org_db: &str,
    schema: &ModelSchema,
    definition: &AutomationDef,
    repeat: &Repeat,
    subject: &Subject<'_>,
) -> Result<Option<&'static str>, AutomationError> {
    // A copy goes on with the series that made it. Its own write may get here before it is written down as one.
    let own = format!("{}.{}|", subject.plugin, definition.name);
    let earlier = subject.chain.split_last().map_or(&[][..], |(_, earlier)| earlier);
    if earlier.iter().any(|entry| entry.starts_with(&own)) {
        return Ok(Some("already repeats"));
    }
    let db = state.org(org_db).await.map_err(|error| AutomationError::Other(error.to_string()))?;
    let member = subject.member(definition, subject.record);
    let mut response = db
        .query("SELECT VALUE series FROM type::record('repeat_records', $member);")
        .bind(("member", member.clone()))
        .await?
        .check()?;
    let held: Vec<String> = response.take(0)?;
    if !held.is_empty() {
        return Ok(Some("already repeats"));
    }
    let start = today(state, org_db, Utc::now()).await;
    let Some(next) = first(repeat, start) else {
        return Ok(Some("ended"));
    };
    let scope = schema.scope.clone().zip(subject.scope).map(|(spec, key)| Bound { spec, key: key.to_string() });
    db.query(
        "BEGIN;\
         CREATE type::record('repeat_records', $member) SET series = $key;\
         CREATE type::record('repeat_series', $key) SET plugin = $plugin, name = $name, model_table = $table, \
         source = $record, last = $record, scope = $scope, start = $start, next = $next;\
         COMMIT;",
    )
    .bind(("key", member.join("|")))
    .bind(("member", member))
    .bind(("plugin", subject.plugin.to_string()))
    .bind(("name", definition.name.clone()))
    .bind(("table", definition.table.clone()))
    .bind(("record", subject.record.to_string()))
    .bind(("scope", scope))
    .bind(("start", start.to_string()))
    .bind(("next", next.to_string()))
    .await?
    .check()?;
    Ok(None)
}

/// Queue the next copy of every series whose day has come. Answers how many.
pub(super) async fn due(state: &AppState, org_db: &str, now: DateTime<Utc>) -> Result<usize, AutomationError> {
    let other = |error: String| AutomationError::Other(error);
    let db = state.org(org_db).await.map_err(|error| other(error.to_string()))?;
    let today = today(state, org_db, now).await;
    let limit = setting(state, org_db, "automation.max_records_per_run", 500).await.max(1);
    // Those of an automation that is off, or gone, wait where they are.
    let mut response = db
        .query(
            "LET $off = SELECT VALUE [plugin, name] FROM automation_state WHERE enabled = false;\
             LET $live = SELECT VALUE [plugin, name] FROM automation_definitions WHERE active = true \
             AND body.do.any(|$step| $step.repeat != NONE) AND [plugin, name] NOT IN $off;\
             SELECT <string> record::id(id) AS key, plugin, name, source, last, scope, start, next FROM repeat_series \
             WHERE active = true AND next <= $today AND [plugin, name] IN $live ORDER BY next LIMIT $limit;\
             SELECT plugin, name, model, model_table, version, body, creator, scope FROM automation_definitions \
             WHERE active = true AND [plugin, name] IN $live;",
        )
        .bind(("today", today.to_string()))
        .bind(("limit", limit))
        .await?
        .check()?;
    let waiting: Vec<Series> = response.take(2)?;
    let definitions: Vec<Stored> = response.take(3)?;
    let mut queued = 0;
    for series in waiting {
        let Some(stored) = definitions.iter().find(|of| of.plugin == series.plugin && of.name == series.name) else {
            continue;
        };
        match one(state, org_db, stored, &series, today).await {
            Ok(count) => queued += count,
            // One that cannot run does not stop the others.
            Err(error) => log::warn!("{org_db}: repeat of {} by {}.{}: {error}", series.source, series.plugin, series.name),
        }
    }
    Ok(queued)
}

async fn one(
    state: &AppState,
    org_db: &str,
    stored: &Stored,
    series: &Series,
    today: NaiveDate,
) -> Result<usize, AutomationError> {
    let other = |error: String| AutomationError::Other(error);
    let date = |text: &str| text.parse::<NaiveDate>().map_err(|error| AutomationError::Other(error.to_string()));
    let definition = AutomationDef::stored(&stored.model, &stored.model_table, &stored.version, stored.body.clone())
        .map_err(other)?;
    let Some(repeat) = definition.repeat() else {
        return Ok(0);
    };
    let (start, slot) = (date(&series.start)?, date(&series.next)?);
    let db = state.org(org_db).await.map_err(|error| other(error.to_string()))?;
    let within = |day: &NaiveDate| repeat.until.is_none_or(|until| *day <= until);
    let missed = slot < today && repeat.catch_up == CatchUp::Skip;
    let mut queued = 0;
    let mut following = repeat.step.next(start, today).filter(within);
    if within(&slot) && !missed {
        let data = match &series.scope {
            Some(bound) => state.databases().company(org_db, &bound.key).await?,
            None => db.clone(),
        };
        // The newest copy, or the first record when that copy was deleted.
        let mut response = data
            .query("SELECT VALUE <string> id FROM type::record($last); SELECT VALUE <string> id FROM type::record($source);")
            .bind(("last", series.last.clone()))
            .bind(("source", series.source.clone()))
            .await?
            .check()?;
        let newest: Vec<String> = response.take(0)?;
        let source: Vec<String> = response.take(1)?;
        match newest.into_iter().chain(source).next() {
            Some(record) => {
                // One key per series and date: a sweep that stops here, or a second one beside it, queues one run.
                data.query(
                    "IF type::record('automation_outbox', $key).id = NONE { \
                     CREATE type::record('automation_outbox', $key) SET model = $table, record = $record, op = $op, \
                     automation = $automation, record_after = (SELECT * FROM ONLY type::record($record)), \
                     changed = [], depth = 0, chain = [], org = $org, request_id = $request; };",
                )
                .bind(("key", format!("{}|{slot}", series.key)))
                .bind(("table", stored.model_table.clone()))
                .bind(("record", record))
                .bind(("op", OP))
                .bind(("automation", format!("{}.{}", stored.plugin, stored.name)))
                .bind(("org", org_db.to_string()))
                .bind(("request", format!("automation-{}.{}", stored.plugin, stored.name)))
                .await?
                .check()?;
                queued = 1;
            }
            // Nothing is left to make a copy of.
            None => following = None,
        }
    }
    db.query(
        "UPDATE type::record('repeat_series', $key) SET next = $following ?? next, active = $following != NONE \
         WHERE next = $slot;",
    )
    .bind(("key", series.key.clone()))
    .bind(("slot", series.next.clone()))
    .bind(("following", following.map(|day| day.to_string())))
    .await?
    .check()?;
    Ok(queued)
}

/// Make the next record of the series from the one the run is about, as the automation.
#[allow(clippy::too_many_arguments)]
pub(super) async fn copy(
    state: &AppState,
    org_db: &str,
    ctx: &PluginHostContext,
    schema: &ModelSchema,
    definition: &AutomationDef,
    repeat: &Repeat,
    known: &HashMap<String, Value>,
    subject: &Subject<'_>,
) -> Result<(), HostError> {
    let hidden = hidden_fields(ctx, &definition.model).await?;
    if let Some(name) = repeat.copy.iter().find(|name| hidden.contains(*name)) {
        return Err(HostError::Denied(format!("`{name}` cannot be copied: the automation may not read it")));
    }
    let children: Vec<&String> = repeat.copy.iter().filter(|name| schema.child(name).is_some()).collect();
    let mut get = json!({ "model": definition.model, "id": subject.record });
    if !children.is_empty() {
        get["expand"] = json!(children);
    }
    let record = kernel_command(ctx, "db::get", get).await?["data"].clone();
    let mut data = Map::new();
    for name in &repeat.copy {
        let Some(value) = record.get(name).filter(|value| !value.is_null()) else {
            continue;
        };
        let value = match schema.child(name) {
            None => value.clone(),
            Some(child) => {
                let rows = ctx
                    .models
                    .get(&child.model)
                    .and_then(|grant| grant.schema.clone())
                    .ok_or_else(|| HostError::Denied(format!("the plugin has no access to `{}`", child.model)))?;
                // What the kernel fills in for each row it fills in again.
                let kept: Vec<&str> = rows
                    .fields()
                    .filter(|field| copied(field) && field.kind.has_column())
                    .map(|field| field.name.as_str())
                    .filter(|field| *field != child.inverse_field && child.order.as_ref().is_none_or(|(order, _)| order != field))
                    .collect();
                let row = |row: &Value| -> Map<String, Value> {
                    kept.iter()
                        .filter_map(|field| Some((field.to_string(), row.get(*field).filter(|value| !value.is_null())?.clone())))
                        .collect()
                };
                json!(value.as_array().into_iter().flatten().map(row).collect::<Vec<_>>())
            }
        };
        data.insert(name.clone(), value);
    }
    let mut known = known.clone();
    known.insert("today".into(), today(state, org_db, Utc::now()).await.to_string().into());
    for (name, value) in &repeat.reset {
        data.insert(name.clone(), fill(value, &known));
    }
    if schema.fields().any(|field| {
        field.name == REPEAT_OF && field.kind == FieldType::Link && field.target.as_deref() == Some(schema.name.as_str())
    }) {
        data.insert(REPEAT_OF.into(), subject.record.into());
    }
    let made = kernel_command(ctx, "db::create", json!({ "model": definition.model, "data": data })).await?;
    let made = made["data"]["id"].as_str().ok_or_else(|| HostError::Message("the copy has no id".into()))?;

    let db = state.org(org_db).await.map_err(|error| HostError::Message(error.to_string()))?;
    db.query(
        "BEGIN;\
         LET $series = (SELECT VALUE series FROM ONLY type::record('repeat_records', $from));\
         UPSERT type::record('repeat_records', $member) SET series = $series;\
         UPDATE type::record('repeat_series', $series) SET last = $made, made += 1;\
         COMMIT;",
    )
    .bind(("from", subject.member(definition, subject.record)))
    .bind(("member", subject.member(definition, made)))
    .bind(("made", made.to_string()))
    .await?
    .check()?;
    Ok(())
}
