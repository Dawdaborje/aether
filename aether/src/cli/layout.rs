//! `aether --migrate-layout`: move an installation from the old layout (one namespace holding a `core` database and
//! one database per organization) to the new one (platform `core`/`main`, each organization its own namespace with a
//! `core` database).
//!
//! It never changes the old data: every database is exported to the backup folder, then imported into its new place,
//! and the two are compared table by table. A failure removes what this run created. `--finish` removes the old
//! namespace later, once the new layout has been used.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use aether_core::databases::{Databases, ORG_DATABASE, PLATFORM_DATABASE};
use surrealdb::{Surreal, engine::any::Any as Client};

/// The database that held the platform data in the old layout.
const OLD_PLATFORM_DATABASE: &str = "core";

#[derive(Debug, thiserror::Error)]
pub enum LayoutError {
    #[error("{0}")]
    Refused(String),
    #[error("database: {0}")]
    Database(#[from] surrealdb::Error),
    #[error("backup folder: {0}")]
    Io(#[from] std::io::Error),
}

/// One database, copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub from: String,
    pub to: String,
    pub tables: usize,
    pub rows: u64,
}

type Counts = BTreeMap<String, u64>;

fn refuse<T>(message: impl Into<String>) -> Result<T, LayoutError> {
    Err(LayoutError::Refused(message.into()))
}

async fn namespaces(db: &Surreal<Client>) -> Result<Vec<String>, LayoutError> {
    let mut response = db.query("INFO FOR ROOT;").await?.check()?;
    let info: Option<serde_json::Value> = response.take(0)?;
    Ok(info
        .as_ref()
        .and_then(|info| info.get("namespaces"))
        .and_then(serde_json::Value::as_object)
        .map(|found| found.keys().cloned().collect())
        .unwrap_or_default())
}

/// Every table of a database with its row count. A database that does not exist has none.
async fn counts(db: &Surreal<Client>, namespace: &str, database: &str) -> Result<Counts, LayoutError> {
    db.use_ns(namespace).use_db(database).await?;
    let mut response = db.query("INFO FOR DB;").await?.check()?;
    let info: Option<serde_json::Value> = response.take(0)?;
    let tables: Vec<String> = info
        .as_ref()
        .and_then(|info| info.get("tables"))
        .and_then(serde_json::Value::as_object)
        .map(|found| found.keys().cloned().collect())
        .unwrap_or_default();
    let mut found = Counts::new();
    for table in tables {
        let mut response = db
            .query("SELECT count() AS n FROM type::table($table) GROUP ALL;")
            .bind(("table", table.clone()))
            .await?
            .check()?;
        let rows: Vec<serde_json::Value> = response.take(0)?;
        let n = rows.first().and_then(|row| row.get("n")).and_then(serde_json::Value::as_u64).unwrap_or(0);
        found.insert(table, n);
    }
    Ok(found)
}

/// The organizations of the old layout, from its registry.
async fn old_organizations(db: &Surreal<Client>, from: &str) -> Result<Vec<String>, LayoutError> {
    db.use_ns(from).use_db(OLD_PLATFORM_DATABASE).await?;
    let mut response = match db.query("SELECT VALUE db_name FROM org_databases ORDER BY db_name;").await {
        Ok(response) => response.check().map_err(|error| error_or_refusal(error, from))?,
        Err(error) => return Err(error_or_refusal(error, from)),
    };
    Ok(response.take(0)?)
}

fn error_or_refusal(error: surrealdb::Error, from: &str) -> LayoutError {
    if error.is_not_found() {
        LayoutError::Refused(format!(
            "namespace `{from}` has no `core` database with an organization registry: this is not an installation in the old layout. Pass the namespace the old configuration used with --from-namespace"
        ))
    } else {
        error.into()
    }
}

/// What must hold before anything is copied. Returns the organizations to move.
async fn check_before(db: &Surreal<Client>, databases: &Databases, from: &str) -> Result<Vec<String>, LayoutError> {
    let platform_namespace = databases.platform_namespace();
    if from == platform_namespace {
        return refuse(format!("`{from}` is the platform's new namespace: name the namespace the old layout used"));
    }
    let known = namespaces(db).await?;
    if !known.iter().any(|name| name == from) {
        return refuse(format!("namespace `{from}` does not exist: pass the namespace the old configuration used with --from-namespace"));
    }
    let organizations = old_organizations(db, from).await?;
    if known.contains(&platform_namespace) {
        db.use_ns(&platform_namespace).use_db(PLATFORM_DATABASE).await?;
        let done: Result<Vec<serde_json::Value>, _> =
            db.query("SELECT * FROM layout_version;").await.and_then(|r| r.check()).and_then(|mut r| r.take(0));
        if done.is_ok_and(|rows| !rows.is_empty()) {
            return refuse("this installation was already moved to the new layout; `aether --migrate-layout --finish` removes the old namespace");
        }
        let existing = counts(db, &platform_namespace, PLATFORM_DATABASE).await?;
        let used = ["users", "org_databases"].iter().any(|table| existing.get(*table).is_some_and(|n| *n > 0));
        if used {
            return refuse(format!(
                "the new platform database `{platform_namespace}/{PLATFORM_DATABASE}` already holds users or organizations. Stop Aether, remove the namespace `{platform_namespace}` and run again"
            ));
        }
        // An empty one (a server that was started on the new layout) is replaced by the copy.
        db.query(format!("REMOVE DATABASE IF EXISTS {PLATFORM_DATABASE};")).await?.check()?;
    }
    for org in &organizations {
        let target = databases.org_namespace(org);
        if target == from {
            return refuse(format!(
                "organization `{org}` has the name of the old namespace `{from}`: its new namespace would be the old one. Rename it first"
            ));
        }
        if known.contains(&target) {
            return refuse(format!("namespace `{target}` already exists: remove it (it must hold no data you need) and run again"));
        }
    }
    Ok(organizations)
}

pub(super) async fn export(db: &Surreal<Client>, namespace: &str, database: &str, file: &Path) -> Result<(), LayoutError> {
    db.use_ns(namespace).use_db(database).await?;
    db.export(file.to_path_buf()).await?;
    Ok(())
}

async fn import(db: &Surreal<Client>, namespace: &str, database: &str, file: &Path) -> Result<(), LayoutError> {
    db.use_ns(namespace).use_db(database).await?;
    db.import(file.to_path_buf()).await?;
    Ok(())
}

/// Undo a run that failed: what it created is removed, the old data was never touched.
async fn roll_back(db: &Surreal<Client>, databases: &Databases, organizations: &[String]) {
    for org in organizations {
        let _ = db.query(format!("REMOVE NAMESPACE IF EXISTS {};", databases.org_namespace(org))).await;
    }
    if db.use_ns(databases.platform_namespace()).use_db(PLATFORM_DATABASE).await.is_ok() {
        let _ = db.query(format!("REMOVE DATABASE IF EXISTS {PLATFORM_DATABASE};")).await;
    }
}

/// Copy the old layout into the new one. `db` is a connection this function may move between databases.
pub async fn migrate_layout(
    db: &Surreal<Client>,
    databases: &Databases,
    from: &str,
    backup_dir: &Path,
) -> Result<Vec<Copied>, LayoutError> {
    let organizations = check_before(db, databases, from).await?;

    // Everything is exported first: nothing is created until every database could be read.
    tokio::fs::create_dir_all(backup_dir).await?;
    let mut plan: Vec<(String, String, String, String, PathBuf)> = Vec::new();
    plan.push((
        from.to_string(),
        OLD_PLATFORM_DATABASE.to_string(),
        databases.platform_namespace(),
        PLATFORM_DATABASE.to_string(),
        backup_dir.join(format!("{from}.{OLD_PLATFORM_DATABASE}.surql")),
    ));
    for org in &organizations {
        plan.push((
            from.to_string(),
            org.clone(),
            databases.org_namespace(org),
            ORG_DATABASE.to_string(),
            backup_dir.join(format!("{from}.{org}.surql")),
        ));
    }
    for (old_namespace, old_database, _, _, file) in &plan {
        println!("  exporting {old_namespace}/{old_database} → {}", file.display());
        export(db, old_namespace, old_database, file).await?;
    }

    let copied = match copy_and_verify(db, &plan).await {
        Ok(copied) => copied,
        Err(error) => {
            roll_back(db, databases, &organizations).await;
            return Err(error);
        }
    };

    // The record that says the new layout is the one in use; written last.
    db.use_ns(databases.platform_namespace()).use_db(PLATFORM_DATABASE).await?;
    db.query("UPSERT layout_version:current SET version = 2, migrated_at = time::now(), from_namespace = $from;")
        .bind(("from", from.to_string()))
        .await?
        .check()?;
    Ok(copied)
}

async fn copy_and_verify(
    db: &Surreal<Client>,
    plan: &[(String, String, String, String, PathBuf)],
) -> Result<Vec<Copied>, LayoutError> {
    let mut copied = Vec::with_capacity(plan.len());
    for (old_namespace, old_database, new_namespace, new_database, file) in plan {
        println!("  copying {old_namespace}/{old_database} → {new_namespace}/{new_database}");
        import(db, new_namespace, new_database, file).await?;
        let before = counts(db, old_namespace, old_database).await?;
        let after = counts(db, new_namespace, new_database).await?;
        if before != after {
            return refuse(format!(
                "{new_namespace}/{new_database} does not match {old_namespace}/{old_database} after the copy ({}). Nothing was kept; the old data is untouched",
                difference(&before, &after)
            ));
        }
        copied.push(Copied {
            from: format!("{old_namespace}/{old_database}"),
            to: format!("{new_namespace}/{new_database}"),
            tables: after.len(),
            rows: after.values().sum(),
        });
    }
    Ok(copied)
}

fn difference(before: &Counts, after: &Counts) -> String {
    let mut parts = Vec::new();
    for (table, n) in before {
        match after.get(table) {
            None => parts.push(format!("table `{table}` is missing")),
            Some(m) if m != n => parts.push(format!("table `{table}` has {m} rows, expected {n}")),
            Some(_) => {}
        }
    }
    for table in after.keys().filter(|table| !before.contains_key(*table)) {
        parts.push(format!("table `{table}` is new"));
    }
    parts.join("; ")
}

/// Remove the old namespace, once the new layout is the one in use. Final.
pub async fn finish(db: &Surreal<Client>, databases: &Databases, from: &str) -> Result<(), LayoutError> {
    db.use_ns(databases.platform_namespace()).use_db(PLATFORM_DATABASE).await?;
    let marker: Result<Vec<serde_json::Value>, _> = db
        .query("SELECT from_namespace FROM layout_version:current;")
        .await
        .and_then(|r| r.check())
        .and_then(|mut r| r.take(0));
    let moved_from = marker.ok().and_then(|rows| rows.into_iter().next()).and_then(|row| row.get("from_namespace").and_then(|v| v.as_str().map(str::to_string)));
    if moved_from.as_deref() != Some(from) {
        return refuse(format!("no migration from `{from}` was recorded: run `aether --migrate-layout --from-namespace {from}` first"));
    }
    if from == databases.platform_namespace() {
        return refuse(format!("`{from}` is the platform's namespace"));
    }
    let mut response = db.query("SELECT VALUE db_name FROM org_databases;").await?.check()?;
    let organizations: Vec<String> = response.take(0)?;
    if organizations.iter().any(|org| databases.org_namespace(org) == from) {
        return refuse(format!("an organization is now the namespace `{from}`: it is not the old one any more"));
    }
    db.query(format!("REMOVE NAMESPACE IF EXISTS {from};")).await?.check()?;
    Ok(())
}

pub fn print_summary(copied: &[Copied], from: &str, backup_dir: &Path) {
    println!();
    println!("Moved to the new layout:");
    for one in copied {
        println!("  {} → {}  ({} tables, {} rows)", one.from, one.to, one.tables, one.rows);
    }
    println!("The old namespace `{from}` is untouched; backups are in {}.", backup_dir.display());
    println!("When the new layout has proved itself: `aether --migrate-layout --finish --from-namespace {from}` removes the old data.");
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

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

    /// An installation in the old layout: namespace `aether`, `core`, and one organization `acme`.
    async fn old_install() -> Result<Surreal<Client>, Box<dyn std::error::Error>> {
        let db = surrealdb::engine::any::connect("mem://").await?;
        aether_orm::migrate_core(&db, "aether", "core").await?;
        aether_orm::migrate_org(&db, "aether", "acme").await?;
        db.use_ns("aether").use_db("core").await?;
        db.query("CREATE org_databases SET db_name = 'acme'; CREATE legacy_note:one SET text = 'platform';").await?.check()?;
        db.use_db("acme").await?;
        db.query("CREATE legacy_note:one SET text = 'one'; CREATE legacy_note:two SET text = 'two';").await?.check()?;
        Ok(db)
    }

    fn folder(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("aether_layout_{label}_{}", std::process::id()))
    }

