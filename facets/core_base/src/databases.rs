use std::{collections::HashMap, sync::Arc};

use surrealdb::{Surreal, engine::any::Any as SurrealClient};
use tokio::sync::RwLock;

/// A long-lived database session already pointed at one database.
///
/// Cloning a `Surreal` handle opens a new session, whose first operation costs about
/// 25 ms. Sessions are therefore made once per database and shared by reference; they
/// are never switched to another database, so concurrent requests cannot interfere.
pub type Db = Arc<Surreal<SurrealClient>>;

/// The platform's own place: users, the organization registry, platform data.
pub const PLATFORM_NAMESPACE: &str = "core";
pub const PLATFORM_DATABASE: &str = "main";
/// The database of an organization, inside the organization's own namespace.
pub const ORG_DATABASE: &str = "core";
/// The database, in the platform's namespace, of the records every organization shares (`[data] isolation = "platform"`).
pub const SHARED_DATABASE: &str = "shared";

/// The database of one company, inside its organization's namespace.
pub fn company_database_name(company_key: &str) -> String {
    format!("co_{company_key}")
}

/// One session per (namespace, database), created on first use.
#[derive(Clone)]
struct SessionPool {
    /// Shared by reference: cloning the `Surreal` handle itself opens a session.
    connection: Arc<Surreal<SurrealClient>>,
    /// Put in front of every namespace. Empty in production; tests set one so they do not share data.
    prefix: String,
    sessions: Arc<RwLock<HashMap<(String, String), Db>>>,
}

impl SessionPool {
    async fn session(&self, namespace: &str, database: &str) -> Result<Db, surrealdb::Error> {
        let key = (namespace.to_string(), database.to_string());
        if let Some(session) = self.sessions.read().await.get(&key) {
            return Ok(session.clone());
        }
        let mut sessions = self.sessions.write().await;
        if let Some(session) = sessions.get(&key) {
            return Ok(session.clone());
        }
        let session = Surreal::clone(&self.connection);
        session.use_ns(namespace).use_db(database).await?;
        // Pay the session's first-operation cost now, not in a request.
        session.query("RETURN 1;").await?.check()?;
        let session = Arc::new(session);
        sessions.insert(key, session.clone());
        Ok(session)
    }
}

/// Database access on its own: the sessions, and where each kind of data lives.
///
/// The platform is namespace `core` / database `main`; an organization is a namespace named after it with a
/// database `core`; a company is a database inside its organization's namespace.
///
/// A sub-state of `AppState` (in `aether_core`). Handlers and helpers that only read or write the database
/// take `State<Databases>` or `&Databases` (axum builds it from `AppState` with `FromRef`),
/// so they need no cache, configuration or limiter, and tests can build one without them.
#[derive(Clone)]
pub struct Databases {
    pool: SessionPool,
}

impl Databases {
    /// Sessions over one connection. `prefix` goes in front of every namespace: pass `""` outside tests.
    pub fn new(connection: Surreal<SurrealClient>, prefix: impl Into<String>) -> Self {
        Self {
            pool: SessionPool {
                connection: Arc::new(connection),
                prefix: prefix.into(),
                sessions: Arc::default(),
            },
        }
    }

    /// A new session that may be switched between databases freely. See
    /// `AppState::fresh_session`.
    pub fn fresh_session(&self) -> Surreal<SurrealClient> {
        Surreal::clone(&self.pool.connection)
    }

    /// The namespace of the platform.
    pub fn platform_namespace(&self) -> String {
        format!("{}{PLATFORM_NAMESPACE}", self.pool.prefix)
    }

    /// The namespace of one organization, named by its database name in the registry.
    pub fn org_namespace(&self, org: &str) -> String {
        format!("{}{org}", self.pool.prefix)
    }

    /// The platform's database session.
    pub async fn platform(&self) -> Result<Db, surrealdb::Error> {
        self.pool.session(&self.platform_namespace(), PLATFORM_DATABASE).await
    }

    /// The database of the records every organization shares (`[data] isolation = "platform"`).
    pub async fn shared(&self) -> Result<Db, surrealdb::Error> {
        self.pool.session(&self.platform_namespace(), SHARED_DATABASE).await
    }

    /// An organization's session.
    pub async fn org(&self, org: &str) -> Result<Db, surrealdb::Error> {
        self.pool.session(&self.org_namespace(org), ORG_DATABASE).await
    }

    /// The session for one database of one namespace, whatever they are. The prefix is not added.
    pub async fn session(&self, namespace: &str, database: &str) -> Result<Db, surrealdb::Error> {
        self.pool.session(namespace, database).await
    }

    /// One company's database, inside the namespace of its organization.
    pub async fn company(&self, org: &str, company_key: &str) -> Result<Db, surrealdb::Error> {
        self.pool.session(&self.org_namespace(org), &company_database_name(company_key)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn databases() -> Result<Databases, surrealdb::Error> {
        let connection = surrealdb::engine::any::connect("mem://").await?;
        Ok(Databases::new(connection, ""))
    }

    /// Whether the `note` table was made in this database.
    async fn has_note(db: &Db) -> Result<bool, surrealdb::Error> {
        let info: Option<serde_json::Value> = db.query("INFO FOR DB").await?.take(0)?;
        Ok(info.is_some_and(|info| info["tables"].get("note").is_some()))
    }

    #[tokio::test]
    async fn a_namespace_and_database_pair_has_one_shared_session_and_pairs_do_not_mix() -> Result<(), Box<dyn std::error::Error>> {
        let databases = databases().await?;
        let first = databases.company("acme", "1").await?;
        assert!(Arc::ptr_eq(&first, &databases.company("acme", "1").await?));
        first.query("CREATE note:one SET text = 'a'").await?.check()?;
        assert!(has_note(&first).await?);
        // Same database name in another namespace, and another database in the same namespace, are separate.
        for other in [databases.company("globex", "1").await?, databases.company("acme", "2").await?] {
            assert!(!has_note(&other).await?);
        }
        Ok(())
    }

    #[tokio::test]
    async fn core_org_and_platform_keep_their_places() -> Result<(), Box<dyn std::error::Error>> {
        let databases = databases().await?;
        databases.org("main").await?.query("CREATE note:one").await?.check()?;
        assert!(has_note(&databases.org("main").await?).await?);
        assert!(!has_note(&databases.platform().await?).await?);
        assert!(Arc::ptr_eq(&databases.platform().await?, &databases.session("core", "main").await?));
        assert!(Arc::ptr_eq(&databases.org("main").await?, &databases.session("main", "core").await?));
        assert_eq!(company_database_name("7"), "co_7");
        Ok(())
    }

    #[tokio::test]
    async fn namespaces_follow_the_layout_and_a_prefix_moves_them_all() -> Result<(), Box<dyn std::error::Error>> {
        let plain = databases().await?;
        assert_eq!(plain.platform_namespace(), "core");
        assert_eq!(plain.org_namespace("acme"), "acme");
        let connection = surrealdb::engine::any::connect("mem://").await?;
        let test = Databases::new(connection, "t1_");
        assert_eq!(test.platform_namespace(), "t1_core");
        assert_eq!(test.org_namespace("acme"), "t1_acme");
        assert!(Arc::ptr_eq(&test.org("acme").await?, &test.session("t1_acme", "core").await?));
        Ok(())
    }
}
