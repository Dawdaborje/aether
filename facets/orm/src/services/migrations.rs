use std::collections::HashMap;

use include_dir::{Dir, include_dir};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use surrealdb::{Surreal, engine::any::Any as Client, types::SurrealValue};
use thiserror::Error;

static CORE_MIGRATIONS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../migrations/core");
static ORG_MIGRATIONS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../migrations/org");

#[derive(Debug, Error)]
pub enum MigrationError {
    #[error("surrealdb error: {0}")]
    Surreal(#[from] surrealdb::Error),

    #[error("migration file `{0}` is not valid UTF-8")]
    InvalidUtf8(String),

    #[error("migration `{version}` failed: {message}")]
    ApplyFailed { version: String, message: String },

    #[error("migration `{version}` has changed since it was applied")]
    ChecksumMismatch { version: String },
}

#[derive(Debug, Deserialize, SurrealValue)]
struct AppliedMigration {
    version: String,
    filename: String,
    checksum: Option<String>,
}

/// Apply all pending core migrations to `namespace` / `database`
/// (typically `aether` / `core`).
pub async fn migrate_core(
    db: &Surreal<Client>,
    namespace: &str,
    database: &str,
) -> Result<Vec<String>, MigrationError> {
    apply_migrations(db, namespace, database, &CORE_MIGRATIONS, |_| true).await
}

/// Apply all pending org migrations to a tenant database
/// (e.g. `aether` / `org_acme`).
pub async fn migrate_org(
    db: &Surreal<Client>,
    namespace: &str,
    org_database: &str,
) -> Result<Vec<String>, MigrationError> {
    apply_migrations(db, namespace, org_database, &ORG_MIGRATIONS, |_| true).await
}

/// The org migrations (by number) a company's database takes: the audit trail, record history, sequences, the audit
/// chain and the record of which model schemas are applied. The rest of an organization's tables stay in its own
/// database. They are the org files themselves, so the two cannot drift apart.
const COMPANY_MIGRATIONS: [u64; 9] = [11, 15, 16, 22, 33, 34, 35, 36, 59];

/// Apply the migrations a company database needs (see [`COMPANY_MIGRATIONS`]) to `namespace` / `database`.
pub async fn migrate_company(
    db: &Surreal<Client>,
    namespace: &str,
    database: &str,
) -> Result<Vec<String>, MigrationError> {
    apply_migrations(db, namespace, database, &ORG_MIGRATIONS, |number| COMPANY_MIGRATIONS.contains(&number)).await
}

/// Whether a core database has had its migrations applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaStatus {
    /// No migration has ever been applied (`aether --init` has not been run).
    Uninitialized,
    /// Some migrations shipped with this build have not been applied yet
    /// (`aether --migrate` applies them).
    Pending(Vec<String>),
    UpToDate,
}

/// Report whether the core database at `namespace` / `database` is initialized
/// and current, without changing anything.
pub async fn core_schema_status(
    db: &Surreal<Client>,
    namespace: &str,
    database: &str,
) -> Result<SchemaStatus, MigrationError> {
    db.use_ns(namespace).await?;
    db.use_db(database).await?;

    let applied = match load_applied_versions(db).await {
        Ok(applied) => applied,
        // The tracking table does not exist: nothing was ever migrated.
        Err(MigrationError::Surreal(error)) if error.is_not_found() => {
            return Ok(SchemaStatus::Uninitialized);
        }
        Err(error) => return Err(error),
    };
    if applied.is_empty() {
        return Ok(SchemaStatus::Uninitialized);
    }

    let mut shipped: Vec<_> = CORE_MIGRATIONS
        .files()
        .filter_map(|file| file.path().file_name()?.to_str())
        .filter_map(|name| name.strip_suffix(".surql"))
        .map(str::to_string)
        .collect();
    shipped.sort_by_key(|version| migration_number(std::path::Path::new(version)));
    let pending: Vec<String> = shipped
        .into_iter()
        .filter(|version| !applied.contains_key(version))
        .collect();
    Ok(if pending.is_empty() {
        SchemaStatus::UpToDate
    } else {
        SchemaStatus::Pending(pending)
    })
}

/// Which set of migrations a database takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationSet {
    Core,
    Org,
}

/// One migration as a database has it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MigrationRow {
    pub version: String,
    /// `applied`, `pending` (shipped, not applied), `changed` (applied, but its file differs now)
    /// or `unknown` (applied, but this build does not ship it).
    pub state: &'static str,
    pub applied_at: Option<String>,
}

