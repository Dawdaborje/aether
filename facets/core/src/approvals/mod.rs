//! Approvals of workflow moves (docs/architecture/approvals.md). The automation outbox brings every write of a model
//! whose workflow has an approval to [`on_write`], which opens a request, starts it again when the record changed, or
//! closes it when the record moved on. [`command`] is what people do with a request; [`sweep`] is what time does.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use surrealdb::types::SurrealValue;

use crate::access::audit::{Actor, new_request_id};
use crate::data_model::rules::{Approval, ApprovalStep, RuleSet, Transition};
use crate::data_model::ModelSchema;
use crate::databases::Db;
use crate::plugin_manager::installed;
use crate::state::AppState;

mod answer;
pub mod api;
mod commands;
mod deadline;
mod notify;
mod open;
mod people;

pub use commands::command;
pub use deadline::sweep;
pub(crate) use open::on_write;

/// Why something about a request was not done.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Refusal {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Denied(String),
    /// Too late: the request or the record is no longer as it was.
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Failed(String),
}

/// What a statement `THROW`s to refuse as a [`Refusal::Conflict`].
const CONFLICT: &str = "approval-conflict: ";

impl From<surrealdb::Error> for Refusal {
    fn from(error: surrealdb::Error) -> Self {
        let text = error.to_string();
        match text.split_once(CONFLICT) {
            Some((_, why)) => Refusal::Conflict(why.trim_end_matches(['\'', '"']).to_string()),
            None => Refusal::Failed(text),
        }
    }
}

impl From<crate::automation::AutomationError> for Refusal {
    fn from(error: crate::automation::AutomationError) -> Self {
        Refusal::Failed(error.to_string())
    }
}

/// A model of an installed plugin with an approval in its workflow.
pub(crate) struct Approving {
    pub(crate) plugin: String,
    pub(crate) model: String,
    pub(crate) schema: Arc<ModelSchema>,
    rules: Arc<RuleSet>,
}

impl Approving {
    /// The workflow's state field.
    fn field(&self) -> &str {
        self.rules.workflow.as_ref().map_or("", |workflow| &workflow.field)
    }

    fn transition(&self, name: &str) -> Option<(&Transition, &Approval)> {
        let transition = self.rules.workflow.as_ref()?.transitions.iter().find(|t| t.name == name)?;
        Some((transition, transition.approval.as_ref()?))
    }
}

/// The models of the organization's enabled plugins that have an approval.
pub(crate) async fn approving(state: &AppState, org_db: &str) -> Result<Vec<Approving>, String> {
    let org = state.org(org_db).await.map_err(|error| error.to_string())?;
    let core = state.core().await.map_err(|error| error.to_string())?;
    let rows = installed::list_cached(&state.cache, org_db, &org).await.map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    for row in rows.into_iter().filter(|row| row.is_enabled) {
        // One that cannot be read now is left for the next pass; its requests wait.
        let Ok(declared) = state.plugin_runtime.declared_cached(&core, &row.plugin_name, &row.version).await else {
            continue;
        };
        for (model, rules) in &declared.rules {
            let asks = rules.workflow.iter().flat_map(|w| &w.transitions).any(|t| t.approval.is_some());
            if let (true, Some(schema)) = (asks, declared.schemas.get(model)) {
                found.push(Approving {
                    plugin: row.plugin_name.clone(),
                    model: model.clone(),
                    schema: schema.clone(),
                    rules: rules.clone(),
                });
            }
        }
    }
    Ok(found)
}

/// One approval request, as stored.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub(crate) struct Request {
    pub(crate) id: String,
    pub(crate) plugin: String,
    pub(crate) model: String,
    pub(crate) model_table: String,
    pub(crate) record: String,
    pub(crate) title: Option<String>,
    pub(crate) transition: String,
    pub(crate) requester: String,
    pub(crate) version: String,
    /// The steps that apply, as the rule file has them.
    pub(crate) steps: Vec<Value>,
    pub(crate) step: i64,
    pub(crate) step_started: String,
    pub(crate) deadline: Option<String>,
    pub(crate) state: String,
    pub(crate) reason: Option<String>,
    /// The company the record is in.
    pub(crate) scope: Option<String>,
    pub(crate) barred: Vec<String>,
    /// Who may still answer the current step.
    pub(crate) approvers: Vec<String>,
    /// Places given away in this step: `(from, to)`.
    pub(crate) handed: Vec<(String, String)>,
    /// Whose place an approver has, when not their own: `(person, origin)`.
    pub(crate) delegated: Vec<(String, String)>,
    pub(crate) escalated: bool,
    pub(crate) created_at: String,
    pub(crate) closed_at: Option<String>,
}

const COLUMNS: &str = "<string> record::id(id) AS id, plugin, model, model_table, record, title, transition, requester, \
     version, steps, step, <string> step_started AS step_started, \
     IF deadline = NONE { NONE } ELSE { <string> deadline } AS deadline, state, reason, scope, barred, approvers, \
     handed, delegated, escalated, <string> created_at AS created_at, \
     IF closed_at = NONE { NONE } ELSE { <string> closed_at } AS closed_at";

impl Request {
    fn current(&self) -> Option<ApprovalStep> {
        let step = self.steps.get(usize::try_from(self.step).ok()?)?;
        serde_json::from_value(step.clone()).ok()
    }

    fn origin(&self, person: &str) -> Option<&str> {
        self.delegated.iter().find(|(who, _)| who == person).map(|(_, origin)| origin.as_str())
    }

