//! An export as a job (table `export_jobs`): who asked, what they asked for, and the file it came to.
//!
//! Every written export has a row, so its file can be downloaded once, by the person who asked, from
//! `/api/ui/exports/<ulid>`, until the row expires ([`EXPORT_TTL_SECS`] after the file is written); then
//! [`purge_expired`] deletes the row and the file. An export with more records than
//! `export.sync_max_rows` is queued and written in the background, **as the person who asked**
//! ([`execute`] with their host context), so their record and field rules apply as for a read.

use aether_report::data_export::{Choice, DEFAULT_MAX_ROWS, DataFormat};
use aether_storage::{MediaBackend, MediaKey, StorageError};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};

use crate::databases::Db;
use crate::kernel::{HostError, PluginHostContext};
use crate::kernel::host::import::{ExportPlan, WrittenExport, setting, write_export_upto};
use crate::scheduler::queue::{self, NewJob};

pub const KIND: &str = "export";
pub const QUEUE: &str = "export";
/// How long a written export can be downloaded.
pub const EXPORT_TTL_SECS: i64 = 86_400;

/// Where the person who asked downloads the file.
pub fn download_link(ulid: &str) -> String {
    format!("/api/ui/exports/{ulid}")
}

fn plan_json(plan: &ExportPlan) -> Value {
    json!({
        "model": plan.model,
        "filter": plan.filter,
        "columns": plan.columns,
        "format": plan.choice.format.extension(),
        "switched_from": plan.choice.switched_from.map(DataFormat::extension),
        "notation": plan.notation,
        "template": plan.template,
        "title": plan.title,
    })
}

fn format_of(value: &Value) -> Option<DataFormat> {
    value.as_str().and_then(|text| DataFormat::parse(text).ok().flatten())
}

fn plan_from(value: &Value) -> Option<ExportPlan> {
    Some(ExportPlan {
        model: value["model"].as_str()?.to_string(),
        filter: value["filter"].as_object().cloned().unwrap_or_else(Map::new),
        columns: value["columns"].as_array()?.iter().filter_map(|c| c.as_str().map(str::to_string)).collect(),
        choice: Choice { format: format_of(&value["format"])?, switched_from: format_of(&value["switched_from"]) },
        notation: serde_json::from_value(value["notation"].clone()).ok().flatten(),
        template: value["template"].as_str().map(str::to_string),
        title: value["title"].as_str().map(str::to_string),
    })
}

/// Make the job row; with `status == "queued"` also queue the background run. Returns its id.
/// If the run cannot be queued, the row is marked failed with the reason and the error returned.
pub async fn create(db: &Db, plugin: &str, user: &str, plan: &ExportPlan, status: &str, callback: Option<Value>) -> Result<String, HostError> {
    let mut response = db
        .query(format!(
            "CREATE export_jobs SET ulid = rand::ulid(), plugin = $plugin, model = $model, user = $user, plan = $plan, \
             status = $status, format = $format, callback = $callback, expires_at = time::now() + {EXPORT_TTL_SECS}s RETURN ulid;"
        ))
        .bind(("plugin", plugin.to_string()))
        .bind(("model", plan.model.clone()))
        .bind(("user", user.to_string()))
        .bind(("plan", plan_json(plan)))
        .bind(("status", status.to_string()))
        .bind(("format", plan.choice.format.extension()))
        .bind(("callback", callback))
        .await?
        .check()?;
    let made: Vec<Value> = response.take(0)?;
    let ulid = made.first().and_then(|r| r.get("ulid")).and_then(Value::as_str).unwrap_or_default().to_string();
    if status == "queued" {
        if let Err(error) = enqueue(db, &ulid, 0).await {
            let message = format!("the export could not be queued: {error}");
            fail(db, &ulid, &message).await?;
            return Err(HostError::Message(message));
        }
    }
    Ok(ulid)
}

