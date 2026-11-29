//! An export as a scheduler job: the file written as the person who asked, then a notification with
//! its link and the plugin's callback. The job row and the writing are in `aether_kernel::export::job`.
//!
//! shortcut: one run per job, no slices or checkpoint (writers cannot resume); add slicing if exports
//! regularly exceed the scheduler's job time limit.
//!
//! A run has its own [`deadline`], shorter than the scheduler's time limit, so an export that takes too
//! long is marked failed and the person told, instead of being cut off without a word. At most
//! [`MAX_RUNNING`] exports run at once in a process; another waits [`BUSY_DELAY_SECS`] and tries again.

use std::time::Duration;

use tokio::sync::Semaphore;

pub use aether_kernel::export::job::*;

use serde_json::{Value, json};

use crate::notifications::{Audience, Level, NewNotification};
use crate::scheduler::queue::{self, Job, NewJob};
use crate::state::{AppState, Db};

pub type Failure = (String, bool);

/// Background exports running at once in this process; each holds its file in memory.
pub const MAX_RUNNING: usize = 2;
/// Places for running exports; tests may hold them.
pub static RUNNING: Semaphore = Semaphore::const_new(MAX_RUNNING);
/// How long an export waits when [`MAX_RUNNING`] are running.
pub const BUSY_DELAY_SECS: i64 = 30;

/// How long one run may write: the scheduler's lease less a margin, so the run is closed before the
/// scheduler's own time limit (`lease_secs - 5`) drops it. At least 10 s.
pub fn deadline(lease_secs: i64) -> Duration {
    Duration::from_secs(u64::try_from(lease_secs - 15).unwrap_or(0).max(10))
}

/// Run a queued export.
pub async fn run(state: &AppState, org_db: &str, job: &Job) -> Result<(), Failure> {
    run_within(state, org_db, job, deadline(state.config.scheduler.lease_secs)).await
}

/// [`run`], writing for at most `limit`.
pub async fn run_within(state: &AppState, org_db: &str, job: &Job, limit: Duration) -> Result<(), Failure> {
    let payload = job.payload.clone().unwrap_or(Value::Null);
    let ulid = payload["job"].as_str().ok_or(("the job names no export".to_string(), true))?.to_string();
    let db = state.org(org_db).await.map_err(|e| (format!("the database: {e}"), false))?;
    let Some(row) = find(&db, &ulid).await.map_err(|e| (format!("the database: {e}"), false))? else {
        return Ok(()); // purged meanwhile
    };
    if !matches!(row["status"].as_str(), Some("queued" | "running")) {
        return Ok(());
    }
    let Ok(_place) = RUNNING.try_acquire() else {
        // Not an attempt: the same export is queued again for later.
        return enqueue(&db, &ulid, BUSY_DELAY_SECS).await.map_err(|e| (format!("the export could not be queued again: {e}"), false));
    };
    let user = row["user"].as_str().unwrap_or_default().to_string();
    let written = tokio::time::timeout(limit, write(state, org_db, &row))
        .await
        .unwrap_or_else(|_| Err((format!("too large to export within {} s; narrow the filter", limit.as_secs()), true)));
    match written {
        Ok(()) => {
            let done = find(&db, &ulid).await.ok().flatten().unwrap_or(Value::Null);
            let body = format!(
                "{} rows, {}. Rows changed while it ran may or may not be included.",
                done["rows"].as_u64().unwrap_or(0),
                done["format"].as_str().unwrap_or_default().to_uppercase()
            );
            tell(state, org_db, &user, Level::Info, "Your export is ready", body, Some(download_link(&ulid))).await;
            call_back(state, &db, org_db, &ulid).await;
            Ok(())
        }
        Err((message, permanent)) => {
            if permanent || job.attempts >= job.max_attempts {
                if let Err(error) = fail(&db, &ulid, &message).await {
                    log::error!("{org_db}: export {ulid} could not be marked failed: {error}");
                }
                tell(state, org_db, &user, Level::Error, "Your export failed", message, None).await;
                call_back(state, &db, org_db, &ulid).await;
                return Ok(());
            }
            Err((message, false))
        }
    }
}

/// Write the file as the person who asked, through their rules, never with more rights.
async fn write(state: &AppState, org_db: &str, row: &Value) -> Result<(), Failure> {
    let ulid = row["ulid"].as_str().unwrap_or_default();
    let (user, plugin, model) = (
        row["user"].as_str().unwrap_or_default(),
        row["plugin"].as_str().unwrap_or_default(),
        row["model"].as_str().unwrap_or_default(),
    );
    let (_, mut host) = crate::plugin_manager::api::host_for_user(state, org_db, user, plugin, &format!("export:{model}"), &format!("export-{ulid}"))
        .await
        .map_err(|e| (e.message, e.permanent))?;
    // As for `export::run`: exporting is allowed by `export::run`, the reading needs no other capability.
    host.granted_capabilities.insert("db::query".into());
    execute(&host, row).await.map(|_| ()).map_err(|error| {
        let permanent = !matches!(error, crate::kernel::HostError::Db(_)) && !error.to_string().contains("storage is unavailable");
        (error.to_string(), permanent)
    })
}

async fn tell(state: &AppState, org_db: &str, user: &str, level: Level, title: &str, body: String, link: Option<String>) {
    let new = NewNotification {
        source: "kernel".into(),
        level,
        title: title.into(),
        body: Some(body),
        link,
        payload: None,
        audience: Audience::Actors { actors: vec![user.to_string()] },
        expires_in_secs: Some(EXPORT_TTL_SECS as u64),
    };
    if let Err(error) = state.notify(org_db, new).await {
        log::warn!("{org_db}: the export notification for {user} could not be sent: {error}");
    }
}

/// Tell the plugin function that asked, if one did, how the export ended.
async fn call_back(state: &AppState, db: &Db, org_db: &str, ulid: &str) {
    let Ok(Some(job)) = find(db, ulid).await else {
        return;
    };
    let Some(callback) = job.get("callback").filter(|c| c.is_object()) else {
        return;
    };
    let (Some(plugin), Some(function)) = (callback.get("plugin").and_then(Value::as_str), callback.get("function").and_then(Value::as_str)) else {
        return;
    };
    let done = job["status"].as_str() == Some("done");
    let mut queued = NewJob::new("plugin", "default");
    queued.plugin = Some(plugin.to_string());
    queued.function = Some(function.to_string());
    queued.payload = Some(json!({
        "event": "export.done",
        "job": ulid,
        "status": job.get("status"),
        "model": job.get("model"),
        "format": job.get("format"),
        "rows": job.get("rows"),
        "bytes": job.get("bytes"),
        "storage_key": job.get("storage_key"),
        "download": done.then(|| download_link(ulid)),
        "error": job.get("error"),
        "ref": callback.get("ref"),
    }));
    queued.enqueued_by = Some("system:export".into());
    if let Err(error) = queue::enqueue(db, queued).await {
        log::warn!("{org_db}: the export callback to `{plugin}.{function}` could not be queued: {error}");
    }
    state.scheduler.wake(org_db);
}
