//! What lets a sign-in go without a code: a browser the person chose to trust (`auth.mfa.remember_days`), or a new
//! member's days to set a factor up (`auth.mfa.grace_days`). Both are 0, off, by default.
//! See `docs/architecture/auth_hardening.md`.

use surrealdb::{Surreal, engine::any::Any as Client};

use crate::access::mfa::{self, Need};
use crate::access::mfa_policy::mfa_policy_for;
use crate::access::nexus_store::unix_now;
use crate::application::settings::{SettingsError, get_org_setting};
use crate::chatter::org_ref;
use crate::state::AppState;

pub const COOKIE: &str = "aether_trusted";
pub const REMEMBER_DAYS: &str = "auth.mfa.remember_days";
pub const GRACE_DAYS: &str = "auth.mfa.grace_days";
pub const MAX_DAYS: i64 = 90;
const DAY: i64 = 86_400;

/// Trust ends with the password or the factor, whichever way either changed: both are part of what is compared.
const FINGERPRINT: &str = "crypto::sha256(\
    string::concat(<string>(type::record($user).hashed_password ?? ''), '|', \
    <string>((SELECT VALUE secret_enc FROM user_factors WHERE user = $user AND confirmed = true)[0] ?? ''), '|', \
    <string>(SELECT VALUE credential_id FROM passkeys WHERE user = $user ORDER BY credential_id)))";

/// `key` across the organizations a sign-in is for: the smallest, 0 when unset or there is none.
pub async fn org_days(state: &AppState, orgs: &[String], key: &str) -> Result<i64, SettingsError> {
    let mut least = if orgs.is_empty() { 0 } else { MAX_DAYS };
    for org in orgs {
        let setting = get_org_setting(state, &org_ref(org), key).await?;
        least = least.min(setting.and_then(|setting| setting.value.as_i64()).unwrap_or(0).clamp(0, MAX_DAYS));
    }
    Ok(least)
}

/// The days left before this person, who has no factor, must set one up. `None` when an organization asking for it
/// gives no days, or none are left, or nobody asks.
pub async fn grace_days_left(state: &AppState, orgs: &[String], user: &str) -> Result<Option<i64>, SettingsError> {
    let core = state.core().await?;
    let mut least: Option<i64> = None;
    for org in orgs {
        if mfa::step_up(mfa_policy_for(state, org, user).await?.as_deref(), false) != Need::Enroll {
            continue;
        }
        let days = org_days(state, std::slice::from_ref(org), GRACE_DAYS).await?;
        if days == 0 {
            return Ok(None);
        }
        let joined: Vec<i64> = core
            .query(
                "SELECT VALUE time::unix(date_created) FROM organization_users \
                 WHERE organization_id = $org AND user_id = $user AND deleted_at = NONE LIMIT 1;",
            )
            .bind(("org", format!("organizations:{org}")))
            .bind(("user", user.to_string()))
            .await?
            .check()?
            .take(0)?;
        let Some(joined) = joined.first() else { return Ok(None) };
        let left = days - (unix_now() as i64 - joined).max(0) / DAY;
        if left <= 0 {
            return Ok(None);
        }
        least = Some(least.map_or(left, |least| least.min(left)));
    }
    Ok(least)
}

fn hashed(value: &str) -> String {
    aether_orm::hash_token(value)
}

/// Remember this browser for the person who just gave a code; returns the cookie's value.
pub async fn trust(core: &Surreal<Client>, user: &str, agent: Option<&str>) -> Result<String, surrealdb::Error> {
    let raw = aether_orm::generate_session_token();
    core.query(format!(
        "DELETE trusted_devices WHERE mfa_at < time::now() - {MAX_DAYS}d; \
         CREATE trusted_devices SET user = $user, token_hash = $hash, agent_hash = $agent, \
             fingerprint = {FINGERPRINT}, mfa_at = time::now();"
    ))
    .bind(("user", user.to_string()))
    .bind(("hash", hashed(&raw)))
    .bind(("agent", hashed(agent.unwrap_or_default())))
    .await?
    .check()?;
    Ok(raw)
}

/// When the code was last given on this browser, if it is still trusted for `days`.
pub async fn trusted_since(
    core: &Surreal<Client>,
    user: &str,
    raw: &str,
    agent: Option<&str>,
    days: i64,
) -> Result<Option<i64>, surrealdb::Error> {
    if days <= 0 || raw.is_empty() {
        return Ok(None);
    }
    let found: Vec<i64> = core
        .query(format!(
            "SELECT VALUE time::unix(mfa_at) FROM trusted_devices WHERE token_hash = $hash AND user = $user \
             AND agent_hash = $agent AND fingerprint = {FINGERPRINT} LIMIT 1;"
        ))
        .bind(("user", user.to_string()))
        .bind(("hash", hashed(raw)))
        .bind(("agent", hashed(agent.unwrap_or_default())))
        .await?
        .check()?
        .take(0)?;
    Ok(found.first().copied().filter(|at| unix_now() as i64 - at < days * DAY))
}

pub async fn count(core: &Surreal<Client>, user: &str) -> Result<usize, surrealdb::Error> {
    let found: Vec<i64> = core
        .query("SELECT VALUE time::unix(mfa_at) FROM trusted_devices WHERE user = $user;")
        .bind(("user", user.to_string()))
        .await?
        .check()?
        .take(0)?;
    Ok(found.len())
}

pub async fn forget(core: &Surreal<Client>, user: &str) -> Result<(), surrealdb::Error> {
    core.query("DELETE trusted_devices WHERE user = $user;").bind(("user", user.to_string())).await?.check()?;
    Ok(())
}
