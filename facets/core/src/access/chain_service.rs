//! The background work of the audit chain: sealing new rows soon after they are written, making
//! checkpoints, and checking the chains once a day (see [`super::chain`] and
//! `docs/architecture/audit_chain.md`).

use std::time::Duration;

use serde_json::{Value, json};

use super::chain::{AuditKey, Chain, ChainReport, SealOptions, seal, verify};
use crate::notifications::{Audience, Level, NewNotification};
use crate::state::AppState;

/// How often the organizations are looked at for new rows.
const SEAL_INTERVAL: Duration = Duration::from_secs(5);
/// Every this many passes every chain is visited, whether or not it has new rows, so a checkpoint
/// that is due by time is made even on a quiet organization.
const FULL_PASS_EVERY: u32 = 60;
/// Wait this long after start-up before the first pass.
const FIRST_PASS_DELAY: Duration = Duration::from_secs(15);
/// Checking every chain end to end takes a while on a large trail, so it happens daily.
const VERIFY_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const FIRST_VERIFY_DELAY: Duration = Duration::from_secs(10 * 60);
/// Rows one pass seals per chain, at most, so one busy organization cannot hold up the others.
const MAX_BATCHES_PER_PASS: u32 = 20;

/// How long an alert stays on screen. The check runs daily, so a chain that is still broken
/// tomorrow alerts again.
const ALERT_TTL_SECS: u64 = 3 * 24 * 60 * 60;

pub const ENABLED_SETTING: &str = "audit.chain";
pub const CHECKPOINT_ROWS_SETTING: &str = "audit.checkpoint_rows";
pub const CHECKPOINT_SECS_SETTING: &str = "audit.checkpoint_secs";

/// Where the installation's audit key lives.
pub fn key_path(config: &crate::config_manager::models::AetherConfig) -> std::path::PathBuf {
    crate::app_dir::AppDir::new(&config.app_dir)
        .conf_dir()
        .join("audit.key")
}

async fn setting(state: &AppState, org: &crate::tenancy::OrgRef, key: &str) -> Option<Value> {
    crate::application::settings::get_org_setting(state, org, key)
        .await
        .ok()
        .flatten()
        .map(|setting| setting.value)
}

async fn enabled(state: &AppState, org: &crate::tenancy::OrgRef) -> bool {
    setting(state, org, ENABLED_SETTING).await != Some(Value::Bool(false))
}

async fn options(state: &AppState, org: &crate::tenancy::OrgRef) -> SealOptions {
    let defaults = SealOptions::default();
    SealOptions {
        batch: defaults.batch,
        checkpoint_rows: setting(state, org, CHECKPOINT_ROWS_SETTING)
            .await
            .and_then(|v| v.as_u64())
            .filter(|n| *n > 0)
            .unwrap_or(defaults.checkpoint_rows),
        checkpoint_secs: setting(state, org, CHECKPOINT_SECS_SETTING)
            .await
            .and_then(|v| v.as_u64())
            .filter(|n| *n > 0)
            .unwrap_or(defaults.checkpoint_secs),
    }
}

/// The chains of an organization that have rows waiting to be sealed (one cheap query).
pub async fn pending(db: &surrealdb::Surreal<surrealdb::engine::any::Any>) -> Result<Vec<Chain>, surrealdb::Error> {
    let mut response = db
        .query(
            "RETURN array::len(SELECT VALUE id FROM data_access WHERE chain_seq = NONE LIMIT 1); \
             RETURN array::len(SELECT VALUE id FROM plugin_calls WHERE chain_seq = NONE LIMIT 1); \
             RETURN array::len(SELECT VALUE id FROM page_visits WHERE chain_seq = NONE LIMIT 1);",
        )
        .await?
        .check()?;
    let mut waiting = Vec::new();
    for (index, chain) in Chain::ALL.into_iter().enumerate() {
        let count: Option<u64> = response.take(index)?;
        if count.unwrap_or(0) > 0 {
            waiting.push(chain);
        }
    }
    Ok(waiting)
}