    #[test]
    fn the_old_layout_is_copied_into_the_new_one_and_left_in_place() -> TestResult {
        run(async {
        let db = old_install().await?;
        let databases = Databases::new(db.clone(), "");
        let backup = folder("copy");
        let copied = migrate_layout(&db, &databases, "aether", &backup).await?;
        assert_eq!(copied.len(), 2);

        let platform = counts(&db, "core", "main").await?;
        assert_eq!(platform.get("legacy_note"), Some(&1));
        let org = counts(&db, "acme", "core").await?;
        assert_eq!(org.get("legacy_note"), Some(&2));
        // The old data is still there.
        assert_eq!(counts(&db, "aether", "acme").await?.get("legacy_note"), Some(&2));
        assert!(backup.join("aether.acme.surql").exists());

        // A second run says it is done; `--finish` removes the old namespace and nothing else.
        let again = migrate_layout(&db, &databases, "aether", &backup).await.err().map(|e| e.to_string());
        assert!(again.is_some_and(|m| m.contains("already moved")));
        finish(&db, &databases, "aether").await?;
        assert!(!namespaces(&db).await?.contains(&"aether".to_string()));
        assert_eq!(counts(&db, "acme", "core").await?.get("legacy_note"), Some(&2));
        let _ = std::fs::remove_dir_all(backup);
        Ok(())})
    }

