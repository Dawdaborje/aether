//! The loop that runs jobs.
//!
//! One worker serves every organization. It wakes when told there is work (the HTTP server pings
//! it right after a job is enqueued) and in any case every `poll` seconds. On each wake-up it
//! claims due jobs up to its free capacity and runs them concurrently; on each periodic look it
//! also turns due recurring tasks into jobs, closes jobs whose worker vanished, and now and then
//! deletes old finished jobs.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::Utc;
use serde_json::Value;
use tokio::sync::{Semaphore, watch};

use crate::{
    application::settings::{Scope, get_setting_plain_in},
    messaging,
    plugin_manager::{api::run_system_call, mantle_signals::announce_scopes_changed},
    state::{AppState, Db},
    tenancy::OrgRef,
};

use crate::plugin_files::watch::WatchManager;

use super::{
    nodes::{self, NodeKind},
    queue::{self, Job, Outcome},
    tasks,
};

/// How long a job that makes a database is held: it takes longer than a plugin call.
const DATABASE_LEASE_SECS: i64 = 900;
/// How long to wait for running jobs when shutting down.
const DRAIN_SECS: u64 = 30;
/// How often old finished jobs are deleted.
const PURGE_EVERY: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone)]
pub struct WorkerOptions {
    pub node_id: String,
    pub kind: NodeKind,
    /// Where the control API listens (standalone only).
    pub address: Option<String>,
    /// Queues to serve; empty means all.
    pub queues: Vec<String>,
    pub concurrency: usize,
    pub poll: Duration,
    pub lease_secs: i64,
}

/// A name for this process in `scheduler_nodes` and in the `locked_by` of its jobs.
pub fn new_node_id(kind: NodeKind) -> String {
    format!(
        "{}-{}-{}",
        kind.as_str(),
        std::process::id(),
        crate::access::audit::new_request_id()
            .chars()
            .take(8)
            .collect::<String>()
    )
}

async fn org_names(core: &Db) -> Result<Vec<String>, surrealdb::Error> {
    let mut response = core
        .query("SELECT VALUE db_name FROM organizations;")
        .await?
        .check()?;
    response.take(0)
}

/// An organization's setting, falling back to the global one.
pub async fn number_setting(state: &AppState, org: &OrgRef, key: &str, default: i64) -> i64 {
    for scope in [Scope::Org(org), Scope::Global] {
        if let Ok(Some(value)) = get_setting_plain_in(state, key, scope).await {
            if let Some(number) = value.as_i64() {
                return number;
            }
        }
    }
    default
}

pub async fn bool_setting(state: &AppState, org: &OrgRef, key: &str, default: bool) -> bool {
    for scope in [Scope::Org(org), Scope::Global] {
        if let Ok(Some(value)) = get_setting_plain_in(state, key, scope).await {
            if let Some(flag) = value.as_bool() {
                return flag;
            }
        }
    }
    default
}

