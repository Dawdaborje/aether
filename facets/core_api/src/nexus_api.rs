//! The API of the native app, MyAether (code name Nexus): `/api/nexus/v1/` (see `nexus/docs/design/architecture.md`
//! section 7 and `security.md` section 5). Sign-in, devices, the catalog, compiled pages, their data and their record-write actions.
//!
//! * `GET    /discovery` the server's identity and protocol range; no sign-in.
//! * `POST   /auth/authorize` **the browser's step**: a person signed in on the web asks for a login code for the app.
//!   It is the only endpoint here that reads the session cookie, so the CSRF checks apply to it in full.
//! * `POST   /auth/token` the app trades a code (+ PKCE verifier) for tokens, or a refresh token (+ device proof) for new ones.
//! * `POST   /auth/revoke` sign this device out. `GET /devices`, `DELETE /devices/{id}` list and remove one's devices.
//!
//! Everything but `authorize` ignores cookies completely (NXS-SEC-05) and authenticates with an `aen_` bearer token, a login
//! code or a refresh token. The rules are in `access::nexus_auth`, the storage in `access::nexus_store`.

use std::net::SocketAddr;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};

use aether_core::access::api_token;
use aether_core::access::audit::Actor;
use aether_core::access::identity::identify;
use aether_core::access::nexus_auth::{self as auth, AuthError};
use aether_core::access::nexus_store::{self as store, NewDevice, NexusSession, Owner, RefreshProof, StoreError, unix_now};
use aether_core::state::AppState;

use crate::nexus_catalog::{self, Plugin, Workspace};

/// Bodies here are small JSON documents.
const MAX_BODY: usize = 16 * 1024;
/// Sign-in attempts per address per minute, and requests per device per minute.
const TOKEN_PER_MINUTE: u32 = 30;
const DEVICE_PER_MINUTE: u32 = 600;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/nexus/v1/discovery", get(discovery))
        .route("/api/nexus/v1/auth/authorize", post(authorize))
        .route("/api/nexus/v1/auth/token", post(token))
        .route("/api/nexus/v1/auth/revoke", post(revoke_self))
        .route("/api/nexus/v1/catalog", get(catalog))
        .route("/api/nexus/v1/pages/{id}", get(page))
        .route("/api/nexus/v1/pages/{id}/data/{source}", get(page_data))
        .route("/api/nexus/v1/pages/{id}/actions/{action}", post(page_action))
        .route("/api/nexus/v1/devices", get(devices))
        .route("/api/nexus/v1/devices/{id}", delete(revoke_one))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn(request_id))
}

#[derive(Clone)]
struct RequestId(String);

/// Give every response an `X-Request-Id` (also in error bodies, so a person can quote it) and keep it out of caches
/// unless the handler says otherwise.
async fn request_id(mut request: Request, next: Next) -> Response {
    let id = auth::random_id("req_");
    request.extensions_mut().insert(RequestId(id.clone()));
    let mut response = next.run(request).await;
    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert("x-request-id", value);
    }
    response.headers_mut().entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    response
}

/// `{ "error": { code, message, request_id } }`, with the protocol's error codes.
fn fail(rid: &RequestId, status: StatusCode, message: &str) -> Response {
    let code = match status.as_u16() {
        400 | 422 => "invalid",
        401 => "unauthenticated",
        403 => "denied",
        404 => "not_found",
        409 => "conflict",
        429 => "rate_limited",
        503 => "maintenance",
        _ => "server_error",
    };
    (status, Json(json!({ "error": { "code": code, "message": message, "request_id": rid.0 } }))).into_response()
}