    /// Its model, when that still has this approval.
    fn model_in<'a>(&self, models: &'a [Approving]) -> Option<&'a Approving> {
        models.iter().find(|model| model.plugin == self.plugin && model.model == self.model && model.transition(&self.transition).is_some())
    }

    /// The record's key, without its table.
    fn key(&self) -> &str {
        self.record.split_once(':').map_or(self.record.as_str(), |(_, key)| key)
    }

    fn named(&self) -> &str {
        self.title.as_deref().filter(|title| !title.is_empty()).unwrap_or(&self.record)
    }
}

/// The requests matching `filter` (SurrealQL after `WHERE`).
async fn requests(db: &Db, filter: &str, binds: Vec<(&'static str, Value)>) -> Result<Vec<Request>, surrealdb::Error> {
    let mut query = db.query(format!("SELECT {COLUMNS} FROM approval_requests WHERE {filter};"));
    for bind in binds {
        query = query.bind(bind);
    }
    query.await?.check()?.take(0)
}

async fn request(db: &Db, id: &str) -> Result<Request, Refusal> {
    requests(db, "id = type::record('approval_requests', $id)", vec![("id", id.into())])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| Refusal::NotFound("there is no such approval request".into()))
}

/// What happened, for the audit log.
struct Event<'a> {
    name: &'static str,
    actor: &'a Actor,
    plugin: &'a str,
    detail: Value,
}

/// Run `body` (which must `LET $rows = …;`, the rows it wrote) with its audit row as one statement, so both happen or
/// neither does; no rows, no audit row. Tried again when another write got in between.
async fn audited(db: &Db, event: Event<'_>, body: &str, binds: &[(&'static str, Value)]) -> Result<Vec<Value>, Refusal> {
    let sql = format!(
        "{{ {body} \
         IF array::len($rows) > 0 {{ CREATE data_access SET request_id = $__request, actor_type = $__actor_type, \
         actor_id = $__actor, plugin = $__plugin, function_name = 'approval', model = 'approval_requests', \
         table_name = 'approval_requests', operation = $__event, record_ids = $rows.map(|$r| $r.id), \
         record_count = array::len($rows), statement = $__detail; }}; \
         RETURN $rows.map(|$r| <string> $r.id); }};"
    );
    let request = new_request_id();
    let mut attempt = 0;
    loop {
        let mut query = db
            .query(sql.clone())
            .bind(("__request", request.clone()))
            .bind(("__actor_type", event.actor.kind().to_string()))
            .bind(("__actor", event.actor.id().map(str::to_string)))
            .bind(("__plugin", event.plugin.to_string()))
            .bind(("__event", event.name.to_string()))
            .bind(("__detail", event.detail.to_string()));
        for (name, value) in binds {
            query = query.bind((*name, value.clone()));
        }
        match query.await.and_then(|response| response.check()) {
            Ok(mut response) => return Ok(response.take(0)?),
            Err(error) if attempt < 8 && error.to_string().contains("can be retried") => {
                attempt += 1;
                tokio::time::sleep(std::time::Duration::from_millis(10 * attempt)).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// The kernel itself, for what no person did.
fn kernel() -> Actor {
    Actor::System(crate::kernel::host::guard::APPROVAL_ACTOR.into())
}

/// Tell open pages that something about this record's approvals changed.
fn changed(state: &AppState, org_db: &str, request: &Request) {
    use crate::notifications::{HubMessage, UiEvent};
    state.notifications.publish(
        org_db,
        HubMessage::Event(Arc::new(UiEvent {
            plugin: "approvals".into(),
            event: "approvals".into(),
            payload: json!({ "plugin": request.plugin, "model": request.model, "id": request.record }),
        })),
    );
}

/// The current values of the record, as stored; null when it is gone.
async fn stored(data: &Db, record: &str) -> Result<Value, surrealdb::Error> {
    let mut response = data
        .query("SELECT * FROM type::record($record);")
        .bind(("record", record.to_string()))
        .await?
        .check()?;
    let rows: Vec<Value> = response.take(0)?;
    Ok(rows.into_iter().next().unwrap_or_default())
}

/// A record with an approval, and where it is: the organization's database has the requests, `data` the record.
struct Case<'a> {
    state: &'a AppState,
    org_db: &'a str,
    model: &'a Approving,
    scope: Option<String>,
    org: Db,
    data: Db,
    /// When this happens, for deadlines.
    now: chrono::DateTime<chrono::Utc>,
}

impl<'a> Case<'a> {
    async fn of(state: &'a AppState, org_db: &'a str, model: &'a Approving, scope: Option<String>) -> Result<Self, Refusal> {
        let org = state.org(org_db).await.map_err(|error| Refusal::Failed(error.to_string()))?;
        let data = crate::automation::place::database(state, org_db, &model.schema, scope.as_deref()).await?;
        Ok(Self { state, org_db, model, scope, org, data, now: chrono::Utc::now() })
    }

    /// What an answer is bound to: the newest history version when the model keeps every field's history, else a hash of
    /// the stored field values. Writing the same values again changes neither.
    async fn version(&self, record: &str, stored: &Value) -> Result<String, surrealdb::Error> {
        if self.model.schema.history.as_ref().is_none_or(|keep| keep.field_ids.is_some()) {
            return Ok(people::version_of(&self.model.schema, stored));
        }
        let mut response = self
            .data
            .query(
                "SELECT VALUE seq FROM record_versions WHERE model_id = $table AND record_key = <string> record::id(type::record($record)) \
                 ORDER BY seq DESC LIMIT 1;",
            )
            .bind(("table", self.model.schema.table.clone()))
            .bind(("record", record.to_string()))
            .await?
            .check()?;
        let newest: Vec<i64> = response.take(0)?;
        Ok(format!("v{}", newest.first().copied().unwrap_or(0)))
    }
}