    #[test]
    fn an_empty_new_install_is_replaced_but_one_with_data_is_refused() -> TestResult {
        run(async {
        let db = old_install().await?;
        let databases = Databases::new(db.clone(), "");
        // A server started on the new layout before the move: schema, no data.
        aether_orm::migrate_core(&db, "core", "main").await?;
        let backup = folder("empty");
        migrate_layout(&db, &databases, "aether", &backup).await?;
        assert_eq!(counts(&db, "core", "main").await?.get("legacy_note"), Some(&1));
        let _ = std::fs::remove_dir_all(backup);

        let db = old_install().await?;
        let databases = Databases::new(db.clone(), "");
        aether_orm::migrate_org(&db, "acme", "core").await?;
        let refused = migrate_layout(&db, &databases, "aether", &folder("data")).await.err().map(|e| e.to_string());
        assert!(refused.is_some_and(|m| m.contains("`acme` already exists")), "an existing organization namespace is refused");
        Ok(())})
    }

    #[test]
    fn names_that_would_collide_are_refused_before_anything_is_written() -> TestResult {
        run(async {
            let db = old_install().await?;
            let databases = Databases::new(db.clone(), "");
            let message = |r: Result<Vec<Copied>, LayoutError>| r.err().map(|e| e.to_string()).unwrap_or_default();
            assert!(message(migrate_layout(&db, &databases, "core", &folder("a")).await).contains("platform's new namespace"));
            assert!(message(migrate_layout(&db, &databases, "nothing", &folder("b")).await).contains("does not exist"));
            // An organization named like the old namespace would land on top of it.
            db.use_ns("aether").use_db("core").await?;
            db.query("CREATE org_databases SET db_name = 'aether';").await?.check()?;
            assert!(message(migrate_layout(&db, &databases, "aether", &folder("c")).await).contains("name of the old namespace"));
            Ok(())
        })
    }
}