/// Queue the background run of job `ulid`, to start in `delay_secs` seconds.
pub async fn enqueue(db: &Db, ulid: &str, delay_secs: i64) -> Result<(), queue::QueueError> {
    let mut job = NewJob::new(KIND, QUEUE);
    job.payload = Some(json!({ "job": ulid }));
    job.max_attempts = 3;
    if delay_secs > 0 {
        job.run_at = Utc::now() + chrono::Duration::seconds(delay_secs);
    }
    job.enqueued_by = Some("system:export".into());
    queue::enqueue(db, job).await.map(|_| ())
}

/// The stored job, as JSON, or `None`.
pub async fn find(db: &Db, ulid: &str) -> Result<Option<Value>, surrealdb::Error> {
    let mut response = db
        .query("SELECT * FROM export_jobs WHERE ulid = $ulid LIMIT 1;")
        .bind(("ulid", ulid.to_string()))
        .await?
        .check()?;
    let rows: Vec<Value> = response.take(0)?;
    Ok(rows.into_iter().next())
}

/// The file is written: the job is done and its link lives [`EXPORT_TTL_SECS`] from now.
pub async fn finish(db: &Db, ulid: &str, written: &WrittenExport) -> Result<(), surrealdb::Error> {
    db.query(format!(
        "UPDATE export_jobs SET status = 'done', rows = $rows, bytes = $bytes, storage_key = $key, finished_at = time::now(), \
         expires_at = time::now() + {EXPORT_TTL_SECS}s WHERE ulid = $ulid;"
    ))
    .bind(("rows", written.rows as i64))
    .bind(("bytes", written.bytes as i64))
    .bind(("key", written.storage_key.clone()))
    .bind(("ulid", ulid.to_string()))
    .await?
    .check()?;
    Ok(())
}

pub async fn fail(db: &Db, ulid: &str, message: &str) -> Result<(), surrealdb::Error> {
    db.query("UPDATE export_jobs SET status = 'failed', error = $error, finished_at = time::now() WHERE ulid = $ulid;")
        .bind(("error", message.to_string()))
        .bind(("ulid", ulid.to_string()))
        .await?
        .check()?;
    Ok(())
}

/// Write a queued job's file as `reader`, the host context of the person who asked (it must hold
/// `db::query`), and mark the job done. At most `export.max_rows` records, counted while writing, so
/// records added since the export was asked for cannot push it past the limit.
pub async fn execute(reader: &PluginHostContext, row: &Value) -> Result<WrittenExport, HostError> {
    let ulid = row["ulid"].as_str().unwrap_or_default();
    let plan = plan_from(&row["plan"]).ok_or_else(|| HostError::Message("the export's plan cannot be read".into()))?;
    reader
        .db
        .query("UPDATE export_jobs SET status = 'running' WHERE ulid = $ulid;")
        .bind(("ulid", ulid.to_string()))
        .await?
        .check()?;
    let values = crate::kernel::host::settings_read::effective_settings(reader, &["export.max_rows"]).await;
    let written = write_export_upto(reader, &plan, setting(&values, "export.max_rows", DEFAULT_MAX_ROWS)).await?;
    finish(&reader.db, ulid, &written).await?;
    Ok(written)
}

/// Delete the finished (`done` or `failed`) jobs past their expiry and their files; a queued or
/// running job is never deleted under its run. Failures are logged, never returned: a
/// file that could not be deleted keeps its row, so the next purge tries again.
pub async fn purge_expired(db: &Db, media: &dyn MediaBackend) {
    let found = db
        .query("SELECT ulid, plugin, storage_key FROM export_jobs WHERE expires_at < time::now() AND status IN ['done', 'failed'] LIMIT 100;")
        .await
        .and_then(|response| response.check())
        .and_then(|mut response| response.take::<Vec<Value>>(0));
    let rows = match found {
        Ok(rows) => rows,
        Err(error) => {
            log::warn!("export purge: {error}");
            return;
        }
    };
    for row in rows {
        let ulid = row["ulid"].as_str().unwrap_or_default().to_string();
        if let (Some(plugin), Some(key)) = (row["plugin"].as_str(), row["storage_key"].as_str()) {
            // The key as `kernel::host::storage::plugin_key` makes it.
            match MediaKey::parse(&format!("plugins/{plugin}/{key}")) {
                Ok(full) => match media.delete(&full).await {
                    Ok(()) | Err(StorageError::NotFound(_)) => {}
                    Err(error) => {
                        log::warn!("export purge: the file of {ulid}: {error}");
                        continue;
                    }
                },
                Err(error) => log::warn!("export purge: the file of {ulid}: {error}"),
            }
        }
        if let Err(error) = db.query("DELETE export_jobs WHERE ulid = $ulid;").bind(("ulid", ulid.clone())).await.and_then(|r| r.check()) {
            log::warn!("export purge: {ulid}: {error}");
        }
    }
}