fn database_failure(rid: &RequestId, error: impl std::fmt::Display) -> Response {
    log::error!("nexus api ({}): {error}", rid.0);
    fail(rid, StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

async fn core(state: &AppState, rid: &RequestId) -> Result<aether_core::databases::Db, Response> {
    state.core().await.map_err(|error| database_failure(rid, error))
}

/// Is the native app allowed in this organization? An administrator switches it off with `nexus.enabled = false`.
async fn enabled(state: &AppState, org_db: &str) -> bool {
    let value = aether_core::application::settings::get_setting(state, "nexus.enabled", Some(&aether_core::chatter::org_ref(org_db)))
        .await
        .ok()
        .flatten()
        .map(|setting| setting.value);
    value != Some(Value::Bool(false))
}

/// Count one more request for `bucket` from this address; `false` when it is over `per_minute`.
fn within_budget(state: &AppState, headers: &HeaderMap, peer: Option<ConnectInfo<SocketAddr>>, bucket: &str, per_minute: u32) -> bool {
    let trusted = state.config.server.as_ref().map(|s| s.trusted_proxies.as_slice()).unwrap_or(&[]);
    match aether_core::access::ip::client_ip(headers, peer.map(|ConnectInfo(a)| a.ip()), trusted) {
        Some(ip) => api_token::allow(&format!("nexus:{bucket}:{ip}"), per_minute),
        None => true,
    }
}

/// The signed-in app behind a request: a live `aen_` token, an app that is still allowed, within its request budget.
async fn session(state: &AppState, rid: &RequestId, headers: &HeaderMap) -> Result<NexusSession, Response> {
    let Some(raw) = auth::bearer(headers) else {
        return Err(fail(rid, StatusCode::UNAUTHORIZED, "sign in again"));
    };
    let core = core(state, rid).await?;
    let found = store::lookup_access(&core, raw, unix_now()).await.map_err(|error| database_failure(rid, error))?;
    let Some(found) = found else {
        return Err(fail(rid, StatusCode::UNAUTHORIZED, "sign in again"));
    };
    if !enabled(state, &found.owner.org_db).await {
        return Err(fail(rid, StatusCode::FORBIDDEN, "the app is switched off for this organization"));
    }
    if !api_token::allow(&format!("nexus-device:{}", found.device), DEVICE_PER_MINUTE) {
        return Err(fail(rid, StatusCode::TOO_MANY_REQUESTS, "slow down"));
    }
    Ok(found)
}

async fn discovery(State(state): State<AppState>, Extension(rid): Extension<RequestId>) -> Response {
    let core = match core(&state, &rid).await {
        Ok(core) => core,
        Err(response) => return response,
    };
    let server_id = match store::server_id(&core).await {
        Ok(id) => id,
        Err(error) => return database_failure(&rid, error),
    };
    (
        [(header::CACHE_CONTROL, "public, max-age=30")],
        Json(json!({
            "server_id": server_id,
            "protocol_min": 1,
            "protocol_max": 1,
            "auth_methods": ["authorization_code_pkce"],
            "min_client_versions": {},
            "organizations_selectable": false,
            "server_time": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        })),
    )
        .into_response()
}

/// What decides which pages a person may open: their roles, and the installed plugins with their workspaces.
struct Context {
    user_roles: Vec<String>,
    org_roles: Vec<String>,
    /// Each enabled plugin with the version whose compiled pages are served.
    plugins: Vec<(Plugin, String)>,
    workspaces: Vec<Workspace>,
}

async fn context(state: &AppState, rid: &RequestId, session: &NexusSession) -> Result<Context, Response> {
    let (org, user) = (&session.owner.org_db, &session.owner.user);
    let fail_db = |error: &dyn std::fmt::Display| database_failure(rid, error);
    let org_db = state.org(org).await.map_err(|e| fail_db(&e))?;
    let user_roles = aether_core::plugin_manager::api::effective_roles(state, org, &org_db, user).await.map_err(|e| fail_db(&e))?;
    let org_roles = aether_core::roles::all_names(&org_db).await.map_err(|e| fail_db(&e))?;
    let installed: Vec<(String, String)> = aether_core::plugin_manager::installed::list_cached(&state.cache, org, &org_db)
        .await
        .map_err(|e| fail_db(&e))?
        .into_iter()
        .filter(|row| row.is_enabled)
        .map(|row| (row.plugin_name, row.version))
        .collect();
    let core = core(state, rid).await?;
    let rows = async {
        let mut plugins = core.query("SELECT name, version, workspace, app.label AS label FROM plugins WHERE is_active = true;").await?.check()?;
        let mut spaces = core.query("SELECT name, label, group_label, group_icon FROM plugin_workspaces;").await?.check()?;
        Ok::<_, surrealdb::Error>((plugins.take::<Vec<Value>>(0)?, spaces.take::<Vec<Value>>(0)?))
    };
    let (plugin_rows, workspace_rows) = rows.await.map_err(|e| fail_db(&e))?;
    let text = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    let plugins = plugin_rows
        .iter()
        .filter_map(|row| {
            let (name, version) = (text(row, "name")?, text(row, "version")?);
            installed.contains(&(name.clone(), version.clone())).then(|| {
                (Plugin { label: text(row, "label").unwrap_or_else(|| name.clone()), workspace: text(row, "workspace"), name }, version)
            })
        })
        .collect();
    // A group icon that is a file path is a logo, which the app does not show here; only icon names pass.
    let workspaces = workspace_rows
        .iter()
        .filter_map(|row| {
            let icon = text(row, "group_icon").filter(|i| i.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
            Some(Workspace { name: text(row, "name")?, label: text(row, "group_label").or_else(|| text(row, "label")), icon })
        })
        .collect();
    Ok(Context { user_roles, org_roles, plugins, workspaces })
}

/// The compiled page `id` for someone who may open it. A page that does not exist and one they may not see give the same
/// answer (NXS-SEC-83). Only the page's own plugin is read.
async fn open_page(state: &AppState, rid: &RequestId, session: &NexusSession, id: &str) -> Result<(Context, nexus_catalog::Artifact), Response> {
    let not_found = || fail(rid, StatusCode::NOT_FOUND, "no such page");
    let context = context(state, rid, session).await?;
    let Some((plugin, _)) = id.split_once('.') else { return Err(not_found()) };
    let Some((_, version)) = context.plugins.iter().find(|(p, _)| p.name == plugin) else { return Err(not_found()) };
    let layout = aether_core::app_dir::AppDir::new(&state.config.app_dir);
    let artifacts = nexus_catalog::load(&layout, plugin, version).await;
    let found = nexus_catalog::open(&artifacts, id, &context.user_roles, &context.org_roles).map(|a| nexus_catalog::Artifact { plugin: a.plugin.clone(), page: a.page.clone() });
    found.map(|artifact| (context, artifact)).ok_or_else(not_found)
}

/// `GET /pages/{id}`: the compiled page. Its `ETag` is the page's own, so a `304` is sent only after the roles were checked.
async fn page(State(state): State<AppState>, Extension(rid): Extension<RequestId>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let session = match session(&state, &rid, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let artifact = match open_page(&state, &rid, &session, &id).await {
        Ok((_, artifact)) => artifact,
        Err(response) => return response,
    };
    let etag = format!("\"{}\"", &auth::hash(&artifact.page.to_string())[..32]);
    let cache = [(header::ETAG, etag.clone()), (header::CACHE_CONTROL, "private, no-cache".to_string())];
    let unchanged = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|candidate| candidate.trim().trim_start_matches("W/") == etag);
    if unchanged {
        return (StatusCode::NOT_MODIFIED, cache).into_response();
    }
    (cache, Json(artifact.page)).into_response()
}

/// The caller as the record rules see them, and the plugin ready to run `function` on their behalf.
async fn caller(
    state: &AppState,
    rid: &RequestId,
    headers: &HeaderMap,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    session: &NexusSession,
    plugin: &str,
    function: &str,
) -> Result<(aether_core::access::identity::Identity, aether_core::plugin_manager::api::Prepared, aether_core::databases::Db), Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let mut identity = aether_core::access::identity::identify_nexus(state, headers, peer_ip, &session.owner.org_db, &session.owner.user, &session.device)
        .await
        .map_err(|_| fail(rid, StatusCode::UNAUTHORIZED, "sign in again"))?;
    let prepared = aether_core::plugin_manager::api::prepare_call(state, &mut identity, plugin, function, vec![format!("{plugin}.{function}")], 0)
        .await
        .map_err(|error| fail(rid, error.status, &error.message))?;
    let org = state.org(&identity.org_db).await.map_err(|error| database_failure(rid, error))?;
    Ok((identity, prepared, org))
}

/// The plugin's context with the commands `operation` (`list`, `create`, `update`, `delete`) needs, when its `[[api]]`
/// offers `model` for it. A page may be older than the offer, so this is asked again on every call.
fn offered_host(prepared: &aether_core::plugin_manager::api::Prepared, model: &str, operation: &str) -> Option<aether_core::kernel::PluginHostContext> {
    let offered = prepared.loaded.manifest.api.iter().any(|api| api.model == model && api.allows(operation));
    if !offered || prepared.host.model(model).is_none() {
        return None;
    }
    let mut host = prepared.host.clone();
    host.granted_capabilities.insert("db::query".to_string());
    if operation != "list" {
        host.granted_capabilities.insert("db::mutate".to_string());
    }
    Some(host)
}

fn host_failure(rid: &RequestId, error: aether_core::kernel::HostError) -> Response {
    use aether_core::kernel::HostError;
    match error {
        HostError::Denied(_) | HostError::Capability(_) | HostError::ModelDenied(_) | HostError::ModelPermission(..) => fail(rid, StatusCode::FORBIDDEN, "not allowed"),
        HostError::InvalidPayload(message) | HostError::Refused(message) | HostError::Message(message) => fail(rid, StatusCode::UNPROCESSABLE_ENTITY, &message),
        other => {
            log::error!("nexus api ({}): {other}", rid.0);
            fail(rid, StatusCode::INTERNAL_SERVER_ERROR, "something went wrong")
        }
    }
}

/// Like the record API, a call whose audit row cannot be written fails.
async fn audited(rid: &RequestId, org: &aether_core::databases::Db, identity: &aether_core::access::identity::Identity, plugin: &str, function: &str, response: Response) -> Response {
    match aether_core::access::audit::record_plugin_call(org, &identity.audit, plugin, function, response.status().as_u16()).await {
        Ok(()) => response,
        Err(error) => database_failure(rid, error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionBody {
    /// The record an `update` or `delete` is for.
    #[serde(default)]
    id: Option<String>,
    /// The values, by field name.
    #[serde(default)]
    input: serde_json::Map<String, Value>,
}

/// A record write a page's action asks for, once checked against what the page declares.
#[derive(Debug, PartialEq)]
struct Write {
    model: String,
    operation: &'static str,
    id: Option<String>,
    input: serde_json::Map<String, Value>,
    /// The fields the page's source names: all the request may write, and all it is shown back.
    fields: Vec<String>,
}

/// What `action` of `page` may do with `body`. The page decides the model, the operation and the fields; the request only
/// fills in values, so an action cannot write a field its page does not show (NXS-SEC-13, NXS-SEC-15).
fn plan(page: &Value, action: &str, body: ActionBody) -> Result<Write, (StatusCode, String)> {
    let invalid = |message: &str| (StatusCode::UNPROCESSABLE_ENTITY, message.to_string());
    let declared = page["actions"].as_array().and_then(|list| list.iter().find(|a| a["id"] == action && a["kind"] == "invoke"));
    let Some(declared) = declared else { return Err((StatusCode::NOT_FOUND, "no such action".into())) };
    let source = page["data"].as_array().and_then(|list| list.iter().find(|d| d["id"] == declared["source"] && d["kind"] == "record"));
    let Some(source) = source else { return Err(invalid("this action is not a record write")) };
    let operation = match declared["operation"].as_str() {
        Some("create") => "create",
        Some("update") => "update",
        Some("delete") => "delete",
        _ => return Err(invalid("this action is not a record write")),
    };
    let fields: Vec<String> = source["fields"].as_array().map(|f| f.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
    if let Some(extra) = body.input.keys().find(|key| !fields.contains(key)) {
        return Err(invalid(&format!("`{extra}` is not a field of this page")));
    }
    if body.id.as_ref().is_some_and(|id| id.is_empty() || id.len() > 200 || !id.chars().all(|c| c.is_ascii_graphic())) {
        return Err(invalid("`id` is not a record id"));
    }
    match (operation, body.id.is_some(), body.input.is_empty()) {
        ("create", true, _) => return Err(invalid("a new record has no `id`")),
        ("update" | "delete", false, _) => return Err(invalid("send the `id` of the record")),
        ("create" | "update", _, true) => return Err(invalid("send the values in `input`")),
        ("delete", _, false) => return Err(invalid("a delete takes no `input`")),
        _ => {}
    }
    let model = source["model"].as_str().unwrap_or_default().to_string();
    Ok(Write { model, operation, id: body.id, input: body.input, fields })
}

/// The record as the page may show it: its id and the page's own fields.
fn shown(mut record: Value, fields: &[String]) -> Value {
    if let Some(map) = record.as_object_mut() {
        map.retain(|key, _| key == "id" || fields.contains(key));
    }
    record
}

/// `POST /pages/{id}/actions/{action}`: runs a record write a page declares, as the caller. The model, the operation and
/// the writable fields come from the compiled page; the plugin must still offer the model for that operation in `[[api]]`,
/// and the record, field and workflow rules apply exactly as for the web API. With an `Idempotency-Key` a retry gives the
/// first answer again (same table as the record API), and the same key with another request is refused.
async fn page_action(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Extension(rid): Extension<RequestId>,
    Path((id, action)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<ActionBody>,
) -> Response {
    use crate::plugin_record_api::{Reservation, answered, parse_idempotency_key, released, reserve};
    use aether_core::kernel::kernel_command;
    // shortcut: every session counts as "full" until multi-factor exists (auth_hardening.md); a write needs it then (NXS-SEC-37).
    let session = match session(&state, &rid, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let (_, artifact) = match open_page(&state, &rid, &session, &id).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let write = match plan(&artifact.page, &action, body) {
        Ok(write) => write,
        Err((status, message)) => return fail(&rid, status, &message),
    };
    let key = match parse_idempotency_key(&headers) {
        Ok(key) => key,
        Err(message) => return fail(&rid, StatusCode::UNPROCESSABLE_ENTITY, &message),
    };
    let plugin = artifact.plugin.clone();
    let function = format!("api:{}:{}", write.operation, write.model);
    let (identity, prepared, org) = match caller(&state, &rid, &headers, peer, &session, &plugin, &function).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let Some(host) = offered_host(&prepared, &write.model, write.operation) else {
        return audited(&rid, &org, &identity, &plugin, &function, fail(&rid, StatusCode::NOT_FOUND, "no such action")).await;
    };
    let user = session.owner.user.as_str();
    if let Some(key) = &key {
        let request = format!("nexus {id}/{action} {} {}", write.id.as_deref().unwrap_or(""), Value::Object(write.input.clone()));
        let early = match reserve(&org, user, key, &request).await {
            Ok(Reservation::Mine) => None,
            Ok(Reservation::Answered { status, body }) => Some(
                (
                    StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
                    [("content-type", "application/json"), ("idempotent-replayed", "true")],
                    body,
                )
                    .into_response(),
            ),
            Ok(Reservation::Busy) => Some(fail(&rid, StatusCode::CONFLICT, "a request with this Idempotency-Key is still running; try again shortly")),
            Ok(Reservation::Reused) => Some(fail(&rid, StatusCode::UNPROCESSABLE_ENTITY, "this Idempotency-Key was already used for a different request")),
            Err(error) => Some(database_failure(&rid, error)),
        };
        if let Some(response) = early {
            return audited(&rid, &org, &identity, &plugin, &function, response).await;
        }
    }
    let model = &write.model;
    let visible = |id: &str| {
        let host = host.clone();
        let (model, id) = (model.clone(), id.to_string());
        async move { kernel_command(&host, "db::get", json!({ "model": model, "id": id })).await.map(|reply| reply.get("data").is_some_and(|data| !data.is_null())) }
    };
    // A record the caller may not read is "not found" for a change too.
    let result: Result<(StatusCode, Value), Response> = async {
        let id = write.id.as_deref().unwrap_or_default();
        if write.operation != "create" && !visible(id).await.map_err(|e| host_failure(&rid, e))? {
            return Err(fail(&rid, StatusCode::NOT_FOUND, "no such record"));
        }
        match write.operation {
            "create" => {
                let reply = kernel_command(&host, "db::create", json!({ "model": model, "data": write.input })).await.map_err(|e| host_failure(&rid, e))?;
                Ok((StatusCode::CREATED, json!({ "data": reply.get("data").cloned().map(|d| shown(d, &write.fields)) })))
            }
            "update" => {
                let reply = kernel_command(&host, "db::update", json!({ "model": model, "id": id, "data": write.input })).await.map_err(|e| host_failure(&rid, e))?;
                Ok((StatusCode::OK, json!({ "data": reply.get("data").cloned().map(|d| shown(d, &write.fields)) })))
            }
            _ => {
                kernel_command(&host, "db::delete", json!({ "model": model, "id": id })).await.map_err(|e| host_failure(&rid, e))?;
                Ok((StatusCode::OK, json!({ "deleted": id })))
            }
        }
    }
    .await;
    let response = match result {
        Ok((status, body)) => {
            if let Some(key) = &key {
                answered(&org, user, key, status.as_u16(), &body.to_string()).await;
            }
            (status, Json(body)).into_response()
        }
        Err(response) => {
            if let Some(key) = &key {
                released(&org, user, key).await;
            }
            response
        }
    };
    audited(&rid, &org, &identity, &plugin, &function, response).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DataQuery {
    /// The `next` of the previous page of rows.
    after: Option<String>,
    limit: Option<u32>,
}

/// `GET /pages/{id}/data/{source}`: the rows of one record source of a page, as the caller. The page decides the model and
/// the fields; the request decides nothing else, so a page cannot be used to read what it does not show. The plugin must
/// still offer the model for `list` in `[[api]]`, and the record and field rules apply exactly as for the web API.
async fn page_data(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Extension(rid): Extension<RequestId>,
    Path((id, source)): Path<(String, String)>,
    axum::extract::Query(query): axum::extract::Query<DataQuery>,
    headers: HeaderMap,
) -> Response {
    use aether_core::kernel::kernel_command;
    let session = match session(&state, &rid, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let (_, artifact) = match open_page(&state, &rid, &session, &id).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let declared = artifact.page.get("data").and_then(Value::as_array).and_then(|list| {
        list.iter().find(|d| d["id"] == source.as_str() && d["kind"] == "record")
    });
    let Some(declared) = declared else { return fail(&rid, StatusCode::NOT_FOUND, "no such data source") };
    let model = declared["model"].as_str().unwrap_or_default().to_string();
    let fields: Vec<&str> = declared["fields"].as_array().map(|f| f.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let page_size = declared["page_size"].as_u64().unwrap_or(50).clamp(1, 200) as u32;
    let limit = match query.limit {
        None => page_size,
        Some(n) if (1..=page_size).contains(&n) => n,
        Some(_) => return fail(&rid, StatusCode::UNPROCESSABLE_ENTITY, "`limit` is more than the page asks for"),
    };

    let function = format!("api:list:{model}");
    let plugin = artifact.plugin.clone();
    let (identity, prepared, org) = match caller(&state, &rid, &headers, peer, &session, &plugin, &function).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    // The page may be older than the plugin's offer: the model must still be listed for `list`.
    let response = if let Some(host) = offered_host(&prepared, &model, "list") {
        let filter = match &query.after {
            Some(after) => json!({ "id": { "gt": after } }),
            None => json!({}),
        };
        match kernel_command(&host, "db::find", json!({ "model": model, "filter": filter, "limit": limit + 1, "order": "id" })).await {
            Ok(reply) => {
                let mut rows: Vec<Value> = reply.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
                let more = rows.len() > limit as usize;
                rows.truncate(limit as usize);
                let next = if more { rows.last().and_then(|row| row.get("id")).cloned() } else { None };
                for row in &mut rows {
                    if let Some(map) = row.as_object_mut() {
                        map.retain(|key, _| key == "id" || fields.contains(&key.as_str()));
                    }
                }
                Json(json!({ "data": rows, "next": next })).into_response()
            }
            Err(error) => host_failure(&rid, error),
        }
    } else {
        fail(&rid, StatusCode::NOT_FOUND, "no such data source")
    };
    audited(&rid, &org, &identity, &plugin, &function, response).await
}

/// The pages this person may open, grouped by workspace. The answer depends on who asks, so its `ETag` does too, and a
/// `304` is sent only after the roles were worked out for this caller (NXS-SEC-26).
async fn catalog(State(state): State<AppState>, Extension(rid): Extension<RequestId>, headers: HeaderMap) -> Response {
    let session = match session(&state, &rid, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let (org, user) = (&session.owner.org_db, &session.owner.user);
    let context = match context(&state, &rid, &session).await {
        Ok(context) => context,
        Err(response) => return response,
    };
    let layout = aether_core::app_dir::AppDir::new(&state.config.app_dir);
    let mut artifacts = Vec::new();
    for (plugin, version) in &context.plugins {
        artifacts.extend(nexus_catalog::load(&layout, &plugin.name, version).await);
    }
    let plugins: Vec<Plugin> = context.plugins.into_iter().map(|(plugin, _)| plugin).collect();

    let mut body = nexus_catalog::build(&plugins, &context.workspaces, &artifacts, &context.user_roles, &context.org_roles);
    let etag = format!("\"{}\"", &auth::hash(&format!("{user}|{org}|{body}"))[..32]);
    let cache = [(header::ETAG, etag.clone()), (header::CACHE_CONTROL, "private, no-cache".to_string())];
    let unchanged = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|candidate| candidate.trim().trim_start_matches("W/") == etag);
    if unchanged {
        return (StatusCode::NOT_MODIFIED, cache).into_response();
    }
    body["etag"] = json!(etag);
    (cache, Json(body)).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorizeBody {
    code_challenge: String,
    redirect_uri: String,
    #[serde(default)]
    state: Option<String>,
}

/// A person signed in on the web asks for a login code for their app. The page that calls this shows the person what
/// they are connecting and sends the browser to the returned `redirect`.
async fn authorize(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Extension(rid): Extension<RequestId>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<AuthorizeBody>,
) -> Response {
    let peer = peer.map(|Extension(p)| p);
    let identity = match identify(&state, &headers, peer.as_ref().map(|ConnectInfo(a)| a.ip()), &uri).await {
        Ok(identity) => identity,
        Err(error) => {
            let (status, message) = error.http();
            return fail(&rid, status, message);
        }
    };
    // shortcut: every session counts as "full" until multi-factor exists (auth_hardening.md); check it here then (NXS-SEC-37).
    let user = match (&identity.actor, &identity.session) {
        (Actor::User(user), Some(_)) => user.clone(),
        _ => return fail(&rid, StatusCode::UNAUTHORIZED, "sign in to connect the app"),
    };
    if !enabled(&state, &identity.org_db).await {
        return fail(&rid, StatusCode::FORBIDDEN, "the app is switched off for this organization");
    }
    if body.state.as_ref().is_some_and(|s| s.len() > 256) {
        return fail(&rid, StatusCode::BAD_REQUEST, "state is too long");
    }
    let core = match core(&state, &rid).await {
        Ok(core) => core,
        Err(response) => return response,
    };
    let owner = Owner { user, org_db: identity.org_db.clone() };
    let code = match store::create_code(&core, &owner, &body.code_challenge, &body.redirect_uri, unix_now()).await {
        Ok(code) => code,
        Err(StoreError::Invalid(message)) => return fail(&rid, StatusCode::BAD_REQUEST, &message),
        Err(error) => return database_failure(&rid, error),
    };
    match auth::redirect_with_code(&body.redirect_uri, &code, body.state.as_deref()) {
        Some(redirect) => Json(json!({ "redirect": redirect })).into_response(),
        None => fail(&rid, StatusCode::BAD_REQUEST, "the app's return address is not one this server sends codes to"),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceBody {
    name: String,
    platform: String,
    app_version: String,
    public_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProofBody {
    timestamp: u64,
    /// base64 of the 64 byte ed25519 signature.
    signature: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "grant_type", rename_all = "snake_case", deny_unknown_fields)]
enum TokenRequest {
    AuthorizationCode { code: String, code_verifier: String, redirect_uri: String, device: DeviceBody },
    RefreshToken { refresh_token: String, proof: ProofBody },
}

fn tokens_response(tokens: &store::Tokens, server_id: &str) -> Response {
    Json(json!({
        "token_type": "Bearer",
        "access_token": tokens.access,
        "refresh_token": tokens.refresh,
        "expires_in": auth::ACCESS_TTL,
        "device_id": tokens.device,
        "server_id": server_id,
    }))
    .into_response()
}

/// Sign in with a code, or refresh. A refused attempt says no more than "could not be completed", whichever rule it
/// broke, so the answer helps nobody guess.
async fn token(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Extension(rid): Extension<RequestId>,
    headers: HeaderMap,
    Json(request): Json<TokenRequest>,
) -> Response {
    let peer = peer.map(|Extension(p)| p);
    if !within_budget(&state, &headers, peer, "token", TOKEN_PER_MINUTE) {
        return fail(&rid, StatusCode::TOO_MANY_REQUESTS, "too many attempts, wait a minute");
    }
    let core = match core(&state, &rid).await {
        Ok(core) => core,
        Err(response) => return response,
    };
    let server_id = match store::server_id(&core).await {
        Ok(id) => id,
        Err(error) => return database_failure(&rid, error),
    };
    let now = unix_now();
    let issued = match request {
        TokenRequest::AuthorizationCode { code, code_verifier, redirect_uri, device } => {
            let owner = match store::redeem_code(&core, &code, &code_verifier, &redirect_uri, now).await {
                Ok(owner) => owner,
                Err(StoreError::Auth(_)) => return fail(&rid, StatusCode::BAD_REQUEST, "the sign-in could not be completed"),
                Err(error) => return database_failure(&rid, error),
            };
            if !enabled(&state, &owner.org_db).await {
                return fail(&rid, StatusCode::FORBIDDEN, "the app is switched off for this organization");
            }
            let new = NewDevice { name: &device.name, platform: &device.platform, app_version: &device.app_version, public_key: &device.public_key };
            let id = match store::register_device(&core, &owner, new).await {
                Ok(id) => id,
                Err(StoreError::Invalid(message)) => return fail(&rid, StatusCode::BAD_REQUEST, &message),
                Err(error) => return database_failure(&rid, error),
            };
            store::start_session(&core, &id, &owner, now).await
        }
        TokenRequest::RefreshToken { refresh_token, proof } => {
            let Ok(signature) = STANDARD.decode(&proof.signature) else {
                return fail(&rid, StatusCode::UNAUTHORIZED, "sign in again");
            };
            store::refresh(&core, &refresh_token, RefreshProof { timestamp: proof.timestamp, signature: &signature }, now).await
        }
    };
    match issued {
        Ok(tokens) => tokens_response(&tokens, &server_id),
        Err(StoreError::Auth(error)) => {
            // shortcut: no audit row yet; the audit chain write for reuse and revocation belongs here (NXS-SEC-07).
            if error == AuthError::ReuseDetected {
                log::warn!("nexus: a refresh token was reused, its device was signed out ({})", rid.0);
            }
            fail(&rid, StatusCode::UNAUTHORIZED, "sign in again")
        }
        Err(error) => database_failure(&rid, error),
    }
}

/// Sign this device out.
async fn revoke_self(State(state): State<AppState>, Extension(rid): Extension<RequestId>, headers: HeaderMap) -> Response {
    let session = match session(&state, &rid, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let core = match core(&state, &rid).await {
        Ok(core) => core,
        Err(response) => return response,
    };
    match store::revoke_device(&core, &session.device, &session.owner).await {
        Ok(_) => Json(json!({ "revoked": session.device })).into_response(),
        Err(error) => database_failure(&rid, error),
    }
}

async fn devices(State(state): State<AppState>, Extension(rid): Extension<RequestId>, headers: HeaderMap) -> Response {
    let session = match session(&state, &rid, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let core = match core(&state, &rid).await {
        Ok(core) => core,
        Err(response) => return response,
    };
    match store::list_devices(&core, &session.owner).await {
        Ok(list) => Json(json!({ "devices": list, "current": session.device })).into_response(),
        Err(error) => database_failure(&rid, error),
    }
}

/// Remove one of the caller's own devices (this one included).
async fn revoke_one(
    State(state): State<AppState>,
    Extension(rid): Extension<RequestId>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let session = match session(&state, &rid, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let core = match core(&state, &rid).await {
        Ok(core) => core,
        Err(response) => return response,
    };
    match store::revoke_device(&core, &id, &session.owner).await {
        Ok(true) => Json(json!({ "revoked": id })).into_response(),
        Ok(false) => fail(&rid, StatusCode::NOT_FOUND, "no such device"),
        Err(error) => database_failure(&rid, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_use_the_protocols_codes_and_carry_the_request_id() {
        let rid = RequestId("req_abc".into());
        for (status, code) in [
            (StatusCode::BAD_REQUEST, "invalid"),
            (StatusCode::UNAUTHORIZED, "unauthenticated"),
            (StatusCode::FORBIDDEN, "denied"),
            (StatusCode::NOT_FOUND, "not_found"),
            (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            (StatusCode::INTERNAL_SERVER_ERROR, "server_error"),
        ] {
            let response = fail(&rid, status, "m");
            assert_eq!(response.status(), status);
            let body = futures::executor::block_on(axum::body::to_bytes(response.into_body(), 4096)).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"]["code"], code);
            assert_eq!(body["error"]["request_id"], "req_abc");
        }
    }

    fn form() -> Value {
        json!({
            "data": [
                { "kind": "record", "id": "record", "model": "lead", "fields": ["title", "amount"], "page_size": 1 },
                { "kind": "operation", "id": "ping", "operation": "ping" }
            ],
            "actions": [
                { "kind": "invoke", "id": "create", "source": "record", "operation": "create" },
                { "kind": "invoke", "id": "change", "source": "record", "operation": "update" },
                { "kind": "invoke", "id": "remove", "source": "record", "operation": "delete" },
                { "kind": "invoke", "id": "call", "source": "ping" },
                { "kind": "refresh", "id": "reload" },
            ],
        })
    }

    fn body(text: &str) -> ActionBody {
        serde_json::from_str(text).unwrap()
    }

    fn refused(action: &str, text: &str) -> (u16, String) {
        let (status, message) = plan(&form(), action, body(text)).unwrap_err();
        (status.as_u16(), message)
    }

    #[test]
    fn a_page_action_writes_only_what_its_page_declares() {
        let write = plan(&form(), "create", body(r#"{"input":{"title":"A","amount":"1.00"}}"#)).unwrap();
        assert_eq!((write.model.as_str(), write.operation, write.id), ("lead", "create", None));
        assert_eq!(write.fields, ["title", "amount"]);
        let write = plan(&form(), "change", body(r#"{"id":"lead:1","input":{"title":"B"}}"#)).unwrap();
        assert_eq!((write.operation, write.id.as_deref()), ("update", Some("lead:1")));
        let write = plan(&form(), "remove", body(r#"{"id":"lead:1"}"#)).unwrap();
        assert_eq!((write.operation, write.input.len()), ("delete", 0));

        assert_eq!(refused("create", r#"{"input":{"secret":"x"}}"#).1, "`secret` is not a field of this page", "a field the page does not show");
        assert_eq!(refused("create", r#"{"input":{"title":"A","owner":"u"}}"#).0, 422, "not even next to allowed ones");
        assert_eq!(refused("change", r#"{"id":"lead:1","input":{"status":"won"}}"#).0, 422);
    }

    #[test]
    fn an_action_must_be_a_declared_record_write_with_the_right_shape() {
        assert_eq!(refused("nothing", "{}").0, 404, "no such action");
        assert_eq!(refused("reload", "{}").0, 404, "client-side actions are not server calls");
        assert_eq!(refused("call", "{}").0, 422, "operations are not available yet");
        assert_eq!(refused("create", "{}").0, 422, "a create needs values");
        assert_eq!(refused("create", r#"{"id":"lead:1","input":{"title":"A"}}"#).0, 422, "a new record has no id");
        assert_eq!(refused("change", r#"{"input":{"title":"A"}}"#).0, 422, "an update needs the record");
        assert_eq!(refused("change", r#"{"id":"lead:1"}"#).0, 422, "and values");
        assert_eq!(refused("remove", "{}").0, 422, "a delete needs the record");
        assert_eq!(refused("remove", r#"{"id":"lead:1","input":{"title":"A"}}"#).0, 422, "and takes no values");
        for bad in ["", "a b", "lead:1\n", &"x".repeat(201)] {
            assert_eq!(refused("remove", &json!({ "id": bad }).to_string()).0, 422, "{bad:?}");
        }
        assert!(serde_json::from_str::<ActionBody>(r#"{"input":{"title":"A"},"model":"lead"}"#).is_err(), "the request cannot name a model");
    }

    #[test]
    fn a_written_record_is_shown_back_with_only_the_pages_fields() {
        let record = json!({ "id": "lead:1", "title": "A", "owner": "u", "secret": "s" });
        assert_eq!(shown(record, &["title".to_string()]), json!({ "id": "lead:1", "title": "A" }));
    }

    #[test]
    fn token_requests_are_strict_about_their_shape() {
        let ok = |s: &str| serde_json::from_str::<TokenRequest>(s).is_ok();
        assert!(ok(r#"{"grant_type":"refresh_token","refresh_token":"aer_x","proof":{"timestamp":1,"signature":"AA=="}}"#));
        assert!(ok(r#"{"grant_type":"authorization_code","code":"c","code_verifier":"v","redirect_uri":"r",
            "device":{"name":"n","platform":"linux","app_version":"1","public_key":"k"}}"#));
        assert!(!ok(r#"{"grant_type":"password","username":"a","password":"b"}"#), "no password grant (NXS-SEC-06)");
        assert!(!ok(r#"{"grant_type":"refresh_token","refresh_token":"aer_x"}"#), "the proof is required");
        assert!(!ok(r#"{"grant_type":"refresh_token","refresh_token":"aer_x","proof":{"timestamp":1,"signature":"AA=="},"extra":1}"#));
    }
}
