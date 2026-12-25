//! The model editor.
//!
//! * `GET  /api/ui/models`: every plugin's models, as they are in its newest version.
//! * `POST /api/ui/models/{plugin}/plan`: what saving an edit would do to organizations.
//! * `PUT  /api/ui/models/{plugin}`: save an edit.
//! * `GET  /api/ui/schema`: the core and organization databases: their migrations and tables.
//!
//! A save makes a new version of the plugin (see `plugin_manager::model_edit`) and, unless
//! `write_file` is off, also writes the model into the plugin's JSON file in the folder it was
//! loaded from, so the source stays the same as what the database holds. With `write_file` off
//! the change lives only in the database, and the file is left alone. `apply_to` names the
//! organizations to move to the new version right away; the rest keep the version they have.
//!
//! All for super users, except `GET /api/ui/schema`: a developer gets their own organization's database there.

use std::path::{Path, PathBuf};

use axum::{
    Json, Router,
    extract::{Path as UrlPath, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use surrealdb::types::SurrealValue;

use aether_core::app_dir::AppDir;
use aether_core::application::settings_api::{require_org_developer, require_superuser};
use aether_core::data_model::{
    ModelDef,
    apply::{self, Op},
    sync_ids,
};
use aether_core::plugin_manager::catalog::{PluginSpec, upgrade_plugins};
use aether_core::plugin_manager::company_models::plan_for_organization;
use aether_core::plugin_manager::model_edit::{
    EditError, merge_models, models_of_version, publish_models, validate_all,
};
use aether_core::state::{AppState, Databases};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/models", get(list_models))
        .route("/api/ui/schema", get(schema))
        .route("/api/ui/models/{plugin}/plan", post(plan_edit))
        .route("/api/ui/models/{plugin}", axum::routing::put(save_edit))
}

fn failure(status: StatusCode, message: impl AsRef<str>) -> Response {
    (status, Json(json!({ "error": message.as_ref() }))).into_response()
}

fn database_error(context: &str, error: impl std::fmt::Display) -> Response {
    log::error!("models {context}: {error}");
    failure(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

fn edit_failure(error: EditError) -> Response {
    match &error {
        EditError::PluginNotFound(_) | EditError::VersionNotFound { .. } => {
            failure(StatusCode::NOT_FOUND, error.to_string())
        }
        EditError::Invalid(_) | EditError::Models(_) => {
            failure(StatusCode::BAD_REQUEST, error.to_string())
        }
        EditError::FilesMissing(_) => failure(StatusCode::CONFLICT, error.to_string()),
        other => database_error("edit", other),
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
struct PluginRow {
    name: String,
    label: String,
    version: String,
    source_path: Option<String>,
}

/// Each active plugin at its newest version.
async fn latest_plugins(state: &Databases) -> Result<Vec<PluginRow>, surrealdb::Error> {
    let core = state.platform().await?;
    let mut response = core
        .query("SELECT name, label, version, source_path, date_created FROM plugins WHERE is_active = true ORDER BY date_created DESC;")
        .await?
        .check()?;
    let rows: Vec<PluginRow> = response.take(0)?;
    let mut seen = std::collections::BTreeSet::new();
    Ok(rows
        .into_iter()
        .filter(|row| seen.insert(row.name.clone()))
        .collect())
}

/// The folder the plugin was loaded from, when it is still there.
async fn source_folder(source_path: Option<&str>) -> Option<PathBuf> {
    let path = PathBuf::from(source_path?);
    tokio::fs::metadata(path.join("plugin.toml"))
        .await
        .ok()
        .map(|_| path)
}

async fn list_models(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err((status, body)) = require_superuser(&state, &headers).await {
        return (status, body).into_response();
    }
    let plugins = match latest_plugins(state.databases()).await {
        Ok(plugins) => plugins,
        Err(error) => return database_error("listing", error),
    };
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database_error("core", error),
    };
    // Studio lists catalog plugins (not only org installs); load their i18n for labels.
    let catalog_pairs: Vec<(String, String)> = plugins
        .iter()
        .map(|plugin| (plugin.name.clone(), plugin.version.clone()))
        .collect();
    let translator =
        match aether_core::plugin_manager::i18n::translator_for(&core, &catalog_pairs).await {
            Ok(translator) => Some(translator),
            Err(error) => {
                log::warn!("models: i18n catalogs: {error}");
                None
            }
        };
    let chain = studio_locale_chain(&state.config, &headers);

    let mut out = Vec::new();
    for plugin in plugins {
        let models = match models_of_version(&core, &plugin.name, &plugin.version).await {
            Ok(models) => models,
            Err(error) => return edit_failure(error),
        };
        // Keep raw `%key%` labels for the editor; add `display_label` for the list.
        let models = models
            .into_iter()
            .map(|model| {
                let display_label = display_label(
                    model.label.as_deref(),
                    &model.name,
                    &plugin.name,
                    translator.as_ref(),
                    &chain,
                );
                let mut value = serde_json::to_value(&model).unwrap_or(json!({}));
                if let Some(object) = value.as_object_mut() {
                    object.insert("display_label".into(), json!(display_label));
                }
                value
            })
            .collect::<Vec<_>>();
        out.push(json!({
            "name": plugin.name,
            "label": plugin.label,
            "version": plugin.version,
            "models": models,
            "file_available": source_folder(plugin.source_path.as_deref()).await.is_some(),
        }));
    }
    Json(json!({ "plugins": out })).into_response()
}

fn studio_locale_chain(
    config: &aether_core::config_manager::models::AetherConfig,
    headers: &HeaderMap,
) -> Vec<String> {
    let accepted = headers
        .get(axum::http::header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
        .map(aether_localization::parse_accept_language)
        .unwrap_or_default();
    let server = config.i18n.default_locale.as_str();
    let mut sources: Vec<Option<&str>> = accepted
        .iter()
        .map(|locale| Some(locale.as_str()))
        .collect();
    sources.push(Some(server));
    sources.push(Some("en"));
    aether_localization::fallback_chain(&sources)
}

/// Resolve `%key%` for list display; fall back to a readable name so the sidebar never shows raw keys.
fn display_label(
    label: Option<&str>,
    name: &str,
    plugin: &str,
    translator: Option<&aether_localization::Translator>,
    chain: &[String],
) -> String {
    let raw = label
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(name);
    let key = raw
        .strip_prefix('%')
        .and_then(|rest| rest.strip_suffix('%'))
        .filter(|key| {
            !key.is_empty()
                && key.len() <= 200
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
        });
    if let (Some(key), Some(translator)) = (key, translator) {
        if let Some(text) = translator.translate(plugin, key, &serde_json::Map::new(), chain) {
            return text;
        }
        return humanize_key(key);
    }
    if let Some(key) = key {
        return humanize_key(key);
    }
    raw.to_string()
}

fn humanize_key(key: &str) -> String {
    let base = key.rsplit('.').next().unwrap_or(key);
    base.split(['_', '-', ' '])
        .filter(|part| !part.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Deserialize)]
struct PlanBody {
    model: ModelDef,
    /// The version to edit; the newest when left out.
    version: Option<String>,
    #[serde(default)]
    organizations: Vec<String>,
}

fn describe(op: &Op) -> Value {
    match op {
        Op::CreateTable { .. } => json!({ "kind": "create_table" }),
        Op::DefineField {
            comment,
            surql_type,
            ..
        } => json!({ "kind": "define_field", "field": comment, "type": surql_type }),
        Op::DefineIndex { field, unique, .. } => {
            json!({ "kind": "define_index", "field": field, "unique": unique })
        }
        Op::DefineCount { .. } => json!({ "kind": "define_count" }),
        Op::RemoveIndex { field, .. } => json!({ "kind": "remove_index", "field": field }),
        Op::DefineEdge { edge, .. } => json!({ "kind": "define_edge", "edge": edge }),
        Op::RebuildEdges { edge, .. } => json!({ "kind": "rebuild_edges", "edge": edge }),
        Op::DefineCompositeIndex {
            index,
            fields,
            unique,
            ..
        } => {
            json!({ "kind": "define_composite_index", "index": index, "fields": fields, "unique": unique })
        }
        Op::RemoveCompositeIndex { index, .. } => {
            json!({ "kind": "remove_composite_index", "index": index })
        }
        Op::Backfill { field, .. } => json!({ "kind": "backfill", "field": field }),
    }
}

async fn plan_edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    UrlPath(plugin): UrlPath<String>,
    Json(body): Json<PlanBody>,
) -> Response {
    if let Err((status, response)) = require_superuser(&state, &headers).await {
        return (status, response).into_response();
    }
    let mut model = body.model;
    sync_ids(&mut model);
    let (merged, base) = match merged_models(&state, &plugin, body.version.as_deref(), &model).await
    {
        Ok(found) => found,
        Err(response) => return response,
    };

    // What it would do in each organization.
    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database_error("core", error),
    };
    let mut results = Vec::new();
    for organization in body.organizations {
        let plans = match plan_for_organization(state.databases(), &core, &organization, &plugin, &base, &merged).await {
            Ok(plans) => plans,
            Err(error) => return database_error("plan", error),
        };
        // The model is in the organization's database or, when kept per company, in each company's: changes are the
        // same in every company, and a blocker in any of them blocks.
        let mut changes = Vec::new();
        let (mut blockers, mut notes) = (Vec::new(), Vec::new());
        for (place, plans) in &plans {
            let Some((plan, _)) = plans.iter().find(|(plan, _)| plan.model == model.name) else { continue };
            if changes.is_empty() {
                changes = plan.ops.iter().map(describe).collect::<Vec<_>>();
            }
            let tag = |text: &String| if place == &organization { text.clone() } else { format!("{place}: {text}") };
            blockers.extend(plan.blockers.iter().map(tag));
            notes.extend(plan.notes.iter().map(tag));
        }
        results.push(json!({ "organization": organization, "changes": changes, "blockers": blockers, "notes": notes }));
    }
    Json(json!({ "model": model, "based_on": base, "organizations": results })).into_response()
}

/// The plugin's models with `model` merged in, checked; and the version they are based on.
async fn merged_models(
    state: &AppState,
    plugin: &str,
    version: Option<&str>,
    model: &ModelDef,
) -> Result<(Vec<ModelDef>, String), Response> {
    let plugins = latest_plugins(state.databases())
        .await
        .map_err(|error| database_error("plugins", error))?;
    let base = match version {
        Some(version) => version.to_string(),
        None => plugins
            .iter()
            .find(|row| row.name == plugin)
            .map(|row| row.version.clone())
            .ok_or_else(|| {
                failure(
                    StatusCode::NOT_FOUND,
                    format!("plugin `{plugin}` is not in the catalog"),
                )
            })?,
    };
    let core = state
        .core()
        .await
        .map_err(|error| database_error("core", error))?;
    let existing = models_of_version(&core, plugin, &base)
        .await
        .map_err(edit_failure)?;
    let merged = merge_models(&existing, std::slice::from_ref(model)).map_err(edit_failure)?;
    validate_all(&merged).map_err(edit_failure)?;
    Ok((merged, base))
}

#[derive(Debug, Deserialize)]
struct SaveBody {
    model: ModelDef,
    version: Option<String>,
    /// Also write the model into the plugin's JSON file. On unless turned off.
    #[serde(default = "yes")]
    write_file: bool,
    /// Organizations to move to the new version now.
    #[serde(default)]
    apply_to: Vec<String>,
}

fn yes() -> bool {
    true
}

async fn save_edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    UrlPath(plugin): UrlPath<String>,
    Json(body): Json<SaveBody>,
) -> Response {
    if let Err((status, response)) = require_superuser(&state, &headers).await {
        return (status, response).into_response();
    }
    let mut model = body.model;
    sync_ids(&mut model);
    let (merged, base) = match merged_models(&state, &plugin, body.version.as_deref(), &model).await
    {
        Ok(found) => found,
        Err(response) => return response,
    };

    // The file first: asking for it when it cannot be written is a mistake to report, before
    // anything is saved.
    let folder = if body.write_file {
        let plugins = match latest_plugins(state.databases()).await {
            Ok(plugins) => plugins,
            Err(error) => return database_error("plugins", error),
        };
        let source = plugins
            .iter()
            .find(|row| row.name == plugin)
            .and_then(|row| row.source_path.clone());
        match source_folder(source.as_deref()).await {
            Some(folder) => Some(folder),
            None => {
                return (
                    StatusCode::CONFLICT,
                    Json(json!({
                        "error": "the plugin's source folder is not on this machine, so the model file cannot be written; save to the database only",
                        "file_available": false,
                    })),
                )
                    .into_response();
            }
        }
    } else {
        None
    };

    let core = match state.core().await {
        Ok(core) => core,
        Err(error) => return database_error("core", error),
    };
    // Organizations that would be blocked stop the save, before anything is changed.
    for organization in &body.apply_to {
        let planned = match plan_for_organization(state.databases(), &core, organization, &plugin, &base, &merged).await {
            Ok(planned) => planned,
            Err(error) => return database_error("plan", error),
        };
        for (place, plans) in &planned {
            if let Some((blocked, problems)) = apply::blockers(plans).into_iter().next() {
                return (
                    StatusCode::CONFLICT,
                    Json(json!({
                        "error": format!("`{blocked}` cannot be applied to `{place}`: {}", problems.join("; ")),
                        "organization": organization,
                        "blockers": problems,
                    })),
                )
                    .into_response();
            }
        }
    }

    let layout = AppDir::new(&state.config.app_dir);
    let published = match publish_models(
        &core,
        &layout,
        &plugin,
        Some(&base),
        std::slice::from_ref(&model),
    )
    .await
    {
        Ok(published) => published,
        Err(error) => return edit_failure(error),
    };
    aether_core::plugin_manager::surface::invalidate(&state.cache, &plugin, &published.version);
    log::info!(
        "model `{}` of plugin `{plugin}` saved as {}",
        model.name,
        published.version
    );

    let file = match &folder {
        Some(folder) => write_model_file(folder, &model).await,
        None => json!({ "written": false, "reason": "write_file is off" }),
    };

    // `upgrade_plugins` still switches the session itself; it moves onto `Databases` with the plugin manager.
    let mut applied = Vec::new();
    for organization in &body.apply_to {
        let spec = PluginSpec {
            name: plugin.clone(),
            version: Some(published.version.clone()),
        };
        let result = upgrade_plugins(
            state.databases(),
            organization,
            &[spec],
        )
        .await;
        applied.push(match result {
            Ok(report) => {
                crate::plugins_changed(&state, organization);
                for (name, from, to) in &report.upgraded {
                    crate::plugin_activity::record(
                        &state,
                        crate::plugin_activity::Entry {
                            kind: crate::plugin_activity::kind::UPGRADE,
                            plugin: name.clone(),
                            from_version: Some(from.clone()),
                            to_version: Some(to.clone()),
                            organization: Some(organization.clone()),
                            actor: crate::plugin_activity::Actor::from_headers(
                                state.databases(),
                                &headers,
                            )
                            .await,
                            source: "desk:model_edit".into(),
                            ok: true,
                            error: None,
                            detail: serde_json::Value::Null,
                        },
                    )
                    .await;
                }
                // Seeds are idempotent master data; an upgrade runs them like every other upgrade path.
                if let Err(error) = crate::plugin_commands::run_lifecycle(
                    &state,
                    organization,
                    std::slice::from_ref(&plugin),
                    crate::plugin_commands::LifecyclePhase::Upgrade,
                    "system:model-edit",
                )
                .await
                {
                    log::warn!("upgrade seeds of `{plugin}` in `{organization}` failed: {error}");
                }
                json!({ "organization": organization, "ok": true })
            }
            Err(error) => {
                log::warn!(
                    "upgrading `{organization}` to {} failed: {error}",
                    published.version
                );
                json!({ "organization": organization, "ok": false, "error": error.to_string() })
            }
        });
    }

    Json(json!({
        "version": published.version,
        "revision": published.revision,
        "from": published.from,
        "model": model,
        "file": file,
        "applied": applied,
        // A model the plugin has no grant on cannot be used by its code or pages yet.
        "note": "Plugin code and pages reach a model only through `access_models` in plugin.toml.",
    }))
    .into_response()
}

/// Write `models/<name>.json` in the plugin's source folder.
async fn write_model_file(folder: &Path, model: &ModelDef) -> Value {
    let directory = folder.join("models");
    let path = directory.join(format!("{}.json", model.name));
    let result = async {
        tokio::fs::create_dir_all(&directory).await?;
        let mut text = serde_json::to_string_pretty(model).map_err(std::io::Error::other)?;
        text.push('\n');
        tokio::fs::write(&path, text).await
    }
    .await;
    match result {
        Ok(()) => json!({ "written": true, "path": path.to_string_lossy() }),
        Err(error) => {
            log::warn!("could not write {}: {error}", path.display());
            json!({ "written": false, "reason": error.to_string() })
        }
    }
}

#[derive(Debug, Deserialize)]
struct SchemaQuery {
    /// Organization database name; the installation's own when left out.
    org: Option<String>,
}

/// The core and organization databases as they are: each migration shipped with this build
/// (applied, pending or changed) and the tables. Read-only. A developer of the organization gets
/// its database; the platform's is for super users.
async fn schema(State(state): State<AppState>, headers: HeaderMap, Query(query): Query<SchemaQuery>) -> Response {
    let org_db = query.org.unwrap_or_else(|| state.config.tenancy.single_org_db_name.clone());
    if let Err(refusal) = require_org_developer(state.databases(), &headers, &org_db).await {
        return refusal.into_response();
    }
    // Looking at a database that does not exist would create it.
    if let Err(error) = aether_core::org_admin::get_profile(state.databases(), &org_db).await {
        log::debug!("schema of `{org_db}`: {error}");
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "no such organization" }))).into_response();
    }
    let mut shown = vec![(
        "Organization",
        state.databases().org_namespace(&org_db),
        aether_core::databases::ORG_DATABASE.to_string(),
        aether_orm::MigrationSet::Org,
    )];
    if require_superuser(&state, &headers).await.is_ok() {
        shown.insert(
            0,
            (
                "Platform",
                state.databases().platform_namespace(),
                aether_core::databases::PLATFORM_DATABASE.to_string(),
                aether_orm::MigrationSet::Core,
            ),
        );
    }
    let mut databases = Vec::new();
    for (label, namespace, database, set) in shown {
        // `migration_report` moves its session between databases: a session of its own.
        let session = state.fresh_session();
        let migrations =
            match aether_orm::migration_report(&session, &namespace, &database, set).await {
                Ok(rows) => rows,
                Err(error) => return database_error("migrations", error),
            };
        let tables = match session.query("INFO FOR DB;").await.and_then(|r| r.check()) {
            Ok(mut response) => {
                let info: Option<Value> = response.take(0).unwrap_or_default();
                let mut names: Vec<String> = info
                    .as_ref()
                    .and_then(|info| info.get("tables"))
                    .and_then(Value::as_object)
                    .map(|tables| tables.keys().cloned().collect())
                    .unwrap_or_default();
                names.sort();
                names
            }
            Err(error) => return database_error("tables", error),
        };
        databases.push(json!({
            "label": label,
            "namespace": namespace,
            "database": database,
            "migrations": migrations,
            "tables": tables,
        }));
    }
    Json(json!({ "databases": databases })).into_response()
}