/// Run until `shutdown` turns true, then wait for running jobs to finish.
pub async fn run(state: AppState, options: WorkerOptions, mut shutdown: watch::Receiver<bool>) {
    let link = state.scheduler.clone();
    let semaphore = Arc::new(Semaphore::new(options.concurrency));
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => {
            log::error!("scheduler cannot start: {error}");
            return;
        }
    };
    log::info!(
        "Scheduler {} started ({} job(s) at a time, looking every {}s, queues: {})",
        options.node_id,
        options.concurrency,
        options.poll.as_secs(),
        if options.queues.is_empty() {
            "all".to_string()
        } else {
            options.queues.join(", ")
        }
    );

    // File watches follow the scheduler: they run on the node that runs jobs, and stop when it
    // stands down or is paused, so the folders are not listened to twice.
    let mut watches = WatchManager::new(state.clone());
    let mut all_orgs: Vec<String> = Vec::new();
    let mut last_sweep: Option<Instant> = None;
    let mut last_purge = Instant::now();
    let mut standing_down = false;
    loop {
        if *shutdown.borrow() {
            break;
        }
        let sweep = last_sweep.is_none_or(|at| at.elapsed() >= options.poll) || link.take_reload();
        let mut orgs = link.take_hot();
        if sweep {
            last_sweep = Some(Instant::now());
            if let Err(error) = nodes::announce(
                &core,
                &options.node_id,
                options.kind,
                options.address.as_deref(),
                &options.queues,
            )
            .await
            {
                log::warn!("scheduler heartbeat failed: {error}");
            }
            let must_stand_down = options.kind == NodeKind::Embedded
                && nodes::standalone_alive(&core).await.unwrap_or(false);
            if must_stand_down != standing_down {
                standing_down = must_stand_down;
                if standing_down {
                    log::info!("A standalone scheduler is running; the embedded one stands down");
                } else {
                    log::info!("No standalone scheduler is alive; the embedded one takes over");
                }
            }
            match org_names(&core).await {
                Ok(all) => {
                    orgs.extend(all.iter().cloned());
                    all_orgs = all;
                }
                Err(error) => log::warn!("scheduler could not list organizations: {error}"),
            }
        }
        orgs.sort();
        orgs.dedup();

        if standing_down || link.is_paused() {
            watches.stop_all();
        } else if sweep {
            watches.sync(&all_orgs).await;
        }
        if !standing_down && !link.is_paused() {
            let purge = sweep && last_purge.elapsed() >= PURGE_EVERY;
            if purge {
                last_purge = Instant::now();
            }
            for org in orgs {
                process_org(&state, &options, &semaphore, &org, sweep, purge).await;
            }
        }

        let until_sweep = options
            .poll
            .saturating_sub(last_sweep.map_or(Duration::ZERO, |at| at.elapsed()));
        tokio::select! {
            () = link.wait(until_sweep.max(Duration::from_millis(50))) => {}
            _ = shutdown.changed() => {}
        }
    }

    watches.stop_all();
    log::info!(
        "Scheduler {} stopping; waiting for running jobs",
        options.node_id
    );
    let drained = tokio::time::timeout(
        Duration::from_secs(DRAIN_SECS),
        semaphore.acquire_many(u32::try_from(options.concurrency).unwrap_or(u32::MAX)),
    )
    .await;
    if drained.is_err() {
        log::warn!(
            "Some jobs were still running after {DRAIN_SECS}s; they will be run again when their lease ends"
        );
    }
    if let Err(error) = nodes::retire(&core, &options.node_id).await {
        log::warn!("scheduler could not retire its node row: {error}");
    }
}

