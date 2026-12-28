//! The plugin catalog for super users: what can be installed, and installing it.
//!
//! `GET /api/ui/catalog` lists every plugin version loaded into the core database
//! (`aether --load-plugins`) with the organizations that have it. `POST
//! /api/ui/catalog/install` installs chosen plugins into chosen organizations, the same
//! operation as `aether --install-plugin <plugin> --org <org>`. `POST
//! /api/ui/catalog/seed` runs each plugin's `on_install` / `on_upgrade` seed commands in
//! chosen organizations (idempotent master data). `POST /api/ui/catalog/reload` re-reads
//! `plugin_paths` from the config file and loads into the catalog; `POST
//! /api/ui/catalog/upload` unpacks a zip and loads it. All are for super users, except
//! what one organization has installed and the functions of it, which its developers may read.
//! Reload/upload do not upgrade organizations.

use std::path::PathBuf;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::Engine;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use surrealdb::types::SurrealValue;

use crate::plugin_activity::{self, Actor, Entry};
use crate::plugin_assets;
use aether_core::app_dir::AppDir;
use aether_core::application::settings_api::{DeveloperOf, require_developer, require_org_developer, require_superuser};
use aether_core::config_manager::services::peek_plugin_paths;
use aether_core::plugin_manager::catalog::{PluginSpec, install_plugins, upgrade_plugins};
use aether_core::plugin_manager::load::{self, MAX_ZIP_BYTES};
use aether_core::plugin_manager::revisions;
use aether_core::state::AppState;

/// Most plugins or organizations one install request may name.
const MAX_SELECTION: usize = 200;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/catalog", get(list_catalog))
        .route("/api/ui/catalog/install", post(install))
        .route(
            "/api/ui/catalog/{name}/{version}/functions",
            get(plugin_functions),
        )
        .route(
            "/api/ui/catalog/{name}/{version}/details",
            get(plugin_details),
        )
        .route("/api/ui/catalog/uninstall", post(uninstall))
        .route("/api/ui/catalog/uninstall/preview", post(uninstall_preview))
        .route("/api/ui/catalog/enabled", post(set_enabled))
        .route("/api/ui/catalog/organizations/{db}/plugins", get(organization_plugins))
        .route("/api/ui/catalog/purge-orphans", post(purge_orphans))
        .route("/api/ui/catalog/seed", post(seed))
        .route("/api/ui/catalog/reload", post(reload))
        .route("/api/ui/catalog/upload", post(upload))
        .route("/api/ui/plugins/runtime", get(runtime_stats))
}

