//! Automations at run time (docs/architecture/automation.md): [`drain`] turns the outbox into run
//! log entries and jobs, [`run`] carries one job out as the automation.

use std::collections::HashMap;

use serde_json::Value;

use crate::data_model::ModelSchema;
use crate::scheduler::worker::number_setting;
use crate::state::AppState;
use crate::tenancy::OrgRef;

mod commands;
mod creator;
pub(crate) mod place;
pub(crate) mod dispatch;
mod repeat;
pub(crate) mod run;
mod schedule;
mod sources;

pub use commands::command;
pub use dispatch::drain;
pub(crate) use dispatch::Row as OutboxRow;
pub use run::run;
pub use schedule::schedule;

/// The job kind of one automation run.
pub const KIND: &str = "automation";

/// The deepest a chain of automations may go, whatever the setting says.
const MAX_DEPTH: i64 = 4;

#[derive(Debug, thiserror::Error)]
pub enum AutomationError {
    #[error("database error: {0}")]
    Db(#[from] surrealdb::Error),
    #[error(transparent)]
    Queue(#[from] crate::scheduler::queue::QueueError),
    #[error("{0}")]
    Other(String),
}

async fn setting(state: &AppState, org_db: &str, key: &str, default: i64) -> i64 {
    let org = OrgRef { slug: org_db.to_string(), db_name: org_db.to_string() };
    number_setting(state, &org, key, default).await
}

/// What `$record.<field>`, `$old.<field>`, `$now` and `$actor` stand for in one run.
pub(crate) fn variables(
    schema: &ModelSchema,
    before: Option<&Value>,
    after: Option<&Value>,
    actor: Option<&str>,
) -> HashMap<String, Value> {
    let mut known = HashMap::new();
    // A deleted record is only there as it was.
    for (prefix, row) in [("record", after.or(before)), ("old", before)] {
        let Some(Value::Object(fields)) = row.map(|row| schema.decode(row)) else {
            continue;
        };
        for (name, value) in fields {
            known.insert(format!("{prefix}.{name}"), value);
        }
    }
    known.insert("now".into(), chrono::Utc::now().to_rfc3339().into());
    if let Some(actor) = actor {
        known.insert("actor".into(), actor.into());
    }
    known
}

/// `value` with every `$…` text replaced by what it stands for (null when it stands for nothing);
/// `$$x` is the text `$x`.
fn fill(value: &Value, known: &HashMap<String, Value>) -> Value {
    match value {
        Value::String(text) if text.starts_with("$$") => Value::String(text[1..].to_string()),
        Value::String(text) => match text.strip_prefix('$') {
            Some(name) => known.get(name).cloned().unwrap_or(Value::Null),
            None => value.clone(),
        },
        Value::Array(items) => items.iter().map(|item| fill(item, known)).collect(),
        Value::Object(map) => map.iter().map(|(key, item)| (key.clone(), fill(item, known))).collect(),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_are_filled_in_and_a_doubled_dollar_stays_text() {
        let known = HashMap::from([("record.title".to_string(), json!("one"))]);
        assert_eq!(
            fill(&json!({ "a": "$record.title", "b": "$$5", "c": ["$record.gone", 2] }), &known),
            json!({ "a": "one", "b": "$5", "c": [null, 2] })
        );
    }
}