async fn process_org(
    state: &AppState,
    options: &WorkerOptions,
    semaphore: &Arc<Semaphore>,
    org_db: &str,
    sweep: bool,
    purge: bool,
) {
    let org = OrgRef {
        slug: org_db.to_string(),
        db_name: org_db.to_string(),
    };
    // Turning background jobs off stops the organization's own work, not the databases the kernel has to make.
    let enabled = bool_setting(state, &org, "scheduler.enabled", true).await;
    let db = match state.org(org_db).await {
        Ok(db) => db,
        Err(error) => {
            log::warn!("scheduler cannot open organization `{org_db}`: {error}");
            return;
        }
    };
    if sweep && enabled {
        let backoff = number_setting(state, &org, "scheduler.retry_backoff_secs", 30).await;
        match tasks::run_due(&db, Utc::now(), backoff).await {
            Ok(fired) => {
                for task in fired {
                    log::info!(
                        "{org_db}: task {}.{} {} (slot {})",
                        task.plugin,
                        task.task,
                        if task.skipped {
                            "skipped, too late"
                        } else {
                            "queued a job"
                        },
                        task.slot
                    );
                }
            }
            Err(error) => log::warn!("{org_db}: scheduled tasks could not be checked: {error}"),
        }
        match queue::fail_abandoned(&db).await {
            Ok(0) => {}
            Ok(count) => log::warn!(
                "{org_db}: {count} job(s) lost their worker and are out of attempts; marked failed"
            ),
            Err(error) => log::warn!("{org_db}: abandoned jobs could not be checked: {error}"),
        }
        if purge {
            let ok = number_setting(state, &org, "scheduler.job_retention_days", 7)
                .await
                .max(1);
            let bad = number_setting(state, &org, "scheduler.failed_job_retention_days", 30)
                .await
                .max(1);
            let days = number_setting(state, &org, "automation.run_keep_days", 90).await.max(1);
            if let Err(error) = db
                .query("DELETE automation_runs WHERE queued_at < time::now() - <duration> $keep RETURN NONE;")
                .bind(("keep", format!("{days}d")))
                .await
                .and_then(|response| response.check())
            {
                log::warn!("{org_db}: old automation runs could not be deleted: {error}");
            }
            match queue::purge(&db, ok, bad).await {
                Ok(0) => {}
                Ok(count) => log::info!("{org_db}: deleted {count} old finished job(s)"),
                Err(error) => log::warn!("{org_db}: old jobs could not be deleted: {error}"),
            }
        }
    }
    if sweep
        && enabled
        && let Err(error) = crate::automation::schedule(state, org_db, Utc::now()).await
    {
        log::warn!("{org_db}: scheduled automations could not be checked: {error}");
    }
    if sweep
        && enabled
        && let Err(error) = Box::pin(crate::approvals::sweep(state, org_db, Utc::now())).await
    {
        log::warn!("{org_db}: approval deadlines could not be checked: {error}");
    }
    if enabled
        && let Err(error) = crate::automation::drain(state, org_db, 100).await
    {
        log::warn!("{org_db}: automation triggers could not be handled: {error}");
    }
    // Database jobs first, whatever queues this worker serves, held for longer.
    let mut databases_only = true;
    loop {
        let free = semaphore.available_permits();
        if free == 0 {
            break;
        }
        let free = i64::try_from(free).unwrap_or(i64::MAX);
        let kind = crate::kernel::host::org::DATABASE_JOB;
        let lease_secs = if databases_only { DATABASE_LEASE_SECS } else { options.lease_secs };
        let claimed = if databases_only {
            queue::claim_filtered(&db, &options.node_id, &[], free, lease_secs, kind, "").await
        } else {
            queue::claim_filtered(&db, &options.node_id, &options.queues, free, lease_secs, "", kind).await
        };
        let jobs = match claimed {
            Ok(jobs) => jobs,
            Err(error) => {
                log::warn!("{org_db}: jobs could not be claimed: {error}");
                break;
            }
        };
        if jobs.is_empty() {
            if databases_only && enabled {
                databases_only = false;
                continue;
            }
            break;
        }
        for job in jobs {
            let Ok(permit) = semaphore.clone().acquire_owned().await else {
                return;
            };
            let (state, db, node, org_db) = (
                state.clone(),
                db.clone(),
                options.node_id.clone(),
                org_db.to_string(),
            );
            // Leave a margin so the job is closed before its lease could run out.
            let time_limit =
                Duration::from_secs(u64::try_from(lease_secs - 5).unwrap_or(5).max(5));
            tokio::spawn(async move {
                let _permit = permit;
                run_job(&state, &db, &node, &org_db, job, time_limit).await;
                // There may be more waiting now that a place is free.
                state.scheduler.wake_local(&org_db);
            });
        }
    }
}

/// Run a database job's `then` function with `{ key, ok, error? }`, and have open browsers read the scope's keys again.
/// Called directly, not queued, so it arrives where background jobs are off.
async fn answer_database_job(state: &AppState, org_db: &str, job: &Job, error: Option<&str>) -> Result<(), String> {
    let (Some(plugin), Some(function)) = (&job.plugin, &job.function) else {
        return Err("the job names no plugin function".into());
    };
    let key = job.payload.as_ref().and_then(|payload| payload.get("key")).cloned().unwrap_or_default();
    let mut answer = serde_json::json!({ "key": key, "ok": error.is_none() });
    if let Some(error) = error {
        answer["error"] = error.into();
    }
    run_system_call(state, org_db, plugin, function, answer, &format!("job-{}", job.key))
        .await
        .map_err(|error| format!("{plugin}.{function}: {}", error.message))?;
    announce_scopes_changed(&state.notifications, org_db);
    Ok(())
}

