//! The databases of companies: one per company, inside its organization's namespace, named `co_<key>`.
//!
//! The company plugin announces a company; the kernel provisions its database here. What goes into it (the models of
//! plugins that keep their data per company) is the plugin installer's business, not this module's.

use thiserror::Error;

use crate::databases::{Databases, company_database_name};

const MAX_KEY: usize = 48;
const PREFIX: &str = "co_";

#[derive(Debug, Error)]
pub enum CompanyDbError {
    #[error("a company key is 1 to {MAX_KEY} lowercase letters, digits or `_`")]
    InvalidKey,
    #[error("database: {0}")]
    Database(#[from] surrealdb::Error),
    #[error("schema: {0}")]
    Schema(#[from] aether_orm::MigrationError),
    #[error("{0}")]
    Other(String),
}

/// Letters, digits and `_` only, so the key can stand unquoted in a statement.
pub fn validate_key(key: &str) -> Result<(), CompanyDbError> {
    let ok = !key.is_empty()
        && key.len() <= MAX_KEY
        && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    ok.then_some(()).ok_or(CompanyDbError::InvalidKey)
}

/// Make the database of company `key` in `org`'s namespace. Doing it again changes nothing.
pub async fn create(databases: &Databases, org: &str, key: &str) -> Result<(), CompanyDbError> {
    validate_key(key)?;
    // A session of its own: the shared ones are never moved, and the database does not exist yet to select.
    let session = databases.fresh_session();
    session.use_ns(databases.org_namespace(org)).await?;
    let database = company_database_name(key);
    session.query(format!("DEFINE DATABASE IF NOT EXISTS {database};")).await?.check()?;
    // The tables a model needs to live here: audit trail, history, sequences, chain, applied schemas.
    aether_orm::migrate_company(&session, &databases.org_namespace(org), &database).await?;
    Ok(())
}

/// Make the database of the records every organization shares (when it is not there yet), with the tables a model
/// needs to live there, as a company's database has.
pub async fn create_shared(databases: &Databases) -> Result<(), CompanyDbError> {
    let session = databases.fresh_session();
    let namespace = databases.platform_namespace();
    session.use_ns(&namespace).await?;
    let database = crate::databases::SHARED_DATABASE;
    session.query(format!("DEFINE DATABASE IF NOT EXISTS {database};")).await?.check()?;
    aether_orm::migrate_company(&session, &namespace, database).await?;
    Ok(())
}

/// Remove the database of company `key` and everything in it. Final.
pub async fn remove(databases: &Databases, org: &str, key: &str) -> Result<(), CompanyDbError> {
    validate_key(key)?;
    let session = databases.fresh_session();
    session.use_ns(databases.org_namespace(org)).await?;
    session.query(format!("REMOVE DATABASE IF EXISTS {};", company_database_name(key))).await?.check()?;
    Ok(())
}

/// The keys of the companies `org` has a database for, sorted.
pub async fn list(databases: &Databases, org: &str) -> Result<Vec<String>, CompanyDbError> {
    let session = databases.fresh_session();
    session.use_ns(databases.org_namespace(org)).await?;
    let mut response = session.query("INFO FOR NS;").await?.check()?;
    let info: Option<serde_json::Value> = response.take(0)?;
    let mut keys: Vec<String> = info
        .as_ref()
        .and_then(|info| info.get("databases"))
        .and_then(serde_json::Value::as_object)
        .map(|found| found.keys().filter_map(|name| name.strip_prefix(PREFIX).map(str::to_string)).collect())
        .unwrap_or_default();
    keys.sort();
    Ok(keys)
}

/// What the maintenance jobs walk for one organization: its own database first, then each company's. The label names
/// the database in messages and in the audit chain (`acme`, `acme/co_north`).
pub async fn all(databases: &Databases, org: &str) -> Result<Vec<(String, crate::databases::Db)>, CompanyDbError> {
    let mut found = vec![(org.to_string(), databases.org(org).await?)];
    for key in list(databases, org).await? {
        found.push((format!("{org}/{}", company_database_name(&key)), databases.company(org, &key).await?));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    async fn databases() -> Result<Databases, surrealdb::Error> {
        let connection = surrealdb::engine::any::connect("mem://").await?;
        connection.query("DEFINE NAMESPACE acme;").await?.check()?;
        Ok(Databases::new(connection, ""))
    }

    /// The embedded engine needs more stack than a test thread has (the server runs on 16 MiB workers).
    fn run<F>(test: F) -> TestResult
    where
        F: std::future::Future<Output = TestResult> + Send + 'static,
    {
        let outcome = std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(test)
                .map_err(|e| e.to_string())
        })?;
        outcome.join().map_err(|_| "the test panicked")??;
        Ok(())
    }

    #[test]
    fn a_company_gets_its_own_database_and_loses_it_on_removal() -> TestResult {
        run(async {
            let databases = databases().await?;
            create(&databases, "acme", "north").await?;
            create(&databases, "acme", "north").await?; // again: nothing changes
            create(&databases, "acme", "south").await?;
            assert_eq!(list(&databases, "acme").await?, ["north", "south"]);

            // The kernel's tables are there from the start: what a model needs, not the organization's own.
            let tables = |db: crate::databases::Db| async move {
                let mut response = db.query("INFO FOR DB;").await?.check()?;
                let info: Option<serde_json::Value> = response.take(0)?;
                Ok::<_, surrealdb::Error>(
                    info.as_ref()
                        .and_then(|i| i.get("tables"))
                        .and_then(|t| t.as_object())
                        .map(|t| t.keys().cloned().collect::<Vec<_>>())
                        .unwrap_or_default(),
                )
            };
            let north = tables(databases.company("acme", "north").await?).await?;
            for needed in ["data_access", "model_schema", "record_versions", "aether_sequence", "audit_chain_head"] {
                assert!(north.iter().any(|t| t == needed), "{needed} in {north:?}");
            }
            assert!(!north.iter().any(|t| t == "org_users"), "an organization's own tables stay out: {north:?}");

            // A table made in one company's database does not exist in the other's.
            databases.company("acme", "north").await?.query("DEFINE TABLE note;").await?.check()?;
            let south = tables(databases.company("acme", "south").await?).await?;
            assert!(!south.iter().any(|t| t == "note"), "{south:?}");

            remove(&databases, "acme", "north").await?;
            assert_eq!(list(&databases, "acme").await?, ["south"]);
            Ok(())
        })
    }

    #[test]
    fn a_key_that_could_not_stand_unquoted_is_refused() -> TestResult {
        run(async {
            let databases = databases().await?;
            for key in ["", "North", "a-b", "a b", "x; REMOVE NAMESPACE acme", &"a".repeat(49)] {
                assert!(matches!(create(&databases, "acme", key).await, Err(CompanyDbError::InvalidKey)), "{key:?}");
            }
            Ok(())
        })
    }
}