/// One pass over every organization. `full`: visit every chain, not only those with new rows.
async fn pass(state: &AppState, key: &AuditKey, full: bool) -> Result<u64, surrealdb::Error> {
    let organizations = crate::access::org_databases::list_cached(state).await?;
    let mut sealed = 0;
    for db_name in organizations {
        let org = crate::chatter::org_ref(&db_name);
        if !enabled(state, &org).await {
            continue;
        }
        let walked = crate::company_db::all(state.databases(), &db_name)
            .await
            .map_err(|error| surrealdb::Error::internal(error.to_string()))?;
        for (label, db) in walked {
            let chains = if full {
                Chain::ALL.to_vec()
            } else {
                match pending(&db).await {
                    Ok(chains) => chains,
                    // An organization not migrated yet has no chain tables: nothing to seal.
                    Err(error) => {
                        log::debug!("Audit chain skipped `{label}`: {error}");
                        continue;
                    }
                }
            };
            if chains.is_empty() {
                continue;
            }
            let options = options(state, &org).await;
            for chain in chains {
                for _ in 0..MAX_BATCHES_PER_PASS {
                    let started = std::time::Instant::now();
                    match seal(&db, &label, chain, key, &options).await {
                        Ok(done) => {
                            sealed += done.sealed;
                            if done.sealed < u64::from(options.batch) {
                                break;
                            }
                            // More is waiting: rest as long as the batch took, so a backlog is sealed
                            // in the gaps between requests instead of in one burst that slows them.
                            tokio::time::sleep(started.elapsed()).await;
                        }
                        Err(error) => {
                            log::warn!("Audit chain: sealing {} of `{label}` failed: {error}", chain.name());
                            break;
                        }
                    }
                }
            }
        }
        }
    Ok(sealed)
}

/// Seal new audit rows now and then. Returns the task so shutdown can stop it; `None` when the
/// audit key cannot be read or made.
pub fn spawn_sealer(state: &AppState) -> Option<tokio::task::JoinHandle<()>> {
    let path = key_path(&state.config);
    let key = match AuditKey::load_or_create(&path) {
        Ok(key) => key,
        Err(error) => {
            log::error!("The audit chain is off: {error}");
            return None;
        }
    };
    let state = state.clone();
    Some(tokio::spawn(async move {
        tokio::time::sleep(FIRST_PASS_DELAY).await;
        let mut round = 0u32;
        loop {
            let full = round % FULL_PASS_EVERY == 0;
            round = round.wrapping_add(1);
            match pass(&state, &key, full).await {
                Ok(0) => {}
                Ok(sealed) => log::debug!("Audit chain sealed {sealed} row(s)"),
                Err(error) => log::warn!("Audit chain pass failed: {error}"),
            }
            tokio::time::sleep(SEAL_INTERVAL).await;
        }
    }))
}

/// Verify every chain of an organization and keep the result in `audit_verifications`.
pub async fn verify_organization(
    db: &surrealdb::Surreal<surrealdb::engine::any::Any>,
) -> Result<Vec<ChainReport>, super::chain::ChainError> {
    let mut reports = Vec::new();
    for chain in Chain::ALL {
        reports.push(verify(db, chain, None).await?);
    }
    let ok = reports.iter().all(|report| report.ok);
    db.query("CREATE audit_verifications SET ok = $ok, report = $report;")
        .bind(("ok", ok))
        .bind(("report", json!({ "chains": reports })))
        .await?
        .check()?;
    Ok(reports)
}

/// What to tell administrators when a check found a broken chain: a title and a body, or `None`
/// when every chain is sound.
fn failure_notice(reports: &[ChainReport]) -> Option<(String, String)> {
    let broken: Vec<&ChainReport> = reports.iter().filter(|report| !report.ok).collect();
    let first = broken.first()?;
    let names = broken.iter().map(|report| report.chain.as_str()).collect::<Vec<_>>().join(", ");
    let mut body = format!("The daily check found that the audit trail does not match its seals ({names}).");
    if let Some(failure) = first.failures.first() {
        let row = failure.seq.map(|seq| format!(" at row {seq}")).unwrap_or_default();
        body.push_str(&format!(" First problem: {}{row}: {}.", failure.rule, failure.detail));
    }
    Some(("Audit chain check failed".to_string(), body))
}

