//! `aether import`: the Import screen from the command line.
//!
//! The file is stored for the model's plugin and imported by the same job, as the member named by
//! `--username`, under their rules. The server does not need to be running: the job is run here unless a
//! scheduler takes it first.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::Duration;

use aether_core::plugin_manager::api::run_user_call;
use aether_core::scheduler::{queue, worker};
use aether_core::state::AppState;
use serde_json::{Value, json};

use super::args::Args;
use super::db::DbContext;

/// Refused rows printed; all of them are in the job's error file.
const SHOWN_ERRORS: u64 = 200;

/// `Ok(false)` when the job failed or refused a row.
pub async fn run(ctx: DbContext, args: &Args) -> Result<bool, String> {
    // clap's `requires_all` guarantees these.
    let (Some(org), Some(login), Some(model), Some(file)) = (&args.org, &args.username, &args.model, &args.file) else {
        return Err("--import needs --org, --username, --model and --file".into());
    };
    let Some((plugin, model)) = model.split_once('.') else {
        return Err(format!("`{model}` is not <plugin>.<model>"));
    };
    let mapping = match &args.mapping {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Some(serde_json::from_str::<Value>(&text).map_err(|e| format!("{}: {e}", path.display()))?)
        }
        None => None,
    };
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;

    let state = super::commands::state_for(ctx).await?;
    let user = member(&state, org, login).await?;

    let key = storage_key(file, &bytes);
    let media = state.media.org(org).map_err(|e| format!("storage is unavailable ({e})"))?;
    let full = aether_storage::MediaKey::parse(&format!("plugins/{plugin}/{key}")).map_err(|e| e.to_string())?;
    media.put(&full, bytes.into()).await.map_err(|e| format!("storage is unavailable ({e})"))?;

    let call = |function: &'static str, payload: Value| {
        let (state, user) = (&state, &user);
        async move {
            run_user_call(state, org, user, plugin, function, payload, "cli-import")
                .await
                .map_err(|error| error.message)
        }
    };
    let mode = if args.run { "run" } else { "dry_run" };
    let mut request = json!({ "model": model, "storage_key": key, "mode": mode, "force": args.force });
    if let Some(mapping) = mapping {
        request["mapping"] = mapping;
    }
    let started = call("kernel.import_start", request).await?;
    let job = started["job"].as_str().ok_or("the import answered no job")?.to_string();

    let status = loop {
        let status = call("kernel.import_status", json!({ "job": job })).await?;
        if !matches!(status["status"].as_str(), Some("queued" | "running")) {
            break status;
        }
        run_due(&state, org, "import").await?;
    };

    println!("{}", serde_json::to_string_pretty(&report(status.clone())).map_err(|e| e.to_string())?);
    let refused = status["errors"].as_u64().unwrap_or(0);
    if refused > 0 {
        let result = call("kernel.import_result", json!({ "job": job, "only_errors": true, "limit": SHOWN_ERRORS })).await?;
        for row in result["rows"].as_array().into_iter().flatten() {
            eprintln!("row {}: {}", row["row"], row["message"].as_str().unwrap_or("refused"));
        }
        if refused > SHOWN_ERRORS {
            eprintln!("... and {} more", refused - SHOWN_ERRORS);
        }
    }
    if mode == "dry_run" {
        eprintln!("Dry run: nothing was written. Add --run to import.");
    }
    Ok(status["status"].as_str() == Some("done") && refused == 0)
}

/// The job's status without what only says how it was stored.
fn report(mut status: Value) -> Value {
    let columns = status["mapping_used"]["columns"].clone();
    if let Some(map) = status.as_object_mut() {
        for key in ["mapping", "mapping_used", "source_key", "source_kind", "user", "plugin", "file_hash", "headers", "stop_on_error"] {
            map.remove(key);
        }
        if !columns.is_null() {
            map.insert("columns".into(), columns);
        }
    }
    status
}

/// Runs one due job of `queue`, as a scheduler would (it may be another person's), or waits a moment.
pub(super) async fn run_due(state: &AppState, org: &str, queue_name: &str) -> Result<(), String> {
    let db = state.org(org).await.map_err(|e| e.to_string())?;
    let node = format!("cli-{}", std::process::id());
    let lease = state.config.scheduler.lease_secs;
    let jobs = queue::claim_filtered(&db, &node, &[], 1, lease, queue_name, "").await.map_err(|e| e.to_string())?;
    if jobs.is_empty() {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    for claimed in jobs {
        let limit = Duration::from_secs(u64::try_from(lease - 5).unwrap_or(0).max(10));
        worker::run_job(state, &db, &node, org, claimed, limit).await;
    }
    Ok(())
}

/// The account id of `login`, who must be an active member of `org`.
pub(super) async fn member(state: &AppState, org: &str, login: &str) -> Result<String, String> {
    let user = aether_core::roles::core_user_id(state.databases(), login).await.map_err(|e| e.to_string())?;
    let db = state.org(org).await.map_err(|e| e.to_string())?;
    let found: Vec<Value> = db
        .query("SELECT core_user_id FROM org_users WHERE core_user_id = $user AND is_active = true AND deleted_at = NONE LIMIT 1;")
        .bind(("user", user.clone()))
        .await
        .and_then(|response| response.check())
        .and_then(|mut response| response.take(0))
        .map_err(|e| e.to_string())?;
    if found.is_empty() {
        return Err(format!("`{login}` is not an active member of `{org}`"));
    }
    Ok(user)
}

/// Named by the content, so the `--run` after a dry run is of the same file: `import.dry_run_required`
/// checks that.
fn storage_key(file: &Path, bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let extension: String = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("csv")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!("imports/cli-{:016x}.{}", hasher.finish(), extension.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_content_is_the_same_file() {
        let key = storage_key(Path::new("/tmp/My Leads.CSV"), b"a,b");
        assert_eq!(key, storage_key(Path::new("other.csv"), b"a,b"));
        assert_ne!(key, storage_key(Path::new("other.csv"), b"a,c"));
        assert!(key.starts_with("imports/cli-") && key.ends_with(".csv"), "{key}");
    }
}