/// Every migration of `set` as the database at `namespace` / `database` has it, oldest first.
/// Read-only: nothing is applied.
pub async fn migration_report(
    db: &Surreal<Client>,
    namespace: &str,
    database: &str,
    set: MigrationSet,
) -> Result<Vec<MigrationRow>, MigrationError> {
    #[derive(Deserialize, SurrealValue)]
    struct Applied {
        version: String,
        checksum: Option<String>,
        applied_at: Option<String>,
    }
    db.use_ns(namespace).await?;
    db.use_db(database).await?;
    let applied: Vec<Applied> = match db
        .query("SELECT version, checksum, <string> applied_at AS applied_at FROM schema_migrations;")
        .await
        .and_then(|response| response.check())
    {
        Ok(mut response) => response.take(0)?,
        // No tracking table: nothing applied yet.
        Err(error) if error.is_not_found() => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let dir = match set {
        MigrationSet::Core => &CORE_MIGRATIONS,
        MigrationSet::Org => &ORG_MIGRATIONS,
    };
    let mut files: Vec<_> = dir
        .files()
        .filter(|file| file.path().extension().is_some_and(|ext| ext == "surql"))
        .collect();
    files.sort_by_key(|file| migration_number(file.path()));
    let mut rows: Vec<MigrationRow> = files
        .iter()
        .filter_map(|file| {
            let version = file.path().file_stem()?.to_str()?.to_string();
            let found = applied.iter().find(|row| row.version == version);
            let state = match found {
                None => "pending",
                Some(row) => match (&row.checksum, file.contents_utf8()) {
                    (Some(stored), Some(text)) if *stored != sha256_hex(text) => "changed",
                    _ => "applied",
                },
            };
            Some(MigrationRow {
                version,
                state,
                applied_at: found.and_then(|row| row.applied_at.clone()),
            })
        })
        .collect();
    for row in &applied {
        if !rows.iter().any(|known| known.version == row.version) {
            rows.push(MigrationRow {
                version: row.version.clone(),
                state: "unknown",
                applied_at: row.applied_at.clone(),
            });
        }
    }
    Ok(rows)
}

/// Convenience: run core migrations against the default `aether` / `core` pair.
pub async fn run_migrations(db: &Surreal<Client>) -> Result<Vec<String>, MigrationError> {
    migrate_core(db, "aether", "core").await
}

async fn apply_migrations(
    db: &Surreal<Client>,
    namespace: &str,
    database: &str,
    dir: &Dir<'_>,
    keep: impl Fn(u64) -> bool,
) -> Result<Vec<String>, MigrationError> {
    db.use_ns(namespace).await?;
    db.use_db(database).await?;

    ensure_tracking_table(db).await?;

    let applied = load_applied_versions(db).await?;
    let mut newly_applied = Vec::new();

    let mut files: Vec<_> = dir.files().filter(|file| keep(migration_number(file.path()))).collect();
    files.sort_by_key(|file| migration_number(file.path()));

    for file in files {
        let filename = file
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.surql")
            .to_string();

        if !filename.ends_with(".surql") {
            continue;
        }

        let version = filename.trim_end_matches(".surql").to_string();

        let content = file
            .contents_utf8()
            .ok_or_else(|| MigrationError::InvalidUtf8(filename.clone()))?;
        let checksum = sha256_hex(content);

        if let Some(applied_migration) = applied.get(&version) {
            if applied_migration
                .checksum
                .as_deref()
                .is_some_and(|stored| stored != checksum)
            {
                return Err(MigrationError::ChecksumMismatch { version });
            }
            log::debug!("Skipping already-applied migration {version}");
            continue;
        }

        if content.trim().is_empty() {
            log::warn!("Migration {version} is empty — recording without SQL");
            record_migration(db, &version, &filename, "").await?;
            newly_applied.push(version);
            continue;
        }

        log::info!("Applying migration {version}…");

        let response = db.query(content).await?;
        if let Err(err) = response.check() {
            return Err(MigrationError::ApplyFailed {
                version: version.clone(),
                message: err.to_string(),
            });
        }

        record_migration(db, &version, &filename, &checksum).await?;
        newly_applied.push(version);
    }

    Ok(newly_applied)
}

async fn ensure_tracking_table(db: &Surreal<Client>) -> Result<(), MigrationError> {
    let sql = r#"
DEFINE TABLE IF NOT EXISTS schema_migrations;
DEFINE FIELD IF NOT EXISTS version ON TABLE schema_migrations TYPE string;
DEFINE FIELD IF NOT EXISTS filename ON TABLE schema_migrations TYPE string;
DEFINE FIELD IF NOT EXISTS applied_at ON TABLE schema_migrations TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS checksum ON TABLE schema_migrations TYPE option<string | NONE>;
DEFINE INDEX IF NOT EXISTS schema_migrations_version ON TABLE schema_migrations COLUMNS version UNIQUE;
DEFINE INDEX IF NOT EXISTS schema_migrations_filename ON TABLE schema_migrations COLUMNS filename UNIQUE;
"#;

    db.query(sql).await?.check()?;
    Ok(())
}

async fn load_applied_versions(
    db: &Surreal<Client>,
) -> Result<HashMap<String, AppliedMigration>, MigrationError> {
    let mut response = db
        .query("SELECT version, filename, checksum FROM schema_migrations;")
        .await?
        .check()?;

    let rows: Vec<AppliedMigration> = response.take(0)?;
    Ok(rows
        .into_iter()
        .map(|migration| (migration.version.clone(), migration))
        .collect())
}

async fn record_migration(
    db: &Surreal<Client>,
    version: &str,
    filename: &str,
    checksum: &str,
) -> Result<(), MigrationError> {
    let checksum_value = if checksum.is_empty() {
        None
    } else {
        Some(checksum.to_string())
    };

    db.query(
        r#"
            CREATE schema_migrations SET
                version = $version,
                filename = $filename,
                checksum = $checksum,
                applied_at = time::now();
            "#,
    )
    .bind(("version", version.to_string()))
    .bind(("filename", filename.to_string()))
    .bind(("checksum", checksum_value))
    .await?
    .check()?;
    Ok(())
}

fn sha256_hex(content: &str) -> String {
    let digest = Sha256::digest(content.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn migration_number(path: &std::path::Path) -> u64 {
    path.file_stem()
        .and_then(|name| name.to_str())
        .map(|name| {
            name.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|prefix| prefix.parse().ok())
        .unwrap_or(u64::MAX)
}
