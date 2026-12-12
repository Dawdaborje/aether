//! Which models live in a company's database, and putting their tables there.
//!
//! A plugin that keeps its data per company (`[data] isolation = "<plugin>.<scope>"`, stored with its catalog entry)
//! has those models in the database of each company instead of the organization's. Installing or upgrading the plugin
//! applies them to every company's database; a new company gets them for every installed plugin.

use serde_json::Value;
use surrealdb::{Surreal, engine::any::Any as Client};

use crate::company_db;
use crate::data_model::{ModelDef, apply};
use crate::databases::Databases;

use super::models::plugin_def::PluginDataDef;

#[derive(Debug, thiserror::Error)]
pub enum CompanyModelsError {
    #[error("database: {0}")]
    Database(#[from] surrealdb::Error),
    #[error("{0}")]
    Apply(#[from] apply::ApplyError),
    #[error("{0}")]
    Company(#[from] company_db::CompanyDbError),
}

/// What the catalog says about `plugin`'s data (`[data]`); none for an organization-wide plugin or an entry written
/// before the catalog kept it.
pub async fn data_of(core: &Surreal<Client>, plugin: &str, version: &str) -> Result<Option<PluginDataDef>, CompanyModelsError> {
    let mut response = core
        .query("SELECT VALUE data FROM plugins WHERE name = $name AND version = $version LIMIT 1;")
        .bind(("name", plugin.to_string()))
        .bind(("version", version.to_string()))
        .await?
        .check()?;
    let found: Vec<Option<Value>> = response.take(0)?;
    Ok(found.into_iter().next().flatten().and_then(|value| serde_json::from_value(value).ok()))
}

/// `defs` split into the models kept for the whole organization and those kept per company.
/// Models every organization shares are in neither: see [`platform_models`].
pub fn split(data: Option<&PluginDataDef>, defs: Vec<ModelDef>) -> (Vec<ModelDef>, Vec<ModelDef>) {
    defs.into_iter()
        .filter(|def| data.is_none_or(|data| !data.shared(&def.name)))
        .partition(|def| data.is_none_or(|data| data.scope_of(&def.name).is_none()))
}

/// The models of `defs` every organization shares (`isolation = "platform"`).
pub fn platform_models(data: Option<&PluginDataDef>, defs: &[ModelDef]) -> Vec<ModelDef> {
    defs.iter().filter(|def| data.is_some_and(|data| data.shared(&def.name))).cloned().collect()
}

/// Apply `defs` (the models of `plugin` every organization shares) to the platform's shared database, making it first
/// when it is not there. Organizations' added fields do not reach these tables.
pub async fn apply_to_platform(databases: &Databases, plugin: &str, defs: &[ModelDef]) -> Result<(), CompanyModelsError> {
    if defs.is_empty() {
        return Ok(());
    }
    company_db::create_shared(databases).await?;
    let shared = databases.shared().await?;
    let plans = apply::plan_models_in(&shared, &shared, plugin, defs).await?;
    apply::apply_plans(&shared, &plans).await?;
    Ok(())
}

/// Give the tables of `defs` that `data` keeps per person (`isolation = "user"`) their hidden owner column, indexed. Safe
/// to run again; a table that already has it is left alone.
pub async fn define_owner_columns(db: &Surreal<Client>, data: Option<&PluginDataDef>, defs: &[ModelDef]) -> Result<(), surrealdb::Error> {
    let Some(data) = data else {
        return Ok(());
    };
    let column = crate::data_model::OWNER_COLUMN;
    let mut sql = String::new();
    for def in defs.iter().filter(|def| data.owned(&def.name)) {
        let Some(table) = def.model_id.as_deref().filter(|table| ident(table).is_ok()) else {
            continue;
        };
        sql.push_str(&format!(
            "DEFINE FIELD IF NOT EXISTS {column} ON TABLE {table} TYPE option<string>; \
             DEFINE INDEX IF NOT EXISTS ix_{column} ON TABLE {table} FIELDS {column};"
        ));
    }
    if !sql.is_empty() {
        db.query(sql).await?.check()?;
    }
    Ok(())
}

/// Apply `defs` (the company models of `plugin`) to the database of every company of `org`. `organization` is the
/// organization's database, whose customizations the tables take.
pub async fn apply_to_companies(
    databases: &Databases,
    org: &str,
    organization: &Surreal<Client>,
    plugin: &str,
    defs: &[ModelDef],
) -> Result<(), CompanyModelsError> {
    if defs.is_empty() {
        return Ok(());
    }
    for key in company_db::list(databases, org).await? {
        let company = databases.company(org, &key).await?;
        let plans = apply::plan_models_in(organization, &company, plugin, defs).await?;
        apply::apply_plans(&company, &plans).await?;
    }
    Ok(())
}

/// What applying `defs` (a plugin's models, the version `base` of it) would do to `org`: the organization-wide models
/// on its database, the per-company ones on each company's. Each plan is labelled with where it applies (the
/// organization, or `<org>/co_<key>`).
pub async fn plan_for_organization(
    databases: &Databases,
    core: &Surreal<Client>,
    org: &str,
    plugin: &str,
    base: &str,
    defs: &[ModelDef],
) -> Result<Vec<(String, Vec<(apply::Plan, Option<apply::AppliedModel>)>)>, CompanyModelsError> {
    let organization = databases.org(org).await?;
    let data = data_of(core, plugin, base).await?;
    let (org_defs, scoped) = split(data.as_ref(), defs.to_vec());
    let mut plans = vec![(org.to_string(), apply::plan_models(&organization, plugin, &org_defs).await?)];
    let shared_defs = platform_models(data.as_ref(), defs);
    if !shared_defs.is_empty() {
        company_db::create_shared(databases).await?;
        let shared = databases.shared().await?;
        plans.push(("platform".to_string(), apply::plan_models_in(&shared, &shared, plugin, &shared_defs).await?));
    }
    if !scoped.is_empty() {
        for key in company_db::list(databases, org).await? {
            let company = databases.company(org, &key).await?;
            let label = format!("{org}/{}", crate::databases::company_database_name(&key));
            plans.push((label, apply::plan_models_in(&organization, &company, plugin, &scoped).await?));
        }
    }
    Ok(plans)
}

/// Make company `key`'s database (when it is not there yet) and put in it the company models of every plugin installed
/// in `org`.
pub async fn provision(databases: &Databases, core: &Surreal<Client>, org: &str, key: &str) -> Result<(), CompanyModelsError> {
    company_db::create(databases, org, key).await?;
    let organization = databases.org(org).await?;
    let company = databases.company(org, key).await?;
    let mut response = organization.query("SELECT plugin_name, version FROM installed_plugins;").await?.check()?;
    let installed: Vec<Value> = response.take(0)?;
    let mut plans = Vec::new();
    for row in installed {
        let (Some(name), Some(version)) = (
            row.get("plugin_name").and_then(Value::as_str),
            row.get("version").and_then(Value::as_str),
        ) else {
            continue;
        };
        let Some(data) = data_of(core, name, version).await? else {
            continue;
        };
        let defs = super::model_edit::models_of_version(core, name, version)
            .await
            .map_err(|error| CompanyModelsError::Company(company_db::CompanyDbError::Other(error.to_string())))?;
        let (_, scoped) = split(Some(&data), defs);
        if scoped.is_empty() {
            continue;
        }
        plans.extend(apply::plan_models_in(&organization, &company, name, &scoped).await?);
    }
    // All of it at once, indexes built in the background: one by one, a company with the ERP took half a minute.
    apply::apply_plans_at_once(&company, &plans).await?;
    Ok(())
}

// --- moving records out of the `_scope` column ----------------------------------------------------------------

/// One table of one company, as moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub company: String,
    pub table: String,
    pub rows: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum ScopeMoveError {
    #[error("{0}")]
    Refused(String),
    #[error("database: {0}")]
    Database(#[from] surrealdb::Error),
    #[error("{0}")]
    Models(#[from] CompanyModelsError),
    #[error("{0}")]
    Company(#[from] company_db::CompanyDbError),
}

fn refuse<T>(message: impl Into<String>) -> Result<T, ScopeMoveError> {
    Err(ScopeMoveError::Refused(message.into()))
}

/// The record `company_storage:current` says the records were moved into company databases.
const MARKER: &str = "company_storage:current";
const BATCH: usize = 500;

/// A model kept per company, with the edge tables its records have.
struct Scoped {
    table: String,
    edges: Vec<String>,
}

async fn scoped_tables(core: &Surreal<Client>, organization: &Surreal<Client>) -> Result<Vec<Scoped>, ScopeMoveError> {
    let mut response = organization.query("SELECT plugin_name, version FROM installed_plugins;").await?.check()?;
    let installed: Vec<Value> = response.take(0)?;
    let mut found = Vec::new();
    for row in installed {
        let (Some(name), Some(version)) =
            (row.get("plugin_name").and_then(Value::as_str), row.get("version").and_then(Value::as_str))
        else {
            continue;
        };
        let Some(data) = data_of(core, name, version).await? else {
            continue;
        };
        let defs = super::model_edit::models_of_version(core, name, version)
            .await
            .map_err(|error| ScopeMoveError::Refused(format!("{name}: {error}")))?;
        for def in split(Some(&data), defs).1 {
            let table = def.model_id.clone().unwrap_or_default();
            let mut response = organization
                .query("SELECT VALUE snapshot FROM model_schema WHERE model_id = $table AND snapshot.extension != true;")
                .bind(("table", table.clone()))
                .await?
                .check()?;
            let snapshots: Vec<Value> = response.take(0)?;
            let edges = snapshots
                .into_iter()
                .next()
                .and_then(|snapshot| serde_json::from_value::<apply::AppliedModel>(snapshot).ok())
                .map(|snapshot| snapshot.edges.into_iter().collect())
                .unwrap_or_default();
            found.push(Scoped { table, edges });
        }
    }
    Ok(found)
}

/// How many records of `table` each scope holds in the organization's database (`None`: unmarked). A table the
/// organization does not have holds none.
async fn groups(organization: &Surreal<Client>, table: &str) -> Result<Vec<(Option<String>, u64)>, ScopeMoveError> {
    let response = organization
        .query(format!("SELECT _scope AS key, count() AS n FROM {table} GROUP BY _scope;"))
        .await
        .and_then(|response| response.check());
    let mut response = match response {
        Ok(response) => response,
        Err(error) if error.is_not_found() => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let rows: Vec<Value> = response.take(0)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.get("key").and_then(Value::as_str).map(str::to_string),
                row.get("n").and_then(Value::as_u64).unwrap_or(0),
            )
        })
        .collect())
}

fn condition(key: &Option<String>) -> &'static str {
    if key.is_some() { "_scope = $key" } else { "_scope IS NONE" }
}

/// A table name that can stand unquoted in a statement.
fn ident(name: &str) -> Result<&str, ScopeMoveError> {
    let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok { Ok(name) } else { refuse(format!("`{name}` is not a table name")) }
}

/// Copy `select` (a query naming `$key`) from `from` into `into`, a batch at a time, typed values and ids intact.
async fn copy(
    from: &Surreal<Client>,
    into: &Surreal<Client>,
    table: &str,
    select: &str,
    key: &Option<String>,
    relation: bool,
) -> Result<(), ScopeMoveError> {
    let name = ident(table)?;
    let mut start = 0usize;
    loop {
        let mut query = from.query(format!("{select} ORDER BY id LIMIT {BATCH} START {start};"));
        if let Some(key) = key {
            query = query.bind(("key", key.clone()));
        }
        let rows: Vec<surrealdb::types::Value> = query.bind(("table", table.to_string())).await?.check()?.take(0)?;
        if rows.is_empty() {
            return Ok(());
        }
        let count = rows.len();
        let target = if relation { format!("INSERT RELATION INTO {name} $rows") } else { format!("INSERT INTO {name} $rows") };
        into.query(target).bind(("rows", rows)).await?.check()?;
        if count < BATCH {
            return Ok(());
        }
        start += BATCH;
    }
}

/// Move the records of every model kept per company out of the organization's database (where the `_scope` column
/// said whose they were) into the database of their company. Nothing is deleted: the old rows stay until
/// [`finish_scopes`]. Records with no company go to `default_company`. A failure removes the company databases this
/// run made.
pub async fn migrate_scopes(
    databases: &Databases,
    org: &str,
    default_company: Option<&str>,
) -> Result<Vec<Moved>, ScopeMoveError> {
    let core = databases.platform().await?;
    let organization = databases.org(org).await?;
    let marked: Option<Value> = organization
        .query(format!("SELECT * FROM {MARKER};"))
        .await
        .and_then(|response| response.check())
        .ok()
        .and_then(|mut response| response.take::<Vec<Value>>(0).ok())
        .and_then(|rows| rows.into_iter().next());
    if marked.is_some() {
        return refuse("this organization's records are already in company databases; `--finish-scopes` removes the old ones");
    }
    if let Some(key) = default_company {
        company_db::validate_key(key).map_err(CompanyModelsError::from)?;
    }

    // Everything is found out before anything is written.
    let tables = scoped_tables(&core, &organization).await?;
    let mut plan: Vec<(&Scoped, Option<String>, u64)> = Vec::new();
    for table in &tables {
        for (key, rows) in groups(&organization, &table.table).await? {
            if key.is_none() && default_company.is_none() {
                return refuse(format!(
                    "{rows} record(s) of `{}` belong to no company: name the company they go to with --default-company",
                    table.table
                ));
            }
            plan.push((table, key, rows));
        }
    }
    let target = |key: &Option<String>| key.clone().or_else(|| default_company.map(str::to_string)).unwrap_or_default();

    let existing: std::collections::BTreeSet<String> = company_db::list(databases, org).await?.into_iter().collect();
    let mut made = Vec::new();
    let outcome: Result<Vec<Moved>, ScopeMoveError> = async {
        let mut moved: Vec<Moved> = Vec::new();
        for (table, key, rows) in &plan {
            let company_key = target(key);
            if !existing.contains(&company_key) && !made.contains(&company_key) {
                made.push(company_key.clone());
            }
            provision(databases, &core, org, &company_key).await?;
            let company = databases.company(org, &company_key).await?;
            let tables_of_company = {
                let mut response = company
                    .query(format!("SELECT count() AS n FROM {} GROUP ALL;", table.table))
                    .await
                    .and_then(|response| response.check())?;
                let found: Vec<Value> = response.take(0)?;
                found.first().and_then(|row| row.get("n")).and_then(Value::as_u64).unwrap_or(0)
            };
            let already = moved.iter().filter(|done| done.company == company_key && done.table == table.table).map(|d| d.rows).sum::<u64>();
            if tables_of_company != already {
                return refuse(format!(
                    "company `{company_key}` already has {tables_of_company} record(s) in `{}`: it must be empty to receive the old ones",
                    table.table
                ));
            }
            let cond = condition(key);
            copy(&organization, &company, &table.table, &format!("SELECT * OMIT _scope FROM type::table($table) WHERE {cond}"), key, false).await?;
            for edge in &table.edges {
                let select = format!("SELECT * FROM type::table($table) WHERE in IN (SELECT VALUE id FROM {} WHERE {cond})", table.table);
                copy(&organization, &company, edge, &select, key, true).await?;
            }
            // What the kernel keeps about those records: history, conversations, the counters of their series.
            let ids = format!("(SELECT VALUE record::id(id) FROM {} WHERE {cond})", table.table);
            for kept in ["record_versions", "chatter_messages", "chatter_followers"] {
                let select = format!("SELECT * FROM type::table($table) WHERE model_id = '{}' AND record_key IN {ids}", table.table);
                if let Err(error) = copy(&organization, &company, kept, &select, key, false).await {
                    match error {
                        ScopeMoveError::Database(inner) if inner.is_not_found() => {}
                        other => return Err(other),
                    }
                }
            }
            let sequences = format!("SELECT * FROM type::table($table) WHERE string::starts_with(record::id(id), '{}_')", table.table);
            let _ = copy_ignoring(&organization, &company, "aether_sequence", &sequences).await;

            let mut response = company.query(format!("SELECT count() AS n FROM {} GROUP ALL;", table.table)).await?.check()?;
            let found: Vec<Value> = response.take(0)?;
            let now = found.first().and_then(|row| row.get("n")).and_then(Value::as_u64).unwrap_or(0);
            if now != already + rows {
                return refuse(format!("`{}` of company `{company_key}` has {now} record(s) after the copy, expected {}", table.table, already + rows));
            }
            moved.push(Moved { company: company_key, table: table.table.clone(), rows: *rows });
        }
        Ok(moved)
    }
    .await;
    match outcome {
        Ok(moved) => {
            organization
                .query(format!("UPSERT {MARKER} SET migrated_at = time::now();"))
                .await?
                .check()?;
            Ok(moved)
        }
        Err(error) => {
            for key in made {
                let _ = company_db::remove(databases, org, &key).await;
            }
            Err(error)
        }
    }
}

/// Copy rows that may already be there: the counters of a series are the same for every table of a company.
async fn copy_ignoring(
    from: &Surreal<Client>,
    into: &Surreal<Client>,
    table: &str,
    select: &str,
) -> Result<(), ScopeMoveError> {
    let name = ident(table)?;
    let rows: Vec<surrealdb::types::Value> = from.query(format!("{select};")).bind(("table", table.to_string())).await?.check()?.take(0)?;
    if !rows.is_empty() {
        into.query(format!("INSERT IGNORE INTO {name} $rows")).bind(("rows", rows)).await?.check()?;
    }
    Ok(())
}

/// Remove the old rows from the organization's database, once the company databases have proved themselves. Final.
pub async fn finish_scopes(databases: &Databases, org: &str) -> Result<Vec<String>, ScopeMoveError> {
    let core = databases.platform().await?;
    let organization = databases.org(org).await?;
    let marked = organization
        .query(format!("SELECT * FROM {MARKER};"))
        .await
        .and_then(|response| response.check())
        .ok()
        .and_then(|mut response| response.take::<Vec<Value>>(0).ok())
        .is_some_and(|rows| !rows.is_empty());
    if !marked {
        return refuse("no move into company databases was recorded: run `aether --migrate-scopes` first");
    }
    let tables = scoped_tables(&core, &organization).await?;
    let mut removed = Vec::new();
    for table in tables {
        let mut script = String::from("BEGIN TRANSACTION;\n");
        for name in std::iter::once(&table.table).chain(&table.edges) {
            script.push_str(&format!("REMOVE TABLE IF EXISTS {name};\n"));
        }
        script.push_str("DELETE record_versions WHERE model_id = $table;\nDELETE chatter_messages WHERE model_id = $table;\nDELETE chatter_followers WHERE model_id = $table;\nDELETE model_schema WHERE model_id = $table;\nCOMMIT TRANSACTION;");
        organization.query(script).bind(("table", table.table.clone())).await?.check()?;
        removed.push(table.table);
    }
    Ok(removed)
}
