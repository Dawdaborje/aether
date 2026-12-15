//! Sign-in challenges: the short-lived step between a correct first factor and a session, while
//! the user gives (or enrols) a second factor. Only the token's hash is stored.

use serde::Deserialize;
use surrealdb::{Surreal, engine::any::Any as Client, types::RecordId, types::SurrealValue};

use super::sessions::{generate_session_token, hash_token, SessionError};

/// How long a challenge lives.
pub const CHALLENGE_MINUTES: i64 = 5;
/// Wrong codes allowed before the challenge is deleted.
pub const CHALLENGE_ATTEMPTS: i64 = 5;

pub struct NewChallenge<'a> {
    pub user: RecordId,
    pub org_database_id: Option<String>,
    pub provider: &'a str,
    /// `code` (has a factor) or `enroll` (must set one up).
    pub need: &'a str,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
pub struct Challenge {
    pub id: RecordId,
    pub user: RecordId,
    pub org_database_id: Option<String>,
    pub provider: String,
    pub need: String,
    pub attempts: i64,
    pub expires_unix: i64,
}

/// Store a new challenge and return its raw token. Sweeps expired challenges first.
pub async fn create_challenge(db: &Surreal<Client>, new: NewChallenge<'_>) -> Result<String, SessionError> {
    let raw = generate_session_token();
    db.query(
        r#"
        DELETE sign_in_challenges WHERE expires_at < time::now();
        CREATE sign_in_challenges SET
            token_hash = $token_hash,
            user = $user,
            org_database_id = $org_database_id,
            provider = $provider,
            need = $need,
            expires_at = time::now() + <duration>$ttl;
        "#,
    )
    .bind(("token_hash", hash_token(&raw)))
    .bind(("user", new.user))
    .bind(("org_database_id", new.org_database_id))
    .bind(("provider", new.provider.to_string()))
    .bind(("need", new.need.to_string()))
    .bind(("ttl", format!("{CHALLENGE_MINUTES}m")))
    .await?
    .check()?;
    Ok(raw)
}

/// The live challenge for a raw token; `None` when missing or expired.
pub async fn find_challenge(db: &Surreal<Client>, raw: &str) -> Result<Option<Challenge>, SessionError> {
    let mut response = db
        .query(
            r#"
            SELECT id, user, org_database_id, provider, need, attempts,
                   time::unix(expires_at) AS expires_unix
            FROM sign_in_challenges
            WHERE token_hash = $token_hash AND expires_at > time::now()
            LIMIT 1;
            "#,
        )
        .bind(("token_hash", hash_token(raw)))
        .await?
        .check()?;
    let rows: Vec<Challenge> = response.take(0)?;
    Ok(rows.into_iter().next())
}

/// What counting an attempt found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attempt {
    /// This is attempt number `.0`; its code may be checked.
    Allowed(i64),
    /// The attempts ran out: the challenge is deleted.
    Exhausted,
    /// Already taken, swept or locked out by a parallel request.
    Gone,
}

/// Count an attempt, before its code is looked at.
pub async fn fail_attempt(db: &Surreal<Client>, id: &RecordId) -> Result<Attempt, SessionError> {
    let mut response = db
        .query("SELECT VALUE attempts FROM (UPDATE $target SET attempts += 1 RETURN AFTER);")
        .bind(("target", id.clone()))
        .await?
        .check()?;
    let attempts: Vec<i64> = response.take(0)?;
    let Some(&attempts) = attempts.first() else { return Ok(Attempt::Gone) };
    if attempts > CHALLENGE_ATTEMPTS {
        db.query("DELETE $target;").bind(("target", id.clone())).await?.check()?;
        return Ok(Attempt::Exhausted);
    }
    Ok(Attempt::Allowed(attempts))
}

/// Consume a live challenge. `true` only for the one caller that actually deleted it; an expired one is never taken.
pub async fn take_challenge(db: &Surreal<Client>, id: &RecordId) -> Result<bool, SessionError> {
    let mut response = db
        .query("SELECT VALUE id FROM (DELETE $target WHERE expires_at > time::now() RETURN BEFORE);")
        .bind(("target", id.clone()))
        .await?
        .check()?;
    let before: Vec<RecordId> = response.take(0)?;
    Ok(!before.is_empty())
}