#[derive(Debug, Clone, Deserialize, Serialize, SurrealValue)]
struct AuthorRow {
    name: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    github: Option<String>,
    #[serde(default)]
    website: Option<String>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct CatalogRow {
    name: String,
    version: String,
    label: String,
    description: Option<String>,
    long_description: Option<String>,
    workspace: Option<String>,
    kind: Option<String>,
    is_app: bool,
    is_builtin: bool,
    icon: Option<String>,
    icon_path: Option<String>,
    revision: Option<String>,
    /// ISO-8601 from `<string> date_created`.
    date_created: Option<String>,
    website: Option<String>,
    authors: Option<Vec<AuthorRow>>,
    dependencies: Option<Vec<String>>,
    app_route: Option<String>,
    app_description: Option<String>,
    commands: Option<Vec<serde_json::Value>>,
    categories: Option<Vec<aether_core::plugin_manager::models::plugin_db_def::PluginDbCategory>>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct WorkspaceLabelRow {
    name: String,
    label: Option<String>,
    categories: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct OrgRow {
    name: String,
    db_name: String,
}

#[derive(Debug, Serialize)]
struct CatalogEntry {
    name: String,
    version: String,
    label: String,
    description: Option<String>,
    long_description: Option<String>,
    category: Option<String>,
    /// The workspace's own `label`, shown in place of the `category` id.
    category_label: Option<String>,
    /// What the plugin is for, as shown: its own categories, else its workspace's. `category` is the workspace.
    categories: Vec<String>,
    kind: Option<String>,
    is_app: bool,
    is_builtin: bool,
    /// Lucide icon name from `[app].icon`, when the plugin is an app.
    icon: Option<String>,
    /// `/api/ui/plugins/{name}/logo` when the revision ships a logo file.
    logo_url: Option<String>,
    /// When this revision was catalogued (ISO-8601).
    date_created: Option<String>,
    /// Files new in this revision (vs the previous one; every file on the first load).
    files_added: Vec<String>,
    /// Files whose content hash changed vs the previous revision.
    files_changed: Vec<String>,
    /// Files removed vs the previous revision.
    files_removed: Vec<String>,
    website: Option<String>,
    authors: Vec<AuthorRow>,
    dependencies: Vec<String>,
    /// Launcher route from `[app].route`, when present.
    app_route: Option<String>,
    app_description: Option<String>,
    /// Database names of the organizations that have this exact version.
    installed_in: Vec<String>,
    /// Commands marked `on_install` or `on_upgrade` (master data the Desk can re-run).
    seed_commands: Vec<String>,
    /// Why this version could not be loaded, when it failed and has not loaded since.
    load_failure: Option<aether_core::plugin_manager::runtime::LoadFailure>,
}

fn seed_command_names(commands: Option<&[serde_json::Value]>) -> Vec<String> {
    let Some(commands) = commands else {
        return Vec::new();
    };
    commands
        .iter()
        .filter_map(|value| {
            let def: aether_core::plugin_manager::models::plugin_def::PluginCommandDef =
                serde_json::from_value(value.clone()).ok()?;
            if def.on_install || def.on_upgrade {
                Some(def.name)
            } else {
                None
            }
        })
        .collect()
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn database_error(context: &str, error: impl std::fmt::Display) -> Response {
    log::error!("catalog {context}: {error}");
    failure(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

async fn list_catalog(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    match build_catalog(&state).await {
        Ok(entries) => Json(json!({ "plugins": entries })).into_response(),
        Err(error) => database_error("listing", error),
    }
}

async fn build_catalog(state: &AppState) -> Result<Vec<CatalogEntry>, surrealdb::Error> {
    let core = state.core().await?;
    let mut response = core
        .query(
            "SELECT name, version, label, description, long_description, workspace, kind, \
             is_builtin, app != NONE AS is_app, app.icon AS icon, app.route AS app_route, \
             app.description AS app_description, icon_path, revision, website, authors, \
             dependencies, commands, categories, <string> date_created AS date_created \
             FROM plugins WHERE is_active = true ORDER BY label, name, date_created DESC;",
        )
        .query("SELECT name, db_name FROM organizations;")
        .query("SELECT name, label, categories FROM plugin_workspaces;")
        .await?
        .check()?;
    let rows: Vec<CatalogRow> = response.take(0)?;
    let organizations: Vec<OrgRow> = response.take(1)?;
    let workspaces: std::collections::HashMap<String, WorkspaceLabelRow> = response
        .take::<Vec<WorkspaceLabelRow>>(2)?
        .into_iter()
        .map(|row| (row.name.clone(), row))
        .collect();

    let layout = AppDir::new(&state.config.app_dir);
    let past_failures = crate::plugin_activity::unresolved_failures(&core).await;
    let mut entries: Vec<CatalogEntry> = Vec::with_capacity(rows.len());
    for row in rows {
        let (logo_url, files_added, files_changed, files_removed) =
            revision_details(&layout, &row).await;
        let load_failure = state
            .plugin_runtime
            .load_failure(&row.name, &row.version)
            .or_else(|| past_failures.get(&(row.name.clone(), row.version.clone())).cloned());
        let workspace = row.workspace.as_ref().and_then(|name| workspaces.get(name));
        entries.push(CatalogEntry {
            categories: crate::apps_api::category_labels(
                row.categories.as_deref(),
                workspace.and_then(|w| w.categories.as_deref()),
            ),
            name: row.name,
            version: row.version,
            label: row.label,
            description: row.description,
            long_description: row.long_description,
            category_label: workspace
                .and_then(|w| w.label.clone())
                .filter(|label| !label.trim().is_empty()),
            category: row.workspace,
            kind: row.kind,
            is_app: row.is_app,
            is_builtin: row.is_builtin,
            icon: row.icon,
            logo_url,
            date_created: row.date_created,
            files_added,
            files_changed,
            files_removed,
            website: row.website,
            authors: row.authors.unwrap_or_default(),
            dependencies: row.dependencies.unwrap_or_default(),
            app_route: row.app_route,
            app_description: row.app_description,
            installed_in: Vec::new(),
            seed_commands: seed_command_names(row.commands.as_deref()),
            load_failure,
        });
    }

    for organization in organizations {
        let org_db = state.org(&organization.db_name).await?;
        let installed = aether_core::plugin_manager::installed::list_cached(
            &state.cache,
            &organization.db_name,
            &org_db,
        )
        .await?;
        for entry in &mut entries {
            if installed
                .iter()
                .any(|row| row.plugin_name == entry.name && row.version == entry.version)
            {
                entry.installed_in.push(organization.db_name.clone());
            }
        }
    }
    Ok(entries)
}

/// Logo URL plus the file-level diff for this revision vs its previous one.
async fn revision_details(
    layout: &AppDir,
    row: &CatalogRow,
) -> (Option<String>, Vec<String>, Vec<String>, Vec<String>) {
    let folder = row.revision.as_deref().unwrap_or(row.version.as_str());
    let index = match revisions::read_index(layout, &row.name, folder).await {
        Ok(Some(index)) => index,
        Ok(None) => return (None, Vec::new(), Vec::new(), Vec::new()),
        Err(error) => {
            log::warn!(
                "catalog revision index `{}@{}`: {error}",
                row.name,
                row.version
            );
            return (None, Vec::new(), Vec::new(), Vec::new());
        }
    };
    let logo_url = plugin_assets::logo_url(&row.name, &index, row.icon_path.as_deref());
    let previous = match index.previous.as_deref() {
        Some(previous_folder) => {
            match revisions::read_index(layout, &row.name, previous_folder).await {
                Ok(index) => index,
                Err(error) => {
                    log::warn!(
                        "catalog previous revision `{}` ← `{previous_folder}`: {error}",
                        row.name
                    );
                    None
                }
            }
        }
        None => None,
    };
    let diff = revisions::diff_revision(&index, previous.as_ref());
    (logo_url, diff.added, diff.changed, diff.removed)
}

#[derive(Debug, Deserialize, SurrealValue)]
struct FunctionsRow {
    artifact_path: Option<String>,
    #[serde(default)]
    public_functions: Vec<String>,
    #[serde(default)]
    commands: Vec<serde_json::Value>,
    #[serde(default)]
    schedules: Vec<serde_json::Value>,
    #[serde(default)]
    event_listeners: Vec<serde_json::Value>,
}

/// One function of a plugin and everything the manifest says about it.
#[derive(Debug, Default, Serialize)]
struct FunctionInfo {
    name: String,
    /// The code defines it (false: the manifest names it but the module does not export it).
    exported: bool,
    /// Anonymous visitors may call it (`public_functions`).
    public: bool,
    /// `rule_var_*`: answers a variable in an access rule; not meant to be called by hand.
    rule_variable: bool,
    commands: Vec<serde_json::Value>,
    schedules: Vec<serde_json::Value>,
    /// Events whose delivery runs it.
    listens_to: Vec<String>,
}

fn function_entry<'a>(
    list: &'a mut Vec<FunctionInfo>,
    name: &str,
    exported: bool,
) -> &'a mut FunctionInfo {
    if let Some(at) = list.iter().position(|f| f.name == name) {
        return &mut list[at];
    }
    list.push(FunctionInfo {
        name: name.to_string(),
        exported,
        rule_variable: name.starts_with("rule_var_"),
        ..FunctionInfo::default()
    });
    let last = list.len() - 1;
    &mut list[last]
}

/// `GET /api/ui/catalog/{name}/{version}/functions`: what one catalogued version of a
/// plugin can be called with, read from its code and joined with its manifest.
#[derive(Debug, Deserialize, SurrealValue)]
struct DetailsRow {
    revision: Option<String>,
}

/// `GET /api/ui/catalog/{name}/{version}/details`: what a catalogued version asks for and
/// offers, read from its stored `plugin.toml` and its loaded pages, models and components, so
/// an administrator can see what installing it grants before they do (super users only).
async fn plugin_details(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path((name, version)): axum::extract::Path<(String, String)>,
) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database_error("details", error),
    };
    let rows: Vec<DetailsRow> = match core
        .query("SELECT revision FROM plugins WHERE name = $name AND version = $version LIMIT 1;")
        .bind(("name", name.clone()))
        .bind(("version", version.clone()))
        .await
        .and_then(|r| r.check())
        .and_then(|mut r| r.take(0))
    {
        Ok(rows) => rows,
        Err(error) => return database_error("details", error),
    };
    let Some(row) = rows.into_iter().next() else {
        return failure(
            StatusCode::NOT_FOUND,
            "that plugin version is not in the catalog",
        );
    };

    // The manifest, from the revision's stored `plugin.toml`.
    let layout = AppDir::new(&state.config.app_dir);
    let folder = row.revision.as_deref().unwrap_or(version.as_str());
    let mut manifest = None;
    if let Ok(Some(index)) = revisions::read_index(&layout, &name, folder).await
        && let Some(entry) = index.files.get("plugin.toml")
    {
        let path = layout
            .root()
            .join(revisions::relative_path(&name, entry, "plugin.toml"));
        if let Ok(text) = tokio::fs::read_to_string(&path).await {
            manifest =
                aether_core::plugin_manager::models::plugin_def::PluginManifest::parse(&text).ok();
        }
    }

    let pages =
        aether_core::plugin_manager::surface::pages_cached(&state.cache, &core, &name, &version)
            .await
            .unwrap_or_default();
    let models =
        aether_core::plugin_manager::surface::models_cached(&state.cache, &core, &name, &version)
            .await
            .unwrap_or_default();
    let components = aether_core::plugin_manager::surface::components_cached(
        &state.cache,
        &core,
        &name,
        &version,
    )
    .await
    .unwrap_or_default();

    let access = |list: &[aether_core::plugin_manager::models::plugin_def::AccessModelDef]| {
        list.iter()
            .map(|model| json!({ "name": model.name, "permissions": model.permissions }))
            .collect::<Vec<_>>()
    };
    let (definition, extra) = match &manifest {
        Some(manifest) => {
            let plugin = &manifest.plugin;
            (
                json!({
                    "api_version": plugin.api_version(),
                    "capabilities": plugin.capabilities,
                    "access_models": access(&plugin.access_models),
                    "public_capabilities": plugin.public_capabilities,
                    "public_access_models": access(&plugin.public_access_models),
                    "public_functions": plugin.public_functions,
                    "http_hosts": plugin.http_hosts,
                    "bridges": plugin.bridges,
                    "i18n_default": plugin.i18n.as_ref().map(|i18n| i18n.default.clone()),
                    "code": plugin.code_file(),
                }),
                json!({
                    "roles": manifest.roles.iter().map(|role| json!({
                        "name": role.name, "label": role.label, "description": role.description,
                    })).collect::<Vec<_>>(),
                    "events": manifest.events.iter().map(|event| json!({
                        "name": event.name, "direction": event.direction,
                    })).collect::<Vec<_>>(),
                    "watches": manifest.watch.iter().map(|watch| json!({
                        "name": watch.name, "path": watch.path, "function": watch.function,
                    })).collect::<Vec<_>>(),
                }),
            )
        }
        None => (Value::Null, Value::Null),
    };

    // Why this version is not working, if it is not: the last time loading it failed (since this
    // process started), and the installs and upgrades of the plugin that failed.
    let load_failure = state.plugin_runtime.load_failure(&name, &version);
    let recent_failures = plugin_activity::recent_failures(&core, &name, 5).await;

    Json(json!({
        "plugin": name,
        "version": version,
        "revision": row.revision,
        "load_failure": load_failure,
        "recent_failures": recent_failures,
        "manifest_read": manifest.is_some(),
        "definition": definition,
        "roles": extra.get("roles").cloned().unwrap_or(json!([])),
        "events": extra.get("events").cloned().unwrap_or(json!([])),
        "watches": extra.get("watches").cloned().unwrap_or(json!([])),
        "pages": pages.iter().map(|page| {
            let extends = page.component_tree.get("extends").and_then(Value::as_str);
            json!({
                "route": page.route, "title": page.title, "public": page.is_public,
                "roles": page.required_roles, "extends": extends,
            })
        }).collect::<Vec<_>>(),
        "models": models.iter().map(|(model, definition)| json!({
            "name": model,
            "label": definition.get("label").cloned(),
            "fields": definition.get("fields").and_then(Value::as_array).map(Vec::len),
        })).collect::<Vec<_>>(),
        "components": components.iter().map(|c| c.full_name.clone()).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn plugin_functions(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path((name, version)): axum::extract::Path<(String, String)>,
) -> Response {
    match require_developer(state.databases(), &headers).await {
        Ok(DeveloperOf::Every) => {}
        // Only what one of their organizations has: the rest of the catalog is not theirs to look into.
        Ok(DeveloperOf::Only(organizations)) => {
            let mut has_it = false;
            for organization in &organizations {
                match aether_core::plugin_manager::uninstall::installed_states(state.databases(), organization).await {
                    Ok(rows) => has_it |= rows.iter().any(|row| row.plugin == name && row.version == version),
                    Err(error) => return removal_failure("functions", error),
                }
            }
            if !has_it {
                return failure(StatusCode::FORBIDDEN, "your organization does not have that plugin version");
            }
        }
        Err(refusal) => return refusal.into_response(),
    }
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database_error("functions", error),
    };
    let mut response = match core
        .query(
            "SELECT artifact_path, public_functions, commands, schedules, event_listeners \
             FROM plugins WHERE name = $name AND version = $version LIMIT 1;",
        )
        .bind(("name", name.clone()))
        .bind(("version", version.clone()))
        .await
        .and_then(|r| r.check())
    {
        Ok(response) => response,
        Err(error) => return database_error("functions", error),
    };
    let rows: Vec<FunctionsRow> = match response.take(0) {
        Ok(rows) => rows,
        Err(error) => return database_error("functions", error),
    };
    let Some(row) = rows.into_iter().next() else {
        return failure(
            StatusCode::NOT_FOUND,
            "that plugin version is not in the catalog",
        );
    };

    // The code: the functions it defines, and what kind of plugin it is.
    let mut kind = "unknown";
    let mut defined: Option<Vec<String>> = None;
    if let Some(path) = row.artifact_path.as_deref() {
        let file = AppDir::new(&state.config.app_dir).root().join(path);
        if let Ok(bytes) = tokio::fs::read(&file).await {
            if path.ends_with(".rhai") {
                kind = "rhai";
                defined = Some(aether_core::plugin_manager::exports::rhai_functions(
                    &String::from_utf8_lossy(&bytes),
                ));
            } else if path.ends_with(".lua") {
                kind = "lua";
                defined = Some(aether_core::plugin_manager::exports::lua_functions(
                    &String::from_utf8_lossy(&bytes),
                ));
            } else if let Some(names) = aether_core::plugin_manager::exports::wasm_exports(&bytes) {
                kind = "wasm";
                defined = Some(names);
            }
        }
    }

    let mut functions: Vec<FunctionInfo> = Vec::new();
    for function in defined.iter().flatten() {
        function_entry(&mut functions, function, true);
    }
    // The manifest: each way a function is reachable. One the code lacks is still listed, marked.
    let exported = |functions: &[FunctionInfo], name: &str| {
        defined.is_none() || functions.iter().any(|f| f.name == name && f.exported)
    };
    for function in &row.public_functions {
        let known = exported(&functions, function);
        function_entry(&mut functions, function, known).public = true;
    }
    for command in &row.commands {
        if let Some(function) = command.get("function").and_then(|v| v.as_str()) {
            let known = exported(&functions, function);
            function_entry(&mut functions, function, known)
                .commands
                .push(json!({
                    "name": command.get("name"),
                    "help": command.get("help"),
                    "args": command.get("args"),
                    "on_install": command.get("on_install"),
                    "on_upgrade": command.get("on_upgrade"),
                }));
        }
    }
    for task in &row.schedules {
        if let Some(function) = task.get("function").and_then(|v| v.as_str()) {
            let known = exported(&functions, function);
            function_entry(&mut functions, function, known)
                .schedules
                .push(json!({
                    "name": task.get("name"),
                    "every": task.get("every"),
                    "cron": task.get("cron"),
                }));
        }
    }
    for listener in &row.event_listeners {
        if let (Some(function), Some(event)) = (
            listener.get("function").and_then(|v| v.as_str()),
            listener.get("event").and_then(|v| v.as_str()),
        ) {
            let known = exported(&functions, function);
            function_entry(&mut functions, function, known)
                .listens_to
                .push(event.to_string());
        }
    }
    // Code that could not be read tells nothing about what is missing.
    if defined.is_none() {
        for function in &mut functions {
            function.exported = true;
        }
    }
    functions.sort_by(|a, b| a.name.cmp(&b.name));
    Json(json!({
        "plugin": name,
        "version": version,
        "kind": kind,
        // Whether the code could be read, so the page can say so instead of showing nothing.
        "inspected": defined.is_some(),
        "functions": functions,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct InstallBody {
    /// `name@version`, as `--install-plugin` takes them.
    plugins: Vec<String>,
    /// Organization database names.
    organizations: Vec<String>,
}

/// What happened in one organization.
#[derive(Debug, Serialize)]
struct OrgOutcome {
    organization: String,
    installed: Vec<String>,
    /// Plugins the organization already had at another version, moved to the one chosen
    /// (`name@version`).
    upgraded: Vec<String>,
    already_installed: Vec<String>,
    error: Option<String>,
}

/// Installing runs each plugin's install seeds, which compile it: a big workspace takes
/// minutes. The work runs as its own task, so a client that gives up cannot cancel it half way.
async fn install(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<InstallBody>,
) -> Response {
    match tokio::spawn(install_in_orgs(state, headers, body)).await {
        Ok(response) => response,
        Err(error) => {
            log::error!("install task failed: {error}");
            failure(StatusCode::INTERNAL_SERVER_ERROR, "the install stopped unexpectedly")
        }
    }
}

async fn install_in_orgs(state: AppState, headers: HeaderMap, body: InstallBody) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    if body.plugins.is_empty() || body.organizations.is_empty() {
        return failure(
            StatusCode::BAD_REQUEST,
            "choose at least one app and one organization",
        );
    }
    if body.plugins.len() > MAX_SELECTION || body.organizations.len() > MAX_SELECTION {
        return failure(StatusCode::BAD_REQUEST, "too many selections");
    }
    let actor = Actor::from_headers(state.databases(), &headers).await;
    let mut specs = Vec::with_capacity(body.plugins.len());
    for raw in &body.plugins {
        match raw.parse::<PluginSpec>() {
            Ok(spec) => specs.push(spec),
            Err(error) => return failure(StatusCode::BAD_REQUEST, &error.to_string()),
        }
    }

    // Installing selects databases itself, so it gets a session of its own.
    let mut outcomes = Vec::with_capacity(body.organizations.len());
    for organization in body.organizations {
        // A plugin the organization already has at another version is moved to the chosen one
        // (installing it again would be refused); the rest are installed.
        crate::plugins_changed(&state, &organization);
        let have: std::collections::HashMap<String, String> = match state.org(&organization).await {
            Ok(org) => aether_core::plugin_manager::installed::list_cached(
                &state.cache,
                &organization,
                &org,
            )
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(|row| (row.plugin_name, row.version))
                    .collect()
            })
            .unwrap_or_default(),
            Err(_) => Default::default(),
        };
        let (moves, fresh): (Vec<PluginSpec>, Vec<PluginSpec>) =
            specs.iter().cloned().partition(|spec| {
                spec.version.is_some()
                    && have
                        .get(&spec.name)
                        .is_some_and(|v| Some(v) != spec.version.as_ref())
            });
        let mut upgraded: Vec<String> = Vec::new();
        // A newer version may depend on a plugin the organization does not have yet (a shared
        // component plugin, say): install those first, so the move is not refused for them.
        let mut brought: Vec<PluginSpec> = Vec::new();
        let mut brought_installed: Vec<String> = Vec::new();
        if !moves.is_empty()
            && let Ok(core) = state.core().await
        {
            for spec in &moves {
                let mut response = match core
                    .query(
                        "SELECT VALUE dependencies FROM plugins WHERE name = $name AND version = $version LIMIT 1;",
                    )
                    .bind(("name", spec.name.clone()))
                    .bind(("version", spec.version.clone().unwrap_or_default()))
                    .await
                {
                    Ok(response) => response,
                    Err(_) => continue,
                };
                let lists: Vec<Option<Vec<String>>> = response.take(0).unwrap_or_default();
                for dependency in lists.into_iter().flatten().flatten() {
                    let present = have.contains_key(&dependency)
                        || brought.iter().any(|known| known.name == dependency)
                        || fresh.iter().any(|known| known.name == dependency);
                    if !present {
                        brought.push(PluginSpec {
                            name: dependency,
                            version: None,
                        });
                    }
                }
            }
        }
        if !brought.is_empty() {
            match install_plugins(
                state.databases(),
                &organization,
                &brought,
            )
            .await
            {
                Ok(report) => {
                    crate::plugins_changed(&state, &organization);
                    brought_installed = report
                        .installed
                        .iter()
                        .map(|(name, version)| format!("{name}@{version}"))
                        .collect();
                    log_installed(
                        &state,
                        &actor,
                        &organization,
                        "desk:install",
                        &report.installed,
                        true,
                    )
                    .await;
                    // Dependencies that came along are seeded too, before the plugins that need them.
                    let names: Vec<String> = report
                        .installed
                        .iter()
                        .map(|(name, _)| name.clone())
                        .collect();
                    if !names.is_empty() {
                        match crate::plugin_commands::run_lifecycle(
                            &state,
                            &organization,
                            &names,
                            crate::plugin_commands::LifecyclePhase::Install,
                            "system:install",
                        )
                        .await
                        {
                            Ok(seeds) => {
                                for seed in seeds.iter().filter(|s| !s.ok) {
                                    log::warn!(
                                        "install seed {}.{} in `{organization}` failed: {}",
                                        seed.plugin,
                                        seed.command,
                                        seed.detail.as_deref().unwrap_or("unknown")
                                    );
                                }
                            }
                            Err(error) => {
                                log::warn!("dependency seeds in `{organization}` failed: {error}");
                            }
                        }
                    }
                }
                Err(error) => {
                    log::warn!("installing dependencies in `{organization}` failed: {error}");
                    log_failed(
                        &state,
                        &actor,
                        &organization,
                        "desk:install",
                        plugin_activity::kind::INSTALL,
                        &brought,
                        &error.to_string(),
                    )
                    .await;
                    outcomes.push(OrgOutcome {
                        organization,
                        installed: Vec::new(),
                        upgraded: Vec::new(),
                        already_installed: Vec::new(),
                        error: Some(error.to_string()),
                    });
                    continue;
                }
            }
        }
        if !moves.is_empty() {
            match upgrade_plugins(
                state.databases(),
                &organization,
                &moves,
            )
            .await
            {
                Ok(report) => {
                    crate::plugins_changed(&state, &organization);
                    let names: Vec<String> = report
                        .upgraded
                        .iter()
                        .map(|(name, _, _)| name.clone())
                        .collect();
                    upgraded = report
                        .upgraded
                        .iter()
                        .map(|(name, _, to)| format!("{name}@{to}"))
                        .collect();
                    log_upgraded(
                        &state,
                        &actor,
                        &organization,
                        "desk:upgrade",
                        &report.upgraded,
                    )
                    .await;
                    if !names.is_empty()
                        && let Err(error) = crate::plugin_commands::run_lifecycle(
                            &state,
                            &organization,
                            &names,
                            crate::plugin_commands::LifecyclePhase::Upgrade,
                            "system:install",
                        )
                        .await
                    {
                        log::warn!("upgrade seeds in `{organization}` failed: {error}");
                    }
                }
                Err(error) => {
                    log::warn!("upgrading in organization `{organization}` failed: {error}");
                    log_failed(
                        &state,
                        &actor,
                        &organization,
                        "desk:upgrade",
                        plugin_activity::kind::UPGRADE,
                        &moves,
                        &error.to_string(),
                    )
                    .await;
                    outcomes.push(OrgOutcome {
                        organization,
                        installed: Vec::new(),
                        upgraded: Vec::new(),
                        already_installed: Vec::new(),
                        error: Some(error.to_string()),
                    });
                    continue;
                }
            }
        }
        let result = if fresh.is_empty() {
            Ok(aether_core::plugin_manager::catalog::InstallReport::default())
        } else {
            install_plugins(
                state.databases(),
                &organization,
                &fresh,
            )
            .await
        };
        let versions = |pairs: Vec<(String, String)>| {
            pairs
                .into_iter()
                .map(|(name, version)| format!("{name}@{version}"))
                .collect::<Vec<_>>()
        };
        outcomes.push(match result {
            Ok(report) => {
                log::info!(
                    "installed {} plugin(s) in organization `{organization}` ({} already there)",
                    report.installed.len(),
                    report.already_installed.len()
                );
                crate::plugins_changed(&state, &organization);
                log_installed(
                    &state,
                    &actor,
                    &organization,
                    "desk:install",
                    &report.installed,
                    false,
                )
                .await;
                let seed_plugins: Vec<String> = report
                    .installed
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect();
                if !seed_plugins.is_empty() {
                    match crate::plugin_commands::run_lifecycle(
                        &state,
                        &organization,
                        &seed_plugins,
                        crate::plugin_commands::LifecyclePhase::Install,
                        "system:install",
                    )
                    .await
                    {
                        Ok(seeds) => {
                            for seed in seeds.iter().filter(|s| !s.ok) {
                                log::warn!(
                                    "install seed {}.{} in `{organization}` failed: {}",
                                    seed.plugin,
                                    seed.command,
                                    seed.detail.as_deref().unwrap_or("unknown")
                                );
                            }
                        }
                        Err(error) => {
                            log::warn!("install seeds in `{organization}` failed: {error}");
                        }
                    }
                }
                let mut installed = brought_installed;
                installed.extend(versions(report.installed));
                if !installed.is_empty() {
                    // The kernel tells the organization's members what changed.
                    let note = aether_core::notifications::NewNotification::kernel(
                        aether_core::notifications::Level::Success,
                        format!("{} installed", installed.join(", ")),
                        None,
                    );
                    if let Err(error) = state.notify(&organization, note).await {
                        log::warn!("install notification for `{organization}`: {error}");
                    }
                }
                OrgOutcome {
                    organization,
                    installed,
                    upgraded,
                    already_installed: versions(report.already_installed),
                    error: None,
                }
            }
            Err(error) => {
                log::warn!("installing in organization `{organization}` failed: {error}");
                log_failed(
                    &state,
                    &actor,
                    &organization,
                    "desk:install",
                    plugin_activity::kind::INSTALL,
                    &fresh,
                    &error.to_string(),
                )
                .await;
                OrgOutcome {
                    organization,
                    installed: Vec::new(),
                    upgraded,
                    already_installed: Vec::new(),
                    error: Some(error.to_string()),
                }
            }
        });
    }
    Json(json!({ "results": outcomes })).into_response()
}

#[derive(Debug, Deserialize)]
struct UninstallBody {
    /// Plugin names (no version); each must be installed in the organization.
    plugins: Vec<String>,
    /// Organization database name.
    organization: String,
    /// Also drop the tables the plugins' models created (records are backed up to
    /// `<app_dir>/purge-backups` first). Without it the data is kept, orphaned.
    #[serde(default)]
    purge: bool,
}

/// Uninstall plugins from one organization. By default the data they created is kept (orphaned,
/// picked up again by a later install); with `purge` it is backed up and dropped. Refused while
/// another installed plugin needs one.
async fn uninstall(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UninstallBody>,
) -> Response {
    use aether_core::plugin_manager::uninstall::{self as removal, UninstallError, UninstallMode};

    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let names: Vec<String> = body
        .plugins
        .into_iter()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() || body.organization.trim().is_empty() {
        return failure(
            StatusCode::BAD_REQUEST,
            "choose at least one plugin and an organization",
        );
    }
    if names.len() > MAX_SELECTION {
        return failure(StatusCode::BAD_REQUEST, "too many selections");
    }
    let actor = Actor::from_headers(state.databases(), &headers).await;
    let organization = body.organization;
    let mode = if body.purge {
        UninstallMode::Purge
    } else {
        UninstallMode::KeepData
    };
    // Removal runs as its own task so a client that gives up cannot stop it half way.
    let work = tokio::spawn(async move {
        let session = state.fresh_session();
        let going = removal::check_uninstall(
            state.databases(),
            &organization,
            &names,
        )
        .await?;
        // The plugins' own cleanup runs while they are still installed.
        let hooked: Vec<String> = going.iter().map(|(name, _)| name.clone()).collect();
        match crate::plugin_commands::run_lifecycle(
            &state,
            &organization,
            &hooked,
            crate::plugin_commands::LifecyclePhase::Uninstall,
            "system:uninstall",
        )
        .await
        {
            Ok(seeds) => {
                for seed in seeds.iter().filter(|s| !s.ok) {
                    log::warn!(
                        "uninstall hook {}.{} in `{organization}` failed: {}",
                        seed.plugin,
                        seed.command,
                        seed.detail.as_deref().unwrap_or("unknown")
                    );
                }
            }
            Err(error) => log::warn!("uninstall hooks in `{organization}` failed: {error}"),
        }
        if mode == UninstallMode::Purge {
            // The records are written out before anything is dropped; no backup, no purge.
            let dir = AppDir::new(&state.config.app_dir).root().join("purge-backups");
            for (name, _) in &going {
                let data = removal::owned_data(&session, name).await?;
                if !data.tables.is_empty() {
                    let path =
                        removal::backup_tables(state.databases(), &organization, &data, &dir).await?;
                    log::info!("backed up `{name}` of `{organization}` to {}", path.display());
                }
            }
        }
        let report = removal::uninstall_plugins(
            state.databases(),
            &organization,
            &names,
            mode,
        )
        .await?;
        crate::plugins_changed(&state, &organization);
        for (name, version) in &report.uninstalled {
            let tables: Vec<&String> = report
                .kept
                .iter()
                .chain(&report.purged)
                .filter(|data| &data.plugin == name)
                .flat_map(|data| data.tables.iter().map(|table| &table.table))
                .collect();
            plugin_activity::record(
                &state,
                Entry {
                    kind: if mode == UninstallMode::Purge {
                        plugin_activity::kind::PURGE
                    } else {
                        plugin_activity::kind::UNINSTALL
                    },
                    plugin: name.clone(),
                    from_version: Some(version.clone()),
                    to_version: None,
                    organization: Some(organization.clone()),
                    actor: actor.clone(),
                    source: "desk:uninstall".to_string(),
                    ok: true,
                    error: None,
                    detail: json!({ "tables": tables }),
                },
            )
            .await;
        }
        Ok::<_, UninstallError>(report)
    });
    match work.await {
        Ok(Ok(report)) => Json(json!({
            "uninstalled": report
                .uninstalled
                .iter()
                .map(|(name, version)| format!("{name}@{version}"))
                .collect::<Vec<_>>(),
            "kept_data": report.kept.iter().map(|data| json!({
                "plugin": data.plugin,
                "tables": data.tables.len(),
                "records": data.rows(),
            })).collect::<Vec<_>>(),
            "purged_data": report.purged.iter().map(|data| json!({
                "plugin": data.plugin,
                "tables": data.tables.len(),
                "records": data.rows(),
            })).collect::<Vec<_>>(),
        }))
        .into_response(),
        Ok(Err(UninstallError::Database(error))) => database_error("uninstall", error),
        Ok(Err(error)) => failure(StatusCode::CONFLICT, &error.to_string()),
        Err(error) => {
            log::error!("uninstall task failed: {error}");
            failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the uninstall stopped unexpectedly",
            )
        }
    }
}

/// A plugin's tables and record counts, as the desk shows them before and after a purge.
fn data_json(data: &aether_core::plugin_manager::uninstall::PluginData) -> Value {
    json!({
        "plugin": data.plugin,
        "records": data.rows(),
        "tables": data.tables.iter().map(|table| json!({
            "table": table.table,
            "model": table.model,
            "records": table.rows,
        })).collect::<Vec<_>>(),
    })
}

/// An uninstall error as a response: a refusal the person can act on, or a database failure.
fn removal_failure(
    context: &str,
    error: aether_core::plugin_manager::uninstall::UninstallError,
) -> Response {
    use aether_core::plugin_manager::uninstall::UninstallError;
    match error {
        UninstallError::Database(error) => database_error(context, error),
        UninstallError::OrganizationNotFound(_) => failure(StatusCode::NOT_FOUND, &error.to_string()),
        other => failure(StatusCode::CONFLICT, &other.to_string()),
    }
}

/// What uninstalling `plugins` would do, without doing it: the order they go in and, for a purge,
/// the tables and records that would be dropped. Refused like the uninstall itself when another
/// installed plugin needs one.
async fn uninstall_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UninstallBody>,
) -> Response {
    use aether_core::plugin_manager::uninstall as removal;

    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let names: Vec<String> = body
        .plugins
        .into_iter()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() || names.len() > MAX_SELECTION {
        return failure(StatusCode::BAD_REQUEST, "choose between 1 and 200 plugins");
    }
    let session = state.fresh_session();
    let going = match removal::check_uninstall(
        state.databases(),
        &body.organization,
        &names,
    )
    .await
    {
        Ok(going) => going,
        Err(error) => return removal_failure("uninstall preview", error),
    };
    let mut data = Vec::with_capacity(going.len());
    for (name, _) in &going {
        match removal::owned_data(&session, name).await {
            Ok(owned) => data.push(data_json(&owned)),
            Err(error) => return removal_failure("uninstall preview", error),
        }
    }
    Json(json!({
        "plan": going
            .iter()
            .map(|(name, version)| json!({ "name": name, "version": version }))
            .collect::<Vec<_>>(),
        "data": data,
    }))
    .into_response()
}

/// The plugins installed in one organization (enabled or not, with their dependency ties) and
/// the data plugins uninstalled earlier left behind.
async fn organization_plugins(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(db): axum::extract::Path<String>,
) -> Response {
    use aether_core::plugin_manager::uninstall as removal;

    if let Err(refusal) = require_org_developer(state.databases(), &headers, &db).await {
        return refusal.into_response();
    }
    let past_failures = match state.core().await {
        Ok(core) => crate::plugin_activity::unresolved_failures(&core).await,
        Err(_) => Default::default(),
    };
    let installed =
        match removal::installed_states(state.databases(), &db).await
        {
            Ok(installed) => installed,
            Err(error) => return removal_failure("organization plugins", error),
        };
    let orphans =
        match removal::list_orphans(state.databases(), &db).await {
            Ok(orphans) => orphans,
            Err(error) => return removal_failure("organization orphans", error),
        };
    Json(json!({
        "installed": installed.iter().map(|row| json!({
            "name": row.plugin,
            "version": row.version,
            "is_enabled": row.is_enabled,
            "dependencies": row.dependencies,
            "dependents": row.dependents,
            "load_failure": state.plugin_runtime.load_failure(&row.plugin, &row.version)
                .or_else(|| past_failures.get(&(row.plugin.clone(), row.version.clone())).cloned()),
        })).collect::<Vec<_>>(),
        "orphans": orphans.iter().map(data_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct EnabledBody {
    plugin: String,
    /// Organization database name.
    organization: String,
    enabled: bool,
}

/// Switch an installed plugin on or off in one organization. Nothing is removed.
async fn set_enabled(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<EnabledBody>,
) -> Response {
    use aether_core::plugin_manager::uninstall as removal;

    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let actor = Actor::from_headers(state.databases(), &headers).await;
    let version = match removal::set_enabled(
        state.databases(),
        &body.organization,
        body.plugin.trim(),
        body.enabled,
    )
    .await
    {
        Ok(version) => version,
        Err(error) => return removal_failure("enable", error),
    };
    crate::plugins_changed(&state, &body.organization);
    plugin_activity::record(
        &state,
        Entry {
            kind: if body.enabled {
                plugin_activity::kind::ENABLE
            } else {
                plugin_activity::kind::DISABLE
            },
            plugin: body.plugin.trim().to_string(),
            from_version: Some(version.clone()),
            to_version: None,
            organization: Some(body.organization.clone()),
            actor,
            source: if body.enabled { "desk:enable" } else { "desk:disable" }.to_string(),
            ok: true,
            error: None,
            detail: json!({}),
        },
    )
    .await;
    Json(json!({ "plugin": body.plugin.trim(), "version": version, "is_enabled": body.enabled }))
        .into_response()
}

#[derive(Debug, Deserialize)]
struct PurgeOrphansBody {
    plugin: String,
    /// Organization database name.
    organization: String,
}

/// Drop the data an uninstalled plugin left in one organization, after backing its records up
/// to `<app_dir>/purge-backups`. Final.
async fn purge_orphans(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PurgeOrphansBody>,
) -> Response {
    use aether_core::plugin_manager::uninstall::{self as removal, UninstallError};

    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let actor = Actor::from_headers(state.databases(), &headers).await;
    let plugin = body.plugin.trim().to_string();
    let organization = body.organization;
    // Like the uninstall, the purge runs as its own task so a client that gives up cannot stop it.
    let work = tokio::spawn(async move {
        let session = state.fresh_session();
        let data = removal::orphan_data(
            state.databases(),
            &organization,
            &plugin,
        )
        .await?;
        let dir = AppDir::new(&state.config.app_dir).root().join("purge-backups");
        let path = removal::backup_tables(state.databases(), &organization, &data, &dir).await?;
        log::info!("backed up `{plugin}` of `{organization}` to {}", path.display());
        let data = removal::purge_orphans(
            state.databases(),
            &organization,
            &plugin,
        )
        .await?;
        plugin_activity::record(
            &state,
            Entry {
                kind: plugin_activity::kind::PURGE,
                plugin: plugin.clone(),
                from_version: None,
                to_version: None,
                organization: Some(organization.clone()),
                actor,
                source: "desk:purge".to_string(),
                ok: true,
                error: None,
                detail: json!({
                    "tables": data.tables.iter().map(|table| &table.table).collect::<Vec<_>>(),
                }),
            },
        )
        .await;
        Ok::<_, UninstallError>(data)
    });
    match work.await {
        Ok(Ok(data)) => Json(json!({ "purged": data_json(&data) })).into_response(),
        Ok(Err(error)) => removal_failure("purge orphans", error),
        Err(error) => {
            log::error!("purge task failed: {error}");
            failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the purge stopped unexpectedly",
            )
        }
    }
}

#[derive(Debug, Deserialize)]
struct SeedBody {
    /// Plugin names (no version); each must be installed in the target organization.
    plugins: Vec<String>,
    /// Organization database names.
    organizations: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SeedOutcome {
    organization: String,
    seeded: Vec<String>,
    failed: Vec<String>,
    error: Option<String>,
}

/// Re-run master-data seed commands (`on_install` / `on_upgrade`) for installed plugins.
async fn seed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SeedBody>,
) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    if body.plugins.is_empty() || body.organizations.is_empty() {
        return failure(
            StatusCode::BAD_REQUEST,
            "choose at least one app and one organization",
        );
    }
    if body.plugins.len() > MAX_SELECTION || body.organizations.len() > MAX_SELECTION {
        return failure(StatusCode::BAD_REQUEST, "too many selections");
    }
    let plugins: Vec<String> = body
        .plugins
        .into_iter()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect();
    if plugins.is_empty() {
        return failure(StatusCode::BAD_REQUEST, "choose at least one app");
    }

    let mut outcomes = Vec::with_capacity(body.organizations.len());
    for organization in body.organizations {
        match crate::plugin_commands::run_lifecycle(
            &state,
            &organization,
            &plugins,
            crate::plugin_commands::LifecyclePhase::Seed,
            "system:desk-seed",
        )
        .await
        {
            Ok(reports) => {
                let seeded: Vec<String> = reports
                    .iter()
                    .filter(|r| r.ok)
                    .map(|r| format!("{}.{}", r.plugin, r.command))
                    .collect();
                let failed: Vec<String> = reports
                    .iter()
                    .filter(|r| !r.ok)
                    .map(|r| {
                        format!(
                            "{}.{}: {}",
                            r.plugin,
                            r.command,
                            r.detail.as_deref().unwrap_or("failed")
                        )
                    })
                    .collect();
                if seeded.is_empty() && failed.is_empty() {
                    outcomes.push(SeedOutcome {
                        organization,
                        seeded,
                        failed,
                        error: Some(
                            "none of those plugins offer seed commands in this organization".into(),
                        ),
                    });
                } else {
                    outcomes.push(SeedOutcome {
                        organization,
                        seeded,
                        failed,
                        error: None,
                    });
                }
            }
            Err(error) => {
                log::warn!("seeding in organization `{organization}` failed: {error}");
                outcomes.push(SeedOutcome {
                    organization,
                    seeded: Vec::new(),
                    failed: Vec::new(),
                    error: Some(error.to_string()),
                });
            }
        }
    }
    Json(json!({ "results": outcomes })).into_response()
}

/// `GET /api/ui/plugins/runtime`: how the compiled-plugin cache is doing, for tuning
/// `[plugin_runtime]`. Many evictions with the same plugins loading again and again mean
/// the memory budget is too small.
async fn runtime_stats(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    Json(json!({ "runtime": state.plugin_runtime.stats().await })).into_response()
}

#[derive(Debug, Deserialize)]
struct ReloadBody {
    /// Optional override paths (package/workspace dirs or names). When omitted,
    /// re-reads `plugin_paths` from the config file on disk.
    #[serde(default)]
    paths: Option<Vec<String>>,
    /// Move every organization that has a reloaded plugin installed to its new revision
    /// (default true), as `--watch` does. Turn off to only load into the catalog.
    #[serde(default)]
    apply: Option<bool>,
}

/// One organization moved to a freshly loaded revision.
#[derive(Debug, Serialize)]
struct Applied {
    organization: String,
    plugin: String,
    version: String,
    ok: bool,
    error: Option<String>,
}

/// Record plugins installed in an organization.
async fn log_installed(
    state: &AppState,
    actor: &Actor,
    organization: &str,
    source: &str,
    installed: &[(String, String)],
    as_dependency: bool,
) {
    for (name, version) in installed {
        plugin_activity::record(
            state,
            Entry {
                kind: plugin_activity::kind::INSTALL,
                plugin: name.clone(),
                from_version: None,
                to_version: Some(version.clone()),
                organization: Some(organization.to_string()),
                actor: actor.clone(),
                source: source.to_string(),
                ok: true,
                error: None,
                detail: json!({ "as_dependency": as_dependency }),
            },
        )
        .await;
    }
}

/// Record plugins moved to another revision in an organization.
async fn log_upgraded(
    state: &AppState,
    actor: &Actor,
    organization: &str,
    source: &str,
    upgraded: &[(String, String, String)],
) {
    for (name, from, to) in upgraded {
        plugin_activity::record(
            state,
            Entry {
                kind: plugin_activity::kind::UPGRADE,
                plugin: name.clone(),
                from_version: Some(from.clone()),
                to_version: Some(to.clone()),
                organization: Some(organization.to_string()),
                actor: actor.clone(),
                source: source.to_string(),
                ok: true,
                error: None,
                detail: Value::Null,
            },
        )
        .await;
    }
}

/// Record an install or upgrade that failed, for each plugin that was being moved.
async fn log_failed(
    state: &AppState,
    actor: &Actor,
    organization: &str,
    source: &str,
    kind: &'static str,
    specs: &[PluginSpec],
    error: &str,
) {
    for spec in specs {
        plugin_activity::record(
            state,
            Entry {
                kind,
                plugin: spec.name.clone(),
                from_version: None,
                to_version: spec.version.clone(),
                organization: Some(organization.to_string()),
                actor: actor.clone(),
                source: source.to_string(),
                ok: false,
                error: Some(error.to_string()),
                detail: Value::Null,
            },
        )
        .await;
    }
}

/// Record what a catalog load changed (unchanged plugins are not logged).
async fn log_loaded(state: &AppState, actor: &Actor, source: &str, loaded: &[LoadedEntry]) {
    for row in loaded.iter().filter(|row| row.created) {
        plugin_activity::record(
            state,
            Entry {
                kind: plugin_activity::kind::CATALOG_LOAD,
                plugin: row.name.clone(),
                from_version: None,
                to_version: Some(row.version.clone()),
                organization: None,
                actor: actor.clone(),
                source: source.to_string(),
                ok: true,
                error: None,
                detail: Value::Null,
            },
        )
        .await;
    }
}

/// Move organizations that have a plugin installed to the revision just loaded for it, and drop
/// the caches that still describe the old one. Plugins that did not change are left alone.
async fn apply_loaded(
    state: &AppState,
    loaded: &[LoadedEntry],
    actor: &Actor,
    source: &str,
) -> Vec<Applied> {
    let mut applied = Vec::new();
    let fresh: Vec<&LoadedEntry> = loaded.iter().filter(|row| row.created).collect();
    if fresh.is_empty() {
        return applied;
    }
    let organizations: Vec<OrgRow> = async {
        let core = state.core().await?;
        let mut response = core
            .query("SELECT name, db_name FROM organizations;")
            .await?
            .check()?;
        response.take(0)
    }
    .await
    .unwrap_or_default();

    for row in &fresh {
        aether_core::plugin_manager::surface::invalidate(&state.cache, &row.name, &row.version);
    }
    for organization in organizations {
        crate::plugins_changed(&state, &organization.db_name);
        let have: Vec<String> = match state.org(&organization.db_name).await {
            Ok(org) => aether_core::plugin_manager::installed::list_cached(
                &state.cache,
                &organization.db_name,
                &org,
            )
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(|installed| installed.plugin_name)
                    .collect()
            })
            .unwrap_or_default(),
            Err(_) => continue,
        };
        // Loaded dependencies first, so a dependent never moves ahead of what it needs.
        for row in fresh.iter().filter(|row| have.contains(&row.name)) {
            let spec = PluginSpec {
                name: row.name.clone(),
                version: Some(row.version.clone()),
            };
            let result = upgrade_plugins(
                state.databases(),
                &organization.db_name,
                std::slice::from_ref(&spec),
            )
            .await;
            let error = match result {
                Ok(report) => {
                    crate::plugins_changed(state, &organization.db_name);
                    log_upgraded(
                        state,
                        actor,
                        &organization.db_name,
                        source,
                        &report.upgraded,
                    )
                    .await;
                    if !report.upgraded.is_empty()
                        && let Err(error) = crate::plugin_commands::run_lifecycle(
                            state,
                            &organization.db_name,
                            std::slice::from_ref(&row.name),
                            crate::plugin_commands::LifecyclePhase::Upgrade,
                            "system:reload",
                        )
                        .await
                    {
                        log::warn!("upgrade seeds for `{}` failed: {error}", row.name);
                    }
                    None
                }
                Err(error) => {
                    log::warn!(
                        "moving `{}` in `{}` to {} failed: {error}",
                        row.name,
                        organization.db_name,
                        row.version
                    );
                    log_failed(
                        state,
                        actor,
                        &organization.db_name,
                        source,
                        plugin_activity::kind::UPGRADE,
                        std::slice::from_ref(&spec),
                        &error.to_string(),
                    )
                    .await;
                    Some(error.to_string())
                }
            };
            applied.push(Applied {
                organization: organization.db_name.clone(),
                plugin: row.name.clone(),
                version: row.version.clone(),
                ok: error.is_none(),
                error,
            });
        }
    }
    applied
}

#[derive(Debug, Serialize)]
struct LoadedEntry {
    name: String,
    version: String,
    created: bool,
    revision: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UploadBody {
    filename: String,
    content_base64: String,
}

pub fn search_roots_for(state: &AppState) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Some(config_path) = &state.config_path
        && let Some(parent) = config_path.parent()
    {
        let parent = parent.to_path_buf();
        if !roots.iter().any(|root| root == &parent) {
            roots.push(parent);
        }
    }
    if roots.is_empty() {
        roots.push(PathBuf::from("."));
    }
    roots
}

fn resolve_reload_entries(state: &AppState, body: &ReloadBody) -> Result<Vec<PathBuf>, Response> {
    if let Some(paths) = &body.paths {
        let entries: Vec<PathBuf> = paths
            .iter()
            .map(|raw| raw.trim())
            .filter(|raw| !raw.is_empty())
            .map(PathBuf::from)
            .collect();
        if entries.is_empty() {
            return Err(failure(
                StatusCode::BAD_REQUEST,
                "paths must name at least one package, workspace, or workspace name",
            ));
        }
        return Ok(entries);
    }
    if let Some(config_path) = &state.config_path {
        match peek_plugin_paths(config_path) {
            Ok(paths) if !paths.is_empty() => Ok(paths),
            Ok(_) => Err(failure(
                StatusCode::BAD_REQUEST,
                "plugin_paths in the config file is empty; add packages or workspaces, or pass paths",
            )),
            Err(error) => {
                log::warn!("catalog reload: could not re-read plugin_paths: {error}");
                Err(failure(
                    StatusCode::BAD_REQUEST,
                    &format!(
                        "could not read plugin_paths from {}: {error}",
                        config_path.display()
                    ),
                ))
            }
        }
    } else if !state.config.plugin_paths.is_empty() {
        Ok(state.config.plugin_paths.clone())
    } else {
        Err(failure(
            StatusCode::BAD_REQUEST,
            "no config file path is known and plugin_paths is empty; pass paths or restart with -c aether.toml",
        ))
    }
}

async fn run_catalog_load(
    state: &AppState,
    entries: &[PathBuf],
) -> Result<Vec<LoadedEntry>, Response> {
    let search_roots = search_roots_for(state);
    let core = state.core().await.map_err(|error| {
        log::error!("catalog load: core database: {error}");
        failure(StatusCode::INTERNAL_SERVER_ERROR, "database error")
    })?;
    let loaded = load::load_into_catalog(
        &core,
        &state.config.app_dir,
        Some(&state.cache),
        entries,
        &search_roots,
    )
    .await
    .map_err(|error| {
        log::warn!("catalog load failed: {error}");
        failure(StatusCode::BAD_REQUEST, &error.to_string())
    })?;
    Ok(loaded
        .into_iter()
        .map(|plugin| LoadedEntry {
            name: plugin.name,
            version: plugin.version,
            created: plugin.created,
            revision: plugin.revision,
        })
        .collect())
}

async fn reload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ReloadBody>,
) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let actor = Actor::from_headers(state.databases(), &headers).await;
    let entries = match resolve_reload_entries(&state, &body) {
        Ok(entries) => entries,
        Err(response) => return response,
    };
    match run_catalog_load(&state, &entries).await {
        Ok(loaded) => {
            let created = loaded.iter().filter(|row| row.created).count();
            log::info!(
                "catalog reload: {} package(s), {} new revision(s)",
                loaded.len(),
                created
            );
            // Loading only fills the catalog. Moving organizations to what was loaded is a separate,
            // explicit step (`apply: true`).
            log_loaded(&state, &actor, "desk:reload", &loaded).await;
            let applied = if body.apply.unwrap_or(false) {
                apply_loaded(&state, &loaded, &actor, "desk:reload_upgrade").await
            } else {
                Vec::new()
            };
            Json(json!({ "loaded": loaded, "applied": applied })).into_response()
        }
        Err(response) => response,
    }
}

async fn upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UploadBody>,
) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let actor = Actor::from_headers(state.databases(), &headers).await;
    let filename = body.filename.trim();
    if filename.is_empty() {
        return failure(StatusCode::BAD_REQUEST, "filename is required");
    }
    if !filename.to_ascii_lowercase().ends_with(".zip") {
        return failure(StatusCode::BAD_REQUEST, "upload a .zip file");
    }
    let raw = body
        .content_base64
        .split(',')
        .next_back()
        .unwrap_or(body.content_base64.as_str())
        .trim();
    let bytes = match base64::engine::general_purpose::STANDARD.decode(raw) {
        Ok(bytes) => bytes,
        Err(_) => {
            return failure(StatusCode::BAD_REQUEST, "the file data is not valid base64");
        }
    };
    if bytes.len() > MAX_ZIP_BYTES {
        return failure(
            StatusCode::BAD_REQUEST,
            &format!("zip is larger than {} MB", MAX_ZIP_BYTES / (1024 * 1024)),
        );
    }

    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let layout = AppDir::new(&state.config.app_dir);
    let dest = match layout.ensure_plugin_upload(&stamp).await {
        Ok(path) => path,
        Err(error) => {
            log::error!("catalog upload staging: {error}");
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not stage the upload",
            );
        }
    };

