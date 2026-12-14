//! What a saved report does later: `report::submit` (run it in the background), `report::subscribe`
//! (get it by email) and `report::board` (the pinned ones as `board` cards).
//! See docs/architecture/views_reports.md.
//!
//! Every run is **as a person**: the one who asked. An emailed report goes only to the subscriber's own
//! address and holds only what they may read, so no one is sent another person's figures.

use chrono::{DateTime, Duration, Months, Utc};
use serde_json::{Map, Value as JsonValue, json};

use crate::scheduler::queue::{self, NewJob};

use super::context::PluginHostContext;
use super::error::HostError;
use super::report_saved::{self, Caller, caller, key, load, rows, text};

/// The job kind the scheduler hands to `aether_core::report_job`.
pub const KIND: &str = "report";
/// Most pinned reports one board runs.
const MAX_BOARD: usize = 12;
/// Most rows an emailed report lists.
const MAX_MAIL_ROWS: usize = 200;

/// When the next email is due.
fn next(every: &str, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
    match every {
        "day" => Some(from + Duration::days(1)),
        "week" => Some(from + Duration::weeks(1)),
        "month" => from.checked_add_months(Months::new(1)),
        _ => None,
    }
}

/// A person, not the system: the job must have someone to run as and to write to.
fn person(ctx: &PluginHostContext) -> Result<Caller, HostError> {
    let caller = caller(ctx)?;
    if caller.system {
        return Err(HostError::Denied("this is for a signed-in person".into()));
    }
    Ok(caller)
}

async fn enqueue(ctx: &PluginHostContext, payload: JsonValue, run_at: DateTime<Utc>, unique: String) -> Result<String, HostError> {
    let services = ctx.services()?;
    let scheduler = services
        .scheduler
        .clone()
        .ok_or_else(|| HostError::Message("background jobs are not available here".into()))?;
    let defaults = scheduler.defaults(&ctx.database).await;
    let mut job = NewJob::new(KIND, "default");
    job.plugin = Some(ctx.plugin_name.clone());
    job.payload = Some(payload);
    job.run_at = run_at;
    job.max_attempts = defaults.max_attempts;
    job.backoff_secs = defaults.backoff_secs;
    job.unique_key = Some(unique);
    job.enqueued_by = ctx.audit.actor.id().map(str::to_string);
    job.request_id = Some(ctx.audit.request_id.clone());
    let made = queue::enqueue(&ctx.db, job)
        .await
        .map_err(|error| HostError::Message(format!("the report could not be queued: {error}")))?;
    scheduler.wake(&ctx.database);
    Ok(made.id)
}

/// `{ saved }` → `{ job_id }`: take a snapshot in the background, as the caller, and tell them.
pub async fn submit(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::query")?;
    let caller = person(ctx)?;
    let saved = key(text(payload, "saved")?);
    load(ctx, &caller, &saved).await?;
    let job = json!({ "do": "snapshot", "saved": saved, "user": caller.name });
    let id = enqueue(ctx, job, Utc::now(), format!("report-run:{saved}:{}", caller.name)).await?;
    Ok(json!({ "ok": true, "data": { "job_id": id } }))
}

/// Queue the email after this one.
pub async fn queue_mail(ctx: &PluginHostContext, saved: &str, user: &str, every: &str, token: &str) -> Result<(), HostError> {
    let Some(at) = next(every, Utc::now()) else {
        return Ok(());
    };
    let job = json!({ "do": "mail", "saved": saved, "user": user, "token": token });
    // One per period: a retried run does not queue the next email twice.
    let unique = format!("report-mail:{token}:{}", at.format("%Y-%m-%d"));
    enqueue(ctx, job, at, unique).await.map(|_| ())
}

/// Whether the subscription a queued email belongs to is still wanted, and how often.
pub async fn wanted(ctx: &PluginHostContext, saved: &str, user: &str, token: &str) -> Result<Option<String>, HostError> {
    let found = rows(
        ctx,
        "SELECT VALUE every FROM report_mail WHERE report = $report AND user = $user AND token = $token;".into(),
        vec![("report", json!(saved)), ("user", json!(user)), ("token", json!(token))],
    )
    .await?;
    Ok(found.first().and_then(JsonValue::as_str).map(str::to_string))
}

/// `{ saved, every }`: `"day"`, `"week"` or `"month"` to get it by email, `"never"` to stop.
pub async fn subscribe(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::query")?;
    let caller = person(ctx)?;
    let saved = key(text(payload, "saved")?);
    let every = text(payload, "every")?;
    if every != "never" && next(every, Utc::now()).is_none() {
        return Err(HostError::InvalidPayload("`every` is \"day\", \"week\", \"month\" or \"never\"".into()));
    }
    load(ctx, &caller, &saved).await?;
    let token = format!("{:032x}", rand::random::<u128>());
    let mut binds = vec![("report", json!(saved)), ("user", json!(caller.name))];
    rows(ctx, "DELETE report_mail WHERE report = $report AND user = $user;".into(), binds.clone()).await?;
    if every != "never" {
        binds.extend([("every", json!(every)), ("token", json!(token))]);
        rows(ctx, "CREATE report_mail SET report = $report, user = $user, every = $every, token = $token RETURN NONE;".into(), binds).await?;
        queue_mail(ctx, &saved, &caller.name, every, &token).await?;
    }
    Ok(json!({ "ok": true, "data": { "every": every } }))
}