/// The people who hold the organization's administrator role (`users:…`).
pub async fn administrators(
    db: &surrealdb::Surreal<surrealdb::engine::any::Any>,
) -> Result<Vec<String>, surrealdb::Error> {
    let mut response = db
        .query(
            "SELECT VALUE org_user.core_user_id FROM org_user_roles \
             WHERE role.name = $role AND deleted_at = NONE AND org_user.deleted_at = NONE AND scope = '';",
        )
        .bind(("role", crate::roles::ORG_ADMIN))
        .await?
        .check()?;
    let mut ids: Vec<String> = response.take(0)?;
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// Tell the organization's administrators that a chain is broken. The log line stays; this is in
/// addition, so a failure here (no administrator, the notification store down) loses nothing.
async fn alert_administrators(
    state: &AppState,
    db: &surrealdb::Surreal<surrealdb::engine::any::Any>,
    db_name: &str,
    reports: &[ChainReport],
) {
    let Some((title, body)) = failure_notice(reports) else {
        return;
    };
    let actors = match administrators(db).await {
        Ok(actors) if !actors.is_empty() => actors,
        Ok(_) => {
            log::warn!("Audit chain broken in `{db_name}` but the organization has no administrator to tell");
            return;
        }
        Err(error) => {
            log::warn!("Audit chain alert for `{db_name}`: the administrators could not be read: {error}");
            return;
        }
    };
    let chains: Vec<&str> = reports.iter().filter(|report| !report.ok).map(|report| report.chain.as_str()).collect();
    let notice = NewNotification {
        source: "kernel".into(),
        level: Level::Error,
        title,
        body: Some(body),
        link: None,
        payload: Some(json!({ "chains": chains })),
        audience: Audience::Actors { actors },
        expires_in_secs: Some(ALERT_TTL_SECS),
    };
    if let Err(error) = state.notify(db_name, notice).await {
        log::warn!("Audit chain alert for `{db_name}` could not be sent: {error}");
    }
}

/// Check the chains once a day, log what is wrong, loudly, and tell the administrators. Returns the task so shutdown can
/// stop it.
pub fn spawn_verifier(state: &AppState) -> tokio::task::JoinHandle<()> {
    let state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(FIRST_VERIFY_DELAY).await;
        loop {
            match crate::access::org_databases::list_cached(&state).await {
                Ok(organizations) => {
                    for db_name in organizations {
                        let org = crate::chatter::org_ref(&db_name);
                        if !enabled(&state, &org).await {
                            continue;
                        }
                        let Ok(walked) = crate::company_db::all(state.databases(), &db_name).await else {
                            continue;
                        };
                        // The administrators are the organization's, whichever database was checked.
                        let org_db = walked[0].1.clone();
                        for (label, db) in walked {
                            match verify_organization(&db).await {
                                Ok(reports) => {
                                    for report in reports.iter().filter(|report| !report.ok) {
                                        log::error!(
                                            "AUDIT CHAIN BROKEN in `{label}` ({}): {}",
                                            report.chain,
                                            report
                                                .failures
                                                .first()
                                                .map(|f| format!("{} at row {:?}: {}", f.rule, f.seq, f.detail))
                                                .unwrap_or_default()
                                        );
                                    }
                                    alert_administrators(&state, &org_db, &label, &reports).await;
                                }
                                Err(error) => log::warn!("Audit verification skipped `{label}`: {error}"),
                            }
                        }
                    }
                }
                Err(error) => log::warn!("Audit verification could not list organizations: {error}"),
            }
            tokio::time::sleep(VERIFY_INTERVAL).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::chain::Failure;

    fn report(chain: &str, ok: bool, failures: Vec<Failure>) -> ChainReport {
        ChainReport {
            chain: chain.into(),
            ok,
            rows_checked: 10,
            head_seq: 10,
            unsealed: 0,
            checkpoints_checked: 1,
            failures,
            more_failures: 0,
        }
    }

    #[test]
    fn a_sound_trail_alerts_nobody() {
        let reports = vec![report("data_access", true, vec![]), report("plugin_calls", true, vec![])];
        assert!(failure_notice(&reports).is_none());
        assert!(failure_notice(&[]).is_none());
    }

    #[test]
    fn a_broken_chain_is_named_with_its_first_problem() {
        let broken = report(
            "plugin_calls",
            false,
            vec![Failure { seq: Some(7), rule: "hash".into(), detail: "row 7 was changed".into() }],
        );
        let (title, body) = failure_notice(&[report("data_access", true, vec![]), broken]).unwrap();
        assert_eq!(title, "Audit chain check failed");
        assert!(body.contains("plugin_calls"));
        assert!(!body.contains("data_access"), "a sound chain is not named");
        assert!(body.contains("hash at row 7: row 7 was changed"));
    }

    #[test]
    fn a_failure_without_a_row_still_reads_well() {
        let broken = report(
            "page_visits",
            false,
            vec![Failure { seq: None, rule: "head".into(), detail: "the head is missing".into() }],
        );
        let (_, body) = failure_notice(&[broken]).unwrap();
        assert!(body.contains("head: the head is missing"));
        assert!(!body.contains("at row"));
    }
}
