//! An export as a scheduler job: the file written as the person who asked, then a notification with
//! its link and the plugin's callback. The job row and the writing are in `aether_kernel::export::job`.
//!
//! shortcut: one run per job, no slices or checkpoint (writers cannot resume); add slicing if exports
//! regularly exceed the scheduler's job time limit.

pub use aether_kernel::export::job::*;

use serde_json::{Value, json};

use crate::notifications::{Audience, Level, NewNotification};
use crate::scheduler::queue::{self, Job, NewJob};
use crate::state::{AppState, Db};

pub type Failure = (String, bool);

/// Run a queued export.
pub async fn run(state: &AppState, org_db: &str, job: &Job) -> Result<(), Failure> {
    let payload = job.payload.clone().unwrap_or(Value::Null);
    let ulid = payload["job"].as_str().ok_or(("the job names no export".to_string(), true))?.to_string();
    let db = state.org(org_db).await.map_err(|e| (format!("the database: {e}"), false))?;
    let Some(row) = find(&db, &ulid).await.map_err(|e| (format!("the database: {e}"), false))? else {
        return Ok(()); // purged meanwhile
    };
    if !matches!(row["status"].as_str(), Some("queued" | "running")) {
        return Ok(());
    }
    let user = row["user"].as_str().unwrap_or_default().to_string();
    match write(state, org_db, &row).await {
        Ok(()) => {
            let done = find(&db, &ulid).await.ok().flatten().unwrap_or(Value::Null);
            let body = format!("{} rows, {}", done["rows"].as_u64().unwrap_or(0), done["format"].as_str().unwrap_or_default().to_uppercase());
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