/// Why a job's attempt failed.
struct JobFailure {
    message: String,
    permanent: bool,
}

async fn execute(state: &AppState, org_db: &str, job: &Job) -> Result<(), JobFailure> {
    let payload = job
        .payload
        .clone()
        .unwrap_or(Value::Object(serde_json::Map::new()));
    match job.kind.as_str() {
        "plugin" => {
            let (Some(plugin), Some(function)) = (&job.plugin, &job.function) else {
                return Err(JobFailure {
                    message: "the job names no plugin function".into(),
                    permanent: true,
                });
            };
            let request_id = format!("job-{}", job.key);
            // A job that asked for it runs as that person, under their roles and record rules.
            let called = match job.run_as.as_deref() {
                Some(user) => {
                    crate::plugin_manager::api::run_user_call(state, org_db, user, plugin, function, payload, &request_id).await
                }
                None => run_plugin_job(state, org_db, job, plugin, function, payload, &request_id).await,
            };
            called
                .map(|_| ())
                .map_err(|error| JobFailure {
                    message: format!("{plugin}.{function}: {}", error.message),
                    permanent: error.permanent,
                })
        }
        crate::automation::KIND => crate::automation::run(state, org_db, job)
            .await
            .map_err(|(message, permanent)| JobFailure { message, permanent }),
        crate::inbound::KIND => crate::inbound::run_queued(state, org_db, job)
            .await
            .map_err(|(message, permanent)| JobFailure { message, permanent }),
        crate::ai_jobs::KIND => crate::ai_jobs::run(state, org_db, job)
            .await
            .map_err(|(message, permanent)| JobFailure { message, permanent }),
        crate::import::job::KIND => crate::import::job::run(state, org_db, job)
            .await
            .map_err(|(message, permanent)| JobFailure { message, permanent }),
        crate::export::job::KIND => crate::export::job::run(state, org_db, job)
            .await
            .map_err(|(message, permanent)| JobFailure { message, permanent }),
        crate::report_job::KIND => crate::report_job::run(state, org_db, job)
            .await
            .map_err(|(message, permanent)| JobFailure { message, permanent }),
        crate::webhooks::KIND => crate::webhooks::run(state, org_db, job)
            .await
            .map_err(|(message, permanent)| JobFailure { message, permanent }),
        crate::ocr_jobs::KIND => crate::ocr_jobs::run(state, org_db, job)
            .await
            .map_err(|(message, permanent)| JobFailure { message, permanent }),
        crate::kernel::host::org::DATABASE_JOB => {
            let failed = |message: String| JobFailure { message, permanent: false };
            let core = state.core().await.map_err(|error| failed(error.to_string()))?;
            let db = state.org(org_db).await.map_err(|error| failed(error.to_string()))?;
            crate::kernel::host::org::run_database_job(state.databases(), &core, &db, org_db, job).await.map_err(failed)?;
            answer_database_job(state, org_db, job, None).await.map_err(failed)
        }
        "communication" => messaging::deliver(state, org_db, &payload)
            .await
            .map_err(|error| JobFailure {
                message: error.message,
                permanent: error.permanent,
            }),
        other => Err(JobFailure {
            message: format!("unknown job kind `{other}`"),
            permanent: true,
        }),
    }
}

