//! From the write outbox to the run log and the job queue. Every step can be repeated: the run has
//! one id per automation and write, the job one unique key, and the outbox row goes last.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use surrealdb::types::SurrealValue;

use crate::data_model::automations::{AutomationDef, Trigger};
use crate::data_model::ModelSchema;
use crate::data_model::query::{Filter, compile_filter};
use crate::kernel::PluginHostContext;
use crate::scheduler::queue::{self, NewJob};
use crate::state::AppState;

use super::place::{Bound, Company};
use super::{AutomationError, KIND, MAX_DEPTH, setting, variables};

#[derive(Debug, Deserialize, SurrealValue)]
pub(crate) struct Row {
    pub(crate) key: String,
    pub(crate) record: String,
    pub(crate) op: String,
    /// The table.
    pub(crate) model: String,
    pub(crate) record_before: Option<Value>,
    pub(crate) record_after: Option<Value>,
    /// Columns.
    pub(crate) changed: Vec<String>,
    pub(crate) actor: Option<String>,
    pub(crate) on_behalf_of: Option<String>,
    /// The request the write was part of, as in `data_access`.
    pub(crate) request_id: Option<String>,
    depth: i64,
    chain: Vec<String>,
    /// The one automation a manual run is for.
    automation: Option<String>,
    /// The company whose database the row was found in.
    pub(crate) scope: Option<String>,
}

impl Row {
    /// A record as it is now, for a dry run.
    pub(super) fn preview(record: String, model: String, snapshot: Option<Value>, actor: String) -> Self {
        Row {
            key: String::new(),
            record,
            op: "create".into(),
            model,
            record_before: None,
            record_after: snapshot,
            changed: Vec::new(),
            actor: Some(actor),
            on_behalf_of: None,
            request_id: None,
            depth: 0,
            chain: Vec::new(),
            automation: None,
            scope: None,
        }
    }

