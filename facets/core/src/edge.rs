//! Aether Edge: the program near an organization's devices (see `docs/architecture/edge.md`).
//!
//! ```text
//! POST /api/edge/<organization>/sync                          the edge: which scripts, devices and tasks there are
//! POST /api/edge/<organization>/call/<plugin>/<login|done>    the edge: hand a login or a result to a plugin
//! GET  /api/ui/edge                                           an administrator: which plugins use the edge
//! ```
//!
//! What the edge does for a plugin stands in the plugin's `[edge]` section (`PluginEdgeDef`); the edge itself knows no plugin.
//! It proves itself with one secret per organization, in the header `x-aether-edge`. The secret is an inbound hook of Aether's
//! own (plugin [`OWNER`], name `edge`), so it is made, rotated, switched off and counted like any other.

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, Request, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};

use crate::databases::Db;
use crate::inbound::{enter, leave, not_found, proven, run};
use crate::plugin_manager::{models::plugin_def::PluginInboundDef, runtime::LoadedPlugin};
use crate::state::AppState;
use crate::webhooks_api::{admin, failure, internal};

/// Who the edge's secret belongs to. No plugin can have this name: `@` parts a name from a version.
pub(crate) const OWNER: &str = "@edge";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/edge/{org}/sync", post(sync))
        .route("/api/edge/{org}/call/{plugin}/{what}", post(call))
        .route("/api/ui/edge", get(describe))
}

pub(crate) fn hook() -> PluginInboundDef {
    PluginInboundDef {
        name: "edge".into(),
        function: "sync".into(),
        verify: "token".into(),
        header: Some("x-aether-edge".into()),
        tolerance_secs: None,
        queue: false,
    }
}

/// The enabled plugins of an organization that have an `[edge]` section. One that cannot be loaded is left out and logged.
async fn plugins(state: &AppState, org: &str, db: &Db) -> Result<Vec<Arc<LoadedPlugin>>, Response> {
    let core = state.core().await.map_err(internal)?;
    let installed = crate::plugin_manager::installed::list_cached(&state.cache, org, db).await.map_err(internal)?;
    let mut found = Vec::new();
    for row in installed.into_iter().filter(|row| row.is_enabled) {
        // Only the manifest first: loading every plugin of the organization would push others out of memory.
        match state.plugin_runtime.declared_cached(&core, &row.plugin_name, &row.version).await {
            Ok(declared) if declared.manifest.edge.is_none() => continue,
            Ok(_) => {}
            Err(error) => {
                log::warn!("{org}: edge: {} cannot be read: {error}", row.plugin_name);
                continue;
            }
        }
        match state.plugin_runtime.ensure_loaded(&core, &row.plugin_name, &row.version).await {
            Ok(loaded) => found.push(loaded),
            Err(error) => log::warn!("{org}: edge: {} cannot be loaded: {error}", row.plugin_name),
        }
    }
    Ok(found)
}

/// Whose scripts a plugin's tasks may run: its own, and those of the plugins it depends on.
fn may_use(of: &LoadedPlugin, all: &[Arc<LoadedPlugin>]) -> Vec<String> {
    let plugin = &of.manifest.plugin;
    all.iter()
        .filter(|other| other.edge.is_some())
        .map(|other| &other.manifest.plugin.name)
        .filter(|name| **name == plugin.name || plugin.dependencies.contains(name) || plugin.optional_dependencies.contains(name))
        .cloned()
        .collect()
}

/// What a plugin's function gets; the same main keys as an inbound hook, so one function can serve both.
fn payload(state: &AppState, ip: Option<IpAddr>, what: &str, body: Value) -> Value {
    json!({
        "hook": format!("edge.{what}"),
        "body": body,
        "received_at": chrono::Utc::now().to_rfc3339(),
        "remote_ip": state.limits.ip_policy.apply(ip),
    })
}

async fn sync(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(org): Path<String>,
    headers: HeaderMap,
    request: Request<Body>,
) -> Response {
    match enter(&state, peer, &headers, &org).await {
        Ok((ip, refusals)) => leave(&state, &refusals, sync_now(&state, ip, &org, &headers, request).await),
        Err(response) => response,
    }
}