/// A plugin job run as the kernel. A plugin that keeps its data per scope (one database per company) is served in a key
/// of that scope: the one the job was queued in; a recurring task, which was queued in none, runs once for every key the
/// scope's provider lists, so each company gets its own upkeep. Anything else runs as it always did.
pub async fn run_plugin_job(
    state: &AppState,
    org_db: &str,
    job: &Job,
    plugin: &str,
    function: &str,
    payload: Value,
    request_id: &str,
) -> Result<Value, crate::plugin_manager::api::SystemCallError> {
    use crate::plugin_manager::api::{run_system_call_in_scope, scope_entries, scope_of_plugin};
    let Some(spec) = scope_of_plugin(state, org_db, plugin).await else {
        return run_system_call(state, org_db, plugin, function, payload, request_id).await;
    };
    let entries = scope_entries(state, org_db, &spec).await;
    let key_of = |entry: &Value| entry.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
    // Queued while a request was in one key: run in that key.
    if let Some(stamp) = job.scope.as_deref().and_then(|stamp| stamp.strip_prefix(&format!("{spec}:"))) {
        let visited = entries.iter().find(|entry| key_of(entry) == stamp).cloned().unwrap_or(Value::Null);
        return run_system_call_in_scope(state, org_db, plugin, function, payload, request_id, (spec.clone(), stamp.to_string(), visited)).await;
    }
    // A recurring task: once for every key.
    if job.task.is_some() && !entries.is_empty() {
        let mut failures = Vec::new();
        let mut permanent = true;
        for entry in &entries {
            let key = key_of(entry);
            if let Err(error) =
                run_system_call_in_scope(state, org_db, plugin, function, payload.clone(), request_id, (spec.clone(), key.clone(), entry.clone())).await
            {
                permanent &= error.permanent;
                failures.push(format!("{key}: {}", error.message));
            }
        }
        return match failures.is_empty() {
            true => Ok(Value::Null),
            false => Err(crate::plugin_manager::api::SystemCallError { status: 500, permanent, message: failures.join("; ") }),
        };
    }
    run_system_call(state, org_db, plugin, function, payload, request_id).await
}

/// Run one claimed job and record how it went.
pub async fn run_job(
    state: &AppState,
    db: &Db,
    node: &str,
    org_db: &str,
    job: Job,
    time_limit: Duration,
) {
    let started = Instant::now();
    let outcome = match tokio::time::timeout(
        time_limit,
        crate::plugin_manager::runtime::in_background(execute(state, org_db, &job)),
    )
    .await {
        Ok(result) => result,
        Err(_) => Err(JobFailure {
            message: format!("it ran longer than {}s", time_limit.as_secs()),
            permanent: false,
        }),
    };
    let label = match (&job.plugin, &job.function) {
        (Some(plugin), Some(function)) => format!("{plugin}.{function}"),
        _ => job.kind.clone(),
    };
    match outcome {
        Ok(()) => match queue::complete(db, node, &job.key).await {
            Ok(true) => log::info!(
                "{org_db}: job {} ({label}) succeeded in {}ms (attempt {})",
                job.key,
                started.elapsed().as_millis(),
                job.attempts
            ),
            Ok(false) => log::warn!(
                "{org_db}: job {} ({label}) finished but its lease had passed to another worker",
                job.key
            ),
            Err(error) => log::error!(
                "{org_db}: job {} ({label}) succeeded but could not be recorded: {error}",
                job.key
            ),
        },
        Err(failure) => {
            match queue::fail(db, node, &job, &failure.message, failure.permanent).await {
                Ok(None) => log::warn!(
                    "{org_db}: job {} ({label}) failed but its lease had passed to another worker: {}",
                    job.key,
                    failure.message
                ),
                Ok(Some(Outcome::Retry { in_secs })) => log::warn!(
                    "{org_db}: job {} ({label}) failed, attempt {} of {}; trying again in {in_secs}s: {}",
                    job.key,
                    job.attempts,
                    job.max_attempts,
                    failure.message
                ),
                Ok(Some(Outcome::Failed)) => {
                    log::error!("{org_db}: job {} ({label}) failed for good: {}", job.key, failure.message);
                    // Told from outside the job, so a cut-off attempt is reported too.
                    if job.kind == crate::kernel::host::org::DATABASE_JOB
                        && let Err(error) = answer_database_job(state, org_db, &job, Some(&failure.message)).await
                    {
                        log::error!("{org_db}: job {}: the plugin could not be told: {error}", job.key);
                    }
                }
                Err(error) => log::error!(
                    "{org_db}: job {} ({label}) failed and could not be recorded: {error}",
                    job.key
                ),
            }
        }
    }
}