fn shown(value: Option<&JsonValue>) -> String {
    match value {
        None | Some(JsonValue::Null) => "(none)".into(),
        Some(JsonValue::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// The dimension and measure names of a stored query, in order.
fn columns(query: &JsonValue) -> (Vec<String>, Vec<String>) {
    let dimensions = query["dimensions"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|d| d.as_str().or_else(|| d["field"].as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let measures = query["measures"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    (dimensions, measures)
}

/// A `report::query` answer (`data`) as plain text lines, for an email.
pub fn as_text(query: &JsonValue, data: &JsonValue) -> String {
    let (dimensions, measures) = columns(query);
    let names: Vec<&String> = dimensions.iter().chain(&measures).collect();
    let line = |row: &JsonValue| names.iter().map(|n| shown(row.get(n.as_str()))).collect::<Vec<_>>().join(" | ");
    let mut out = vec![names.iter().map(|n| n.replace('_', " ")).collect::<Vec<_>>().join(" | ")];
    let found = data["rows"].as_array().map(Vec::as_slice).unwrap_or_default();
    out.extend(found.iter().take(MAX_MAIL_ROWS).map(line));
    if found.len() > MAX_MAIL_ROWS {
        out.push(format!("… and {} more rows", found.len() - MAX_MAIL_ROWS));
    }
    for measure in &measures {
        out.push(format!("Total {}: {}", measure.replace('_', " "), shown(data["total"].get(measure))));
    }
    out.join("\n")
}

/// A saved report's answer as a `board` card: bars for a graph, a table otherwise.
fn card(report: &JsonValue, data: &JsonValue) -> JsonValue {
    let (dimensions, measures) = columns(&report["query"]);
    let found = data["rows"].as_array().map(Vec::as_slice).unwrap_or_default();
    let title = report["title"].clone();
    if report["view"] == "graph" && dimensions.len() == 1 {
        let field = &dimensions[0];
        return json!({
            "kind": "bar",
            "title": title,
            "dimensions": [field, null],
            "categories": found.iter().map(|r| shown(r.get(field))).collect::<Vec<_>>(),
            "keys": found.iter().map(|r| r[field.as_str()].clone()).collect::<Vec<_>>(),
            "series": measures.iter().map(|m| json!({
                "name": m,
                "measure": m,
                "values": found.iter().map(|r| r[m.as_str()].as_f64().unwrap_or(0.0)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
    }
    let column = |name: &String, kind: &str| json!({ "key": name, "label": name.replace('_', " "), "type": kind });
    let table: Vec<JsonValue> = found
        .iter()
        .map(|row| {
            let mut cells = Map::new();
            let mut keys = Map::new();
            for name in &dimensions {
                cells.insert(name.clone(), json!(shown(row.get(name))));
                keys.insert(name.clone(), row[name.as_str()].clone());
            }
            for name in &measures {
                cells.insert(name.clone(), row[name.as_str()].clone());
            }
            json!({ "cells": cells, "keys": keys })
        })
        .collect();
    json!({
        "kind": "table",
        "title": title,
        "columns": dimensions.iter().map(|d| column(d, "dimension"))
            .chain(measures.iter().map(|m| column(m, "measure"))).collect::<Vec<_>>(),
        "rows": table,
        "totals": data["total"],
    })
}

/// `{}` → a `board` source's answer: the pinned reports the caller may see, each run as the caller.
pub async fn board(ctx: &PluginHostContext, _payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("report::query")?;
    let caller = caller(ctx)?;
    let mut items = Vec::new();
    for report in report_saved::visible_reports(ctx, &caller).await?.into_iter().filter(|r| r["pinned"] == true).take(MAX_BOARD) {
        let id = key(report["id"].as_str().unwrap_or_default());
        // One broken report (a field since removed) says so on its own card and leaves the rest.
        items.push(match super::report::report_query(ctx, &report["query"]).await {
            Ok(answer) => json!({ "id": id, "card": card(&report, &answer["data"]) }),
            Err(error) => json!({ "id": id, "title": report["title"], "error": error.to_string() }),
        });
    }
    Ok(json!({ "ok": true, "data": { "filters": [], "items": items } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_email_is_a_period_on() {
        let from = "2026-01-31T08:00:00Z".parse::<DateTime<Utc>>().ok();
        let due = |every| from.and_then(|f| next(every, f)).map(|d| d.format("%m-%d").to_string());
        assert_eq!(due("day").as_deref(), Some("02-01"));
        assert_eq!(due("week").as_deref(), Some("02-07"));
        assert_eq!(due("month").as_deref(), Some("02-28"), "a short month ends the month");
        assert_eq!(due("never"), None);
    }

    #[test]
    fn an_answer_becomes_text_and_cards() {
        let query = json!({ "dimensions": ["city"], "measures": { "value": "count" } });
        let data = json!({ "rows": [{ "city": "Banjul", "value": 2 }, { "city": null, "value": 1 }], "total": { "value": 3 } });
        assert_eq!(as_text(&query, &data), "city | value\nBanjul | 2\n(none) | 1\nTotal value: 3");
        let bars = card(&json!({ "title": "T", "view": "graph", "query": query }), &data);
        assert_eq!(bars["series"][0]["values"], json!([2.0, 1.0]));
        let table = card(&json!({ "title": "T", "view": "table", "query": query }), &data);
        assert_eq!(table["rows"][1]["cells"]["city"], "(none)");
        assert_eq!(table["rows"][1]["keys"]["city"], JsonValue::Null);
    }
}
