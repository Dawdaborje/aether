//! Desk HTTP API for the Requests page (`GET /api/desk/requests?period=hour|day|week`): the figures of
//! `aether_core::request_stats`, with the names of the users in place of their ids.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Query, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;

use aether_core::application::settings_api::require_superuser;
use aether_core::request_stats::{self, Period};
use aether_core::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/desk/requests", get(requests))
}

#[derive(Debug, Deserialize)]
struct Asked {
    period: Option<Period>,
}

async fn requests(State(state): State<AppState>, headers: HeaderMap, Query(asked): Query<Asked>) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let mut report = request_stats::report(asked.period.unwrap_or(Period::Day));
    let mut ids: Vec<String> = report.users.iter().map(|row| row.name.clone()).collect();
    ids.extend(report.slowest.iter().chain(&report.failures).map(|seen| seen.user.clone()));
    ids.retain(|id| id.starts_with("users:"));
    ids.sort();
    ids.dedup();
    let names = names(&state, ids).await;
    for row in &mut report.users {
        row.label = names.get(&row.name).cloned();
    }
    for seen in report.slowest.iter_mut().chain(&mut report.failures) {
        if let Some(name) = names.get(&seen.user) {
            seen.user.clone_from(name);
        }
    }
    Json(report).into_response()
}

/// The names of `ids`. The figures are worth showing without them, so a failure is only logged.
async fn names(state: &AppState, ids: Vec<String>) -> HashMap<String, String> {
    if ids.is_empty() {
        return HashMap::new();
    }
    let rows: Result<Vec<serde_json::Value>, surrealdb::Error> = async {
        let core = state.core().await?;
        core.query(
            "LET $records = array::map($ids, |$i| type::record($i)); \
             SELECT <string> id AS id, username, display_name FROM users WHERE id IN $records;",
        )
        .bind(("ids", ids))
        .await?
        .check()?
        .take(1)
    }
    .await;
    let rows = rows.unwrap_or_else(|error| {
        log::warn!("the names for the Requests page could not be read: {error}");
        Vec::new()
    });
    rows.iter()
        .filter_map(|row| {
            let name = row["display_name"].as_str().filter(|name| !name.trim().is_empty()).or(row["username"].as_str())?;
            Some((row["id"].as_str()?.to_string(), name.to_string()))
        })
        .collect()
}