    /// As a run keeps it.
    pub(super) fn trigger(&self) -> Value {
        json!({ "record_before": self.record_before, "record_after": self.record_after, "actor": self.actor })
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
pub(super) struct Stored {
    pub(super) plugin: String,
    pub(super) name: String,
    pub(super) model: String,
    pub(super) model_table: String,
    pub(super) version: String,
    pub(super) body: Value,
    pub(super) creator: Option<String>,
    pub(super) scope: Option<Bound>,
}

/// Why a run is written down and not queued.
type Held = Option<(&'static str, String)>;

/// Queue the runs the oldest `limit` outbox rows of each data database call for. Answers how many rows were dealt with.
pub async fn drain(state: &AppState, org_db: &str, limit: usize) -> Result<usize, AutomationError> {
    let db = state.org(org_db).await.map_err(|error| AutomationError::Other(error.to_string()))?;
    let mut response = db
        .query(
            "SELECT plugin, name, model, model_table, version, body, creator, scope FROM automation_definitions WHERE active = true ORDER BY plugin, name;\
             SELECT VALUE [plugin, name] FROM automation_state WHERE enabled = false;",
        )
        .await?
        .check()?;
    let definitions: Vec<Stored> = response.take(0)?;
    let off: Vec<(String, String)> = response.take(1)?;
    let off: HashSet<(String, String)> = off.into_iter().collect();

    let approving = crate::approvals::approving(state, org_db).await.map_err(AutomationError::Other)?;
    let elsewhere = approving.iter().any(|model| model.schema.scope.is_some() || model.schema.shared);
    let mut places = vec![(None, db, "")];
    // shortcut: with any automation or approval, every pass lists the companies and asks each for rows; keep a
    // note of which have some when an organization has many companies.
    if !definitions.is_empty() || elsewhere {
        let databases = state.databases();
        let keys = crate::company_db::list(databases, org_db).await.map_err(|error| AutomationError::Other(error.to_string()))?;
        for key in keys {
            let company = databases.company(org_db, &key).await?;
            places.push((Some(key), company, ""));
        }
        places.push((None, databases.shared().await?, "WHERE org = $org "));
    }

    let mut hosts: HashMap<(String, Option<String>), Option<PluginHostContext>> = HashMap::new();
    let mut done = 0;
    for (scope, data, mine) in places {
        let found = data
            .query(format!(
                "SELECT <string> record::id(id) AS key, record, op, model, record_before, record_after, changed, \
                 actor, on_behalf_of, request_id, depth, chain, automation, created_at FROM automation_outbox {mine}ORDER BY created_at LIMIT $limit;"
            ))
            .bind(("org", org_db.to_string()))
            .bind(("limit", limit as i64))
            .await
            .and_then(|response| response.check());
        let rows: Vec<Row> = match found {
            Ok(mut response) => response.take(0)?,
            // Nothing was ever written there.
            Err(error) if error.to_string().contains("does not exist") => continue,
            Err(error) => return Err(error.into()),
        };
        'rows: for mut row in rows {
            row.scope.clone_from(&scope);
            // Boxed: opening a request calls plugins (who is in a company), which is deep.
            if let Some(model) = approving.iter().find(|model| model.schema.table == row.model) {
                // One that cannot be handled now waits for the next pass, and holds nobody else up.
                if let Err(error) = Box::pin(crate::approvals::on_write(state, org_db, model, &row)).await {
                    log::warn!("{org_db}: the approval of {} waits: {error}", row.record);
                    continue 'rows;
                }
            }
            for stored in definitions.iter().filter(|stored| {
                stored.model_table == row.model
                    && row.automation.as_ref().is_none_or(|only| *only == format!("{}.{}", stored.plugin, stored.name))
            }) {
                if off.contains(&(stored.plugin.clone(), stored.name.clone()))
                    || !Bound::holds(&stored.scope, scope.as_deref())
                {
                    continue;
                }
                let of = (stored.plugin.clone(), scope.clone());
                if !hosts.contains_key(&of) {
                    let host = crate::plugin_manager::api::host_for_automation(
                        state,
                        org_db,
                        &stored.plugin,
                        "automation",
                        &format!("automation-{}", row.key),
                    )
                    .await;
                    match host {
                        Ok((_, host)) => hosts.insert(of.clone(), Some(host)),
                        // Disabled or gone: its automations are off with it.
                        Err(error) if error.permanent => hosts.insert(of.clone(), None),
                        // Busy: the row waits for the next pass.
                        Err(error) => {
                            log::warn!("{org_db}: automations of `{}` wait: {}", stored.plugin, error.message);
                            continue 'rows;
                        }
                    };
                }
                let Some(host) = hosts.get(&of).and_then(Option::as_ref) else {
                    continue;
                };
                Box::pin(dispatch(state, org_db, host, stored, &row)).await?;
            }
            data.query("DELETE type::record('automation_outbox', $key);")
                .bind(("key", row.key.clone()))
                .await?
                .check()?;
            done += 1;
        }
    }
    Ok(done)
}

/// Whether one automation answers one write, and if so its run.
async fn dispatch(
    state: &AppState,
    org_db: &str,
    host: &PluginHostContext,
    stored: &Stored,
    row: &Row,
) -> Result<(), AutomationError> {
    let Some(schema) = host.models.get(&stored.model).and_then(|grant| grant.schema.as_deref()) else {
        log::warn!("{org_db}: automation {}.{}: no model `{}`", stored.plugin, stored.name, stored.model);
        return Ok(());
    };
    let definition = AutomationDef::stored(&stored.model, &stored.model_table, &stored.version, stored.body.clone())
        .map_err(AutomationError::Other)?;
    // The next copy of a series that has started: neither `on` nor `when` is asked again.
    let repeating = row.op == super::repeat::OP && definition.repeat().is_some();
    let triggered = repeating || definition.on.iter().any(|trigger| match trigger {
        Trigger::Create => row.op == "create",
        Trigger::Delete => row.op == "delete",
        Trigger::Update { fields } => {
            row.op == "update"
                && (fields.is_empty()
                    || fields.iter().any(|field| {
                        schema.column_id(field).is_ok_and(|column| row.changed.iter().any(|c| c == column))
                    }))
        }
        Trigger::Manual => row.op == "manual",
        Trigger::Schedule { .. } => row.op == "schedule",
    });
    if !triggered {
        return Ok(());
    }
    if let Some(company) = Company::of(state, org_db, schema, row.scope.as_deref()).await {
        company.enter(host);
    }
    // A saved automation answers only for records its creator may see, decided before `when`
    // so that whether it matched tells them nothing.
    if let Some(creator) = &stored.creator
        && !Box::pin(super::creator::may(state, org_db, creator, &stored.plugin, &definition, Some(&row.record), row.scope.as_deref())).await?
    {
        return Ok(());
    }
    let data = super::place::database(state, org_db, schema, row.scope.as_deref()).await?;
    let condition = match matches(&data, schema, &definition, row).await {
        _ if repeating => None,
        Ok(false) => return Ok(()),
        Ok(true) => None,
        Err(problem) => Some(("refused", format!("when: {problem}"))),
    };

    // What one chain of automations may not do twice: the same automation on the same record in the same state.
    let seen = repeat_key(&definition, &stored.plugin, row);
    let max_depth = setting(state, org_db, "automation.max_depth", MAX_DEPTH).await.clamp(0, MAX_DEPTH);
    let held: Held = if row.depth >= max_depth {
        Some(("skipped", "depth".into()))
    } else if row.chain.contains(&seen) {
        Some(("skipped", "loop".into()))
    } else if condition.is_some() {
        condition
    // A refused copy would be missing for good; a series makes at most one a day.
    } else if !repeating && rate_spent(state, org_db, host).await? {
        Some(("refused", "rate".into()))
    } else {
        None
    };

    let id = format!("{}.{}.{}", stored.plugin, stored.name, row.key);
    let (outcome, error) = match &held {
        Some((outcome, error)) => (*outcome, Some(error.clone())),
        None => ("queued", None),
    };
    let mut chain = row.chain.clone();
    chain.push(seen);
    let run = json!({
        "plugin": stored.plugin,
        "name": stored.name,
        "version": stored.version,
        "outcome": outcome,
        "error": error,
        "record": row.record,
        "scope": row.scope,
        "trigger": {
            "kind": row.op, "outbox": row.key, "record_before": row.record_before,
            "record_after": row.record_after, "actor": row.actor,
        },
        "actions": [],
        "on_behalf_of": row.on_behalf_of,
        "depth": row.depth,
        "chain": chain,
    });
    // Absent fields are left out: the database distinguishes "absent" from `null`.
    let run = without_nulls(run);
    let mut response = host
        .db
        .query(
            "IF type::record('automation_runs', $id).id = NONE { CREATE type::record('automation_runs', $id) CONTENT $run; };\
             SELECT VALUE outcome FROM type::record('automation_runs', $id);",
        )
        .bind(("id", id.clone()))
        .bind(("run", run))
        .await?
        .check()?;
    let now: Vec<String> = response.take(1)?;
    if now.first().map(String::as_str) != Some("queued") {
        return Ok(());
    }
    let mut job = NewJob::new(KIND, "default");
    job.plugin = Some(stored.plugin.clone());
    job.payload = Some(json!({ "run": id }));
    job.unique_key = Some(format!("auto:{}.{}:{}", stored.plugin, stored.name, row.key));
    queue::enqueue(&host.db, job).await?;
    Ok(())
}

/// Whether `when` holds for the record as the write left it (as it was, for a removal).
pub(super) async fn matches(
    data: &crate::databases::Db,
    schema: &ModelSchema,
    definition: &AutomationDef,
    row: &Row,
) -> Result<bool, String> {
    let Some(Value::Object(when)) = definition.body.get("when") else {
        return Ok(true);
    };
    let known = variables(
        schema,
        row.record_before.as_ref(),
        row.record_after.as_ref(),
        row.actor.as_deref(),
    );
    let snapshot = row.record_after.clone().or_else(|| row.record_before.clone()).unwrap_or_else(|| json!({}));
    holds(data, schema, when, &known, snapshot).await
}

/// Whether a stored record matches `when`, its `$variables` standing for `known`.
pub(crate) async fn holds(
    data: &crate::databases::Db,
    schema: &ModelSchema,
    when: &serde_json::Map<String, Value>,
    known: &HashMap<String, Value>,
    snapshot: Value,
) -> Result<bool, String> {
    let filter = Filter::parse(when).map_err(|error| error.to_string())?;
    let filter = crate::data_model::rules::bind(filter, known);
    // Nothing matches a comparison with a variable that has no value.
    if filter == Filter::Never {
        return Ok(false);
    }
    let compiled = compile_filter(&filter, schema, "w").map_err(|error| error.to_string())?;
    if compiled.sql.is_empty() {
        return Ok(true);
    }
    let mut query = data
        .query(format!("SELECT VALUE true FROM [$snapshot] WHERE {} LIMIT 1;", compiled.sql))
        .bind(("snapshot", snapshot));
    for (name, value) in compiled.binds {
        query = query.bind((name, value));
    }
    let mut response = query.await.and_then(|response| response.check()).map_err(|error| error.to_string())?;
    let found: Vec<bool> = response.take(0).map_err(|error| error.to_string())?;
    Ok(!found.is_empty())
}

fn repeat_key(definition: &AutomationDef, plugin: &str, row: &Row) -> String {
    let after = row.record_after.as_ref().map(Value::to_string).unwrap_or_default();
    let hash: String = Sha256::digest(after.as_bytes())
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{plugin}.{}|{}|{hash}", definition.name, row.record)
}

/// Whether the organization has had its runs for this hour.
async fn rate_spent(state: &AppState, org_db: &str, host: &PluginHostContext) -> Result<bool, AutomationError> {
    let max = setting(state, org_db, "automation.max_per_hour", 1000).await;
    let mut response = host
        .db
        .query("SELECT VALUE count() FROM automation_runs WHERE queued_at > time::now() - 1h AND outcome NOT IN ['skipped', 'refused'] GROUP ALL;")
        .await?
        .check()?;
    let count: Vec<i64> = response.take(0)?;
    Ok(count.first().copied().unwrap_or(0) >= max)
}

fn without_nulls(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(_, value)| !value.is_null())
                .map(|(key, value)| (key, without_nulls(value)))
                .collect(),
        ),
        other => other,
    }
}
