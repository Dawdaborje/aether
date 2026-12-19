//! Super users: the few people trusted with the whole server (`users.is_super_user`). Not to be confused with a
//! developer, who is one of a single organization (`org_admin::is_org_developer`).

use serde::{Deserialize, Serialize};
use surrealdb::types::{RecordId, SurrealValue};
use thiserror::Error;

use crate::databases::Databases;

#[derive(Debug, Error)]
pub enum SuperUserError {
    #[error("database error: {0}")]
    Database(#[from] surrealdb::Error),
    #[error("no active user `{0}` exists")]
    NotFound(String),
    #[error("more than one user answers to `{0}`: use the username or email only one of them has")]
    Ambiguous(String),
    #[error("the last super user cannot be removed: add another one first")]
    Last,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct SuperUser {
    pub user_id: String,
    pub username: Option<String>,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub is_active: bool,
}

/// One change, as the page shows it.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct Change {
    pub at: String,
    pub login: Option<String>,
    pub granted: bool,
    /// The super user who did it; nothing from the command line.
    pub by_login: Option<String>,
}

pub async fn list(databases: &Databases) -> Result<Vec<SuperUser>, SuperUserError> {
    let core = databases.platform().await?;
    let mut found = core
        .query(
            "SELECT <string> id AS user_id, username, email, display_name, is_active FROM users \
             WHERE is_super_user = true ORDER BY username;",
        )
        .await?
        .check()?;
    Ok(found.take(0)?)
}

/// The newest changes first.
pub async fn history(databases: &Databases, limit: u32) -> Result<Vec<Change>, SuperUserError> {
    let core = databases.platform().await?;
    let mut found = core
        .query(
            "SELECT <string> date_created AS at, date_created, granted, \
               (SELECT VALUE username ?? email FROM ONLY type::record($parent.user_id)) AS login, \
               IF by_user_id = NONE { NONE } ELSE { (SELECT VALUE username ?? email FROM ONLY type::record($parent.by_user_id)) } AS by_login \
             FROM super_user_changes ORDER BY date_created DESC LIMIT $limit;",
        )
        .bind(("limit", i64::from(limit)))
        .await?
        .check()?;
    Ok(found.take(0)?)
}

/// The id of the user with this username or email.
pub async fn find(databases: &Databases, login: &str) -> Result<String, SuperUserError> {
    let core = databases.platform().await?;
    let mut found = core
        .query("SELECT VALUE <string> id FROM users WHERE username = $login OR email = $login LIMIT 2;")
        .bind(("login", login.to_string()))
        .await?
        .check()?;
    let mut ids: Vec<String> = found.take(0)?;
    // One person's username can be another's email: never guess who gets the whole server.
    match (ids.pop(), ids.pop()) {
        (Some(id), None) => Ok(id),
        (Some(_), Some(_)) => Err(SuperUserError::Ambiguous(login.to_string())),
        _ => Err(SuperUserError::NotFound(login.to_string())),
    }
}

/// Make the user a super user, or stop that, and write down who did it (`by`: a user id, or nothing from the command
/// line), all or nothing. Returns whether anything changed. The last one who can sign in stays.
///
/// Sessions already open keep what they were cached with: call `session_cache::forget_user` after this.
pub async fn set(databases: &Databases, user_id: &str, on: bool, by: Option<&str>) -> Result<bool, SuperUserError> {
    let core = databases.platform().await?;
    let user = RecordId::parse_simple(user_id).map_err(|_| SuperUserError::NotFound(user_id.to_string()))?;
    if user.table.as_str() != "users" {
        return Err(SuperUserError::NotFound(user_id.to_string()));
    }
    let mut found = core
        .query("SELECT is_super_user, is_active FROM $user;")
        .bind(("user", user.clone()))
        .await?
        .check()?;
    #[derive(SurrealValue)]
    struct Account {
        is_super_user: bool,
        is_active: bool,
    }
    let account: Option<Account> = found.take(0)?;
    match account {
        None => return Err(SuperUserError::NotFound(user_id.to_string())),
        Some(account) if account.is_super_user == on => return Ok(false),
        Some(account) if on && !account.is_active => return Err(SuperUserError::NotFound(user_id.to_string())),
        Some(_) => {}
    }
    const LAST: &str = "last super user";
    let mut changed = core
        .query(
            "BEGIN;
             UPSERT super_users_lock:one SET at = time::now();
             IF !$on AND array::len((SELECT VALUE id FROM users WHERE is_super_user = true AND is_active = true AND id != $user)) = 0 {
                 THROW $last
             };
             UPDATE $user SET is_super_user = $on;
             CREATE super_user_changes SET user_id = $user_id, granted = $on, by_user_id = $by;
             COMMIT;",
        )
        .bind(("user", user))
        .bind(("user_id", user_id.to_string()))
        .bind(("on", on))
        .bind(("by", by.map(str::to_string)))
        .bind(("last", LAST))
        .await?;
    let errors = changed.take_errors();
    if errors.values().any(|error| error.to_string().contains(LAST)) {
        return Err(SuperUserError::Last);
    }
    match errors.into_values().next() {
        Some(error) => Err(error.into()),
        None => Ok(true),
    }
}