async fn sync_now(state: &AppState, ip: Option<IpAddr>, org: &str, headers: &HeaderMap, request: Request<Body>) -> Result<Response, Response> {
    let db = state.org(org).await.map_err(|_| not_found())?;
    let body = proven(state, &db, org, OWNER, &hook(), ip, headers, request).await?;
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let have: HashSet<&str> = body["have"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();

    let all = plugins(state, org, &db).await?;
    let mut out = Vec::with_capacity(all.len());
    for loaded in &all {
        let Some(edge) = &loaded.manifest.edge else { continue };
        let name = &loaded.manifest.plugin.name;
        let mut entry = json!({
            "plugin": name, "version": loaded.manifest.plugin.version, "login": edge.login.is_some(), "uses": may_use(loaded, &all),
        });
        if let Some(script) = &loaded.edge {
            entry["hash"] = json!(script.hash);
            entry["ports"] = json!(edge.ports);
            if !have.contains(script.hash.as_str()) {
                entry["script"] = json!(script.source);
                entry["signature"] = json!(script.signature);
            }
        }
        if let Some(function) = &edge.state {
            // One plugin that fails must not take the others' devices away: the edge keeps what it had for it.
            match run(state, org, &format!("edge:{name}.state"), ip, headers, name, function, payload(state, ip, "state", json!({}))).await {
                Ok(answer) => entry["state"] = answer,
                Err(_) => entry["error"] = json!("the plugin could not say its state"),
            }
        }
        out.push(entry);
    }
    Ok(Json(json!({ "plugins": out })).into_response())
}

async fn call(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path((org, plugin, what)): Path<(String, String, String)>,
    headers: HeaderMap,
    request: Request<Body>,
) -> Response {
    match enter(&state, peer, &headers, &org).await {
        Ok((ip, refusals)) => leave(&state, &refusals, call_now(&state, ip, &org, &plugin, &what, &headers, request).await),
        Err(response) => response,
    }
}

async fn call_now(state: &AppState, ip: Option<IpAddr>, org: &str, plugin: &str, what: &str, headers: &HeaderMap, request: Request<Body>) -> Result<Response, Response> {
    let db = state.org(org).await.map_err(|_| not_found())?;
    let body = proven(state, &db, org, OWNER, &hook(), ip, headers, request).await?;
    // From here the caller is the edge. A plugin that is gone is not a refusal, or an uninstall could shut the edge out.
    let gone = || failure(StatusCode::GONE, "the plugin does not take this");
    let body: Value = serde_json::from_slice(&body).map_err(|_| failure(StatusCode::BAD_REQUEST, "the body is not JSON"))?;
    let core = state.core().await.map_err(internal)?;
    let installed = crate::plugin_manager::installed::list_cached(&state.cache, org, &db).await.map_err(internal)?;
    let row = installed.into_iter().find(|row| row.plugin_name == plugin && row.is_enabled).ok_or_else(gone)?;
    let loaded = state
        .plugin_runtime
        .ensure_loaded(&core, plugin, &row.version)
        .await
        .map_err(|_| failure(StatusCode::SERVICE_UNAVAILABLE, "the plugin could not be loaded"))?;
    let function = loaded
        .manifest
        .edge
        .as_ref()
        .and_then(|edge| match what {
            "login" => edge.login.as_deref(),
            "done" => edge.done.as_deref(),
            _ => None,
        })
        .ok_or_else(gone)?;
    let answer = run(state, org, &format!("edge:{plugin}.{what}"), ip, headers, plugin, function, payload(state, ip, what, body)).await?;
    Ok(Json(answer).into_response())
}

async fn describe(State(state): State<AppState>, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: HeaderMap, uri: Uri) -> Response {
    let admin = match admin(&state, peer, &headers, &uri).await {
        Ok(admin) => admin,
        Err(response) => return response,
    };
    match plugins(&state, &admin.identity.org_db, &admin.db).await {
        Ok(all) => {
            let list: Vec<Value> = all
                .iter()
                .map(|loaded| {
                    let (plugin, edge) = (&loaded.manifest.plugin, loaded.manifest.edge.clone().unwrap_or_default());
                    json!({
                        "plugin": plugin.name, "label": plugin.label, "version": plugin.version, "login": edge.login.is_some(), "devices": edge.state.is_some(),
                        "script": loaded.edge.is_some(), "signed": loaded.edge.as_ref().is_some_and(|script| script.signature.is_some()), "ports": edge.ports,
                    })
                })
                .collect();
            Json(json!({ "plugins": list })).into_response()
        }
        Err(response) => response,
    }
}