    let package_root = match tokio::task::spawn_blocking({
        let dest = dest.clone();
        move || load::unpack_plugin_zip(&bytes, &dest)
    })
    .await
    {
        Ok(Ok(root)) => root,
        Ok(Err(error)) => {
            log::warn!("catalog upload unpack: {error}");
            let _ = tokio::fs::remove_dir_all(&dest).await;
            return failure(StatusCode::BAD_REQUEST, &error.to_string());
        }
        Err(error) => {
            log::error!("catalog upload unpack task: {error}");
            let _ = tokio::fs::remove_dir_all(&dest).await;
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not unpack the zip",
            );
        }
    };

    let entries = vec![package_root];
    match run_catalog_load(&state, &entries).await {
        Ok(loaded) => {
            let created = loaded.iter().filter(|row| row.created).count();
            log::info!(
                "catalog upload `{}`: {} package(s), {} new revision(s) under {}",
                filename,
                loaded.len(),
                created,
                dest.display()
            );
            log_loaded(&state, &actor, "desk:upload", &loaded).await;
            // An upload only fills the catalog; organizations are moved by Reload & upgrade.
            let applied: Vec<Applied> = Vec::new();
            Json(json!({
                "loaded": loaded,
                "applied": applied,
                "staged": dest.display().to_string(),
            }))
            .into_response()
        }
        Err(response) => response,
    }
}
