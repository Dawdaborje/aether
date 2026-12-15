//! The gate of a saved automation: its creator must still be able to see what it acts on.

use serde_json::{Value, json};

use crate::data_model::automations::AutomationDef;
use crate::kernel::host::automation::hidden_fields;
use crate::kernel::kernel_command;
use crate::state::AppState;

use super::AutomationError;

/// Whether `creator` is an active member who may read `record` (when given; of company `key`,
/// if the model is kept per company) and every field `when` tests. What they may change is left to the rules at the moment of the change.
pub(super) async fn may(
    state: &AppState,
    org_db: &str,
    creator: &str,
    plugin: &str,
    definition: &AutomationDef,
    record: Option<&str>,
    key: Option<&str>,
) -> Result<bool, AutomationError> {
    let other = |error: String| AutomationError::Other(error);
    let db = state.org(org_db).await.map_err(|error| other(error.to_string()))?;
    let mut response = db
        .query("SELECT VALUE is_active != false FROM org_users WHERE core_user_id = $user AND deleted_at = NONE LIMIT 1;")
        .bind(("user", creator.to_string()))
        .await?
        .check()?;
    let active: Vec<bool> = response.take(0)?;
    if active.first() != Some(&true) {
        return Ok(false);
    }
    let host = crate::plugin_manager::api::host_for_user(state, org_db, creator, plugin, "automation", "automation")
        .await;
    let host = match host {
        Ok((_, host)) => host,
        Err(error) if error.permanent => return Ok(false),
        Err(error) => return Err(other(error.message)),
    };
    // Before anything reads their roles: the ones given per company depend on which one this is.
    if let Some(schema) = host.models.get(&definition.model).and_then(|grant| grant.schema.as_deref())
        && let Some(company) = super::place::Company::of(state, org_db, schema, key).await
        && !Box::pin(company.let_in(&host)).await.map_err(|error| other(error.to_string()))?
    {
        return Ok(false);
    }
    let hidden = hidden_fields(&host, &definition.model).await.map_err(|error| other(error.to_string()))?;
    if let Some(when) = definition.body.get("when")
        && tested(when).iter().any(|field| hidden.contains(field))
    {
        return Ok(false);
    }
    let Some(record) = record else {
        return Ok(true);
    };
    let reply = kernel_command(&host, "db::get", json!({ "model": definition.model, "id": record })).await;
    Ok(reply.is_ok_and(|reply| !reply["data"].is_null()))
}

/// The record fields a `when` looks at.
fn tested(when: &Value) -> Vec<String> {
    match when {
        Value::Object(map) => map
            .iter()
            .flat_map(|(key, value)| match key.as_str() {
                "and" | "or" | "not" => tested(value),
                name => vec![name.split('.').next().unwrap_or(name).to_string()],
            })
            .collect(),
        Value::Array(items) => items.iter().flat_map(tested).collect(),
        _ => Vec::new(),
    }
}
