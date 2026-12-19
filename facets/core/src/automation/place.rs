//! Where an automation's records are: the organization's database, one company's, or the one every
//! organization shares. A run stays in the company of the record that triggered it.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use surrealdb::types::SurrealValue;

use crate::data_model::ModelSchema;
use crate::databases::Db;
use crate::kernel::host::HostError;
use crate::kernel::host::context::PluginHostContext;
use crate::kernel::host::guard::{enter_if_allowed, enter_scope};
use crate::plugin_manager::api::{host_for_user, scope_entries};
use crate::state::AppState;

use super::AutomationError;

/// The one company a saved automation belongs to.
#[derive(Debug, Clone, Deserialize, Serialize, SurrealValue)]
pub(super) struct Bound {
    pub(super) spec: String,
    pub(super) key: String,
}

impl Bound {
    /// Whether an automation so bound has anything to do in company `key`.
    pub(super) fn holds(bound: &Option<Bound>, key: Option<&str>) -> bool {
        bound.as_ref().is_none_or(|bound| key == Some(bound.key.as_str()))
    }
}

/// The company a record of a model kept per company is in.
pub(crate) struct Company {
    spec: String,
    key: String,
    /// What the plugins see as the current company.
    visited: Value,
}

impl Company {
    /// None for a model that is not kept per company.
    pub(crate) async fn of(state: &AppState, org_db: &str, schema: &ModelSchema, key: Option<&str>) -> Option<Self> {
        let (spec, key) = (schema.scope.clone()?, key?.to_string());
        // Boxed, here and below: these go through a whole plugin call, which is deep.
        let entries = Box::pin(scope_entries(state, org_db, &spec)).await;
        let visited = entries.into_iter().find(|entry| entry["key"] == key.as_str()).unwrap_or_default();
        Some(Company { spec, key, visited })
    }

    /// Serve `ctx` in this company: for what acts as the organization's own.
    pub(crate) fn enter(&self, ctx: &PluginHostContext) {
        enter_scope(&ctx.rule_cache, &self.spec, &self.key, self.visited.clone());
    }

    /// The same for a person's context, only if they are let into the company.
    pub(super) async fn let_in(&self, ctx: &PluginHostContext) -> Result<bool, HostError> {
        enter_if_allowed(ctx, &self.spec, &self.key, self.visited.clone()).await
    }

    /// Those of `people` who are let into this company: nobody else hears of its records or is given one.
    pub(crate) async fn members(&self, state: &AppState, org_db: &str, plugin: &str, people: Vec<String>) -> Vec<String> {
        let mut kept = Vec::new();
        for person in people {
            let host = Box::pin(host_for_user(state, org_db, &person, plugin, "automation", "automation")).await;
            if let Ok((_, host)) = host
                && Box::pin(self.let_in(&host)).await.unwrap_or(false)
            {
                kept.push(person);
            }
        }
        kept
    }
}

/// The database records of `schema` are in, for company `key`.
pub(crate) async fn database(
    state: &AppState,
    org_db: &str,
    schema: &ModelSchema,
    key: Option<&str>,
) -> Result<Db, AutomationError> {
    if schema.shared {
        return Ok(state.databases().shared().await?);
    }
    if schema.scope.is_none() {
        return state.org(org_db).await.map_err(|error| AutomationError::Other(error.to_string()));
    }
    let key = key.ok_or_else(|| AutomationError::Other("no company is selected: choose the company to work in".into()))?;
    Ok(state.databases().company(org_db, key).await?)
}