fn expires_at(job: &Value) -> Option<DateTime<Utc>> {
    let text = job["expires_at"].as_str()?;
    let text = text.strip_prefix("d'").and_then(|t| t.strip_suffix('\'')).unwrap_or(text);
    DateTime::parse_from_rfc3339(text).ok().map(|t| t.with_timezone(&Utc))
}

/// Whether `user` (a `users:…` id, as a signed-in member's identity gives it) may download the job's
/// file at `now`: they asked for it, it is written and it has not expired.
pub fn can_download(job: &Value, user: &str, now: DateTime<Utc>) -> bool {
    !user.is_empty()
        && job["user"].as_str() == Some(user)
        && job["status"].as_str() == Some("done")
        && job["storage_key"].is_string()
        && expires_at(job).is_some_and(|at| at > now)
}

/// The download's `Content-Type` and file name, `<model>-<YYYY-MM-DD>.<extension>`.
pub fn download_headers(job: &Value, today: DateTime<Utc>) -> (&'static str, String) {
    let format = format_of(&job["format"]).unwrap_or(DataFormat::Csv);
    let model = job["model"].as_str().unwrap_or("export");
    (format.content_type(), format!("{model}-{}.{}", today.format("%Y-%m-%d"), format.extension()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(user: &str, status: &str, expires: DateTime<Utc>) -> Value {
        json!({ "user": user, "status": status, "storage_key": "exports/invoice-1.csv", "expires_at": expires.to_rfc3339() })
    }

    #[test]
    fn can_download_only_the_owner_before_expiry() {
        let now = Utc::now();
        let later = now + chrono::Duration::hours(1);
        assert!(can_download(&job("users:u1", "done", later), "users:u1", now));
        assert!(!can_download(&job("users:u1", "done", later), "users:u2", now), "someone else");
        assert!(!can_download(&job("users:u1", "queued", later), "users:u1", now), "not written yet");
        assert!(!can_download(&job("users:u1", "done", now - chrono::Duration::seconds(1)), "users:u1", now), "expired");
        assert!(!can_download(&job("", "done", later), "", now), "no owner is nobody's");
    }

    #[test]
    fn the_plan_survives_the_job_row() {
        let plan = ExportPlan {
            model: "invoice".into(),
            filter: json!({ "amount": { "gt": 1 } }).as_object().cloned().unwrap_or_default(),
            columns: vec!["id".into(), "title".into()],
            choice: Choice { format: DataFormat::CsvGz, switched_from: Some(DataFormat::Xlsx) },
            notation: crate::import::mapping::Notation::for_locale("fr"),
            template: Some("tickets.typ".into()),
            title: Some("Tickets".into()),
        };
        let back = plan_from(&plan_json(&plan)).expect("readable");
        assert_eq!((back.template, back.title), (plan.template, plan.title));
        assert_eq!((back.model, back.filter, back.columns, back.choice, back.notation), (plan.model, plan.filter, plan.columns, plan.choice, plan.notation));
    }

    #[test]
    fn the_file_is_named_after_the_model_and_the_day() {
        let day = DateTime::parse_from_rfc3339("2026-11-29T10:00:00Z").expect("date").with_timezone(&Utc);
        let (kind, name) = download_headers(&json!({ "model": "invoice", "format": "csv.gz" }), day);
        assert_eq!(kind, "application/gzip");
        assert_eq!(name, "invoice-2026-11-29.csv.gz");
    }
}
