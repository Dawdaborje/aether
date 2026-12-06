//! The company a person works in, as the shell shows it.
//!
//! Which companies a person may work in is the scope provider's to say (its `rule_scope_<scope>_choices` function): this
//! module only keeps what is the kernel's own, the person's remembered choice, and picks the current one from a list.

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use surrealdb::types::SurrealValue;
use thiserror::Error;

use crate::databases::Db;

#[derive(Debug, Error)]
pub enum CompanyContextError {
    #[error("database: {0}")]
    Database(String),
    #[error("company plugin is not available in this organization")]
    Unavailable,
    #[error("company not found")]
    NotFound,
    #[error("company is archived")]
    Archived,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyChoice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct PrefRow {
    company_id: Option<String>,
}

fn record_key(raw: &str) -> String {
    match raw.split_once(':') {
        Some((_, key)) => key.to_string(),
        None => raw.to_string(),
    }
}

/// The choice named by `id` (a record id or just its key).
pub fn find(choices: &[CompanyChoice], id: &str) -> Option<CompanyChoice> {
    let key = record_key(id);
    choices.iter().find(|c| record_key(&c.id) == key || c.id == id).cloned()
}

/// The person's current company: their remembered choice if they may still work there, else the default, else the first.
pub fn pick(choices: &[CompanyChoice], preferred: Option<&str>) -> Option<CompanyChoice> {
    preferred
        .and_then(|id| find(choices, id))
        .or_else(|| choices.iter().find(|c| c.is_default).cloned())
        .or_else(|| choices.first().cloned())
}

/// The company the person last chose to work in.
pub async fn preferred_id(org: &Db, user_id: &str) -> Result<Option<String>, CompanyContextError> {
    let response = match org
        .query("SELECT company_id FROM aether_user_defaults WHERE user_id = $user LIMIT 1;")
        .bind(("user", user_id.to_string()))
        .await
    {
        Ok(response) => response,
        Err(error) => {
            let message = error.to_string();
            if message.contains("does not exist") || message.contains("aether_user_defaults") {
                return Ok(None);
            }
            return Err(CompanyContextError::Database(message));
        }
    };
    let mut response = match response.check() {
        Ok(response) => response,
        Err(error) => {
            let message = error.to_string();
            if message.contains("does not exist") || message.contains("aether_user_defaults") {
                return Ok(None);
            }
            return Err(CompanyContextError::Database(message));
        }
    };
    let rows: Vec<PrefRow> = response.take(0).map_err(|e| CompanyContextError::Database(e.to_string()))?;
    Ok(rows.into_iter().next().and_then(|row| row.company_id))
}

/// Remember that the person works in `company_id`.
pub async fn remember(org: &Db, user_id: &str, company_id: &str) -> Result<(), CompanyContextError> {
    org.query(
        r#"
        UPSERT type::record("aether_user_defaults", $key) SET
            user_id = $user,
            company_id = $company,
            date_updated = time::now();
        "#,
    )
    .bind(("key", format!("u_{}", user_id.replace(':', "_"))))
    .bind(("user", user_id.to_string()))
    .bind(("company", company_id.to_string()))
    .await
    .map_err(|e| CompanyContextError::Database(e.to_string()))?
    .check()
    .map_err(|e| CompanyContextError::Database(e.to_string()))?;
    Ok(())
}

/// What the shell API answers: the companies the person may work in and the one they work in now.
pub fn overview(choices: &[CompanyChoice], current: Option<&CompanyChoice>, scope: Option<&str>) -> JsonValue {
    serde_json::json!({ "available": !choices.is_empty(), "current": current, "companies": choices, "scope": scope })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(id: &str, is_default: bool) -> CompanyChoice {
        CompanyChoice { id: id.into(), name: id.into(), is_default }
    }

    #[test]
    fn the_current_company_is_the_remembered_one_then_the_default_then_the_first() {
        let all = vec![choice("mdl_x:a", false), choice("mdl_x:b", true)];
        assert_eq!(pick(&all, Some("a")).map(|c| c.id), Some("mdl_x:a".into()));
        assert_eq!(pick(&all, Some("gone")).map(|c| c.id), Some("mdl_x:b".into()), "a company no longer allowed falls back");
        assert_eq!(pick(&all, None).map(|c| c.id), Some("mdl_x:b".into()));
        assert_eq!(pick(&[choice("mdl_x:a", false)], None).map(|c| c.id), Some("mdl_x:a".into()));
        assert!(pick(&[], Some("a")).is_none());
    }
}
