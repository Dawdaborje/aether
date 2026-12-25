//! `POST /api/ui/records/titles`: the display names of records, for showing a link as a name
//! instead of an id (a list cell, a group heading, a picker).
//!
//! The name of a record is the model's `title_field`, set in its `models/<name>.json` like
//! Django's `__str__`. A plugin does not need to ship a lookup function
//! for it.
//!
//! The caller must be a logged-in member. A model whose `rules/` limit who may read it only
//! gives its titles to people the rules let read without a record condition (everyone, or a role
//! they hold); otherwise nothing is returned and the page keeps showing the id.

use std::collections::HashMap;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use surrealdb::types::{RecordId, SurrealValue};

use aether_core::access::{audit::Actor, identity::identify};
use aether_core::data_model::definition::{IndexKind, ModelDef, fill_template, template_fields};
use aether_core::data_model::query::index_words;
use aether_core::data_model::rules::{Operation, RuleSet};
use aether_core::plugin_manager::models::plugin_def::PluginManifest;
use aether_core::plugin_manager::{installed, revisions, surface};
use aether_core::state::AppState;
use std::net::SocketAddr;

const MAX_IDS: usize = 500;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/records/titles", post(titles))
        .route("/api/ui/records/options", post(options))
}

#[derive(Debug, Deserialize)]
struct TitlesBody {
    /// The plugin of the page asking: where an unqualified `target` is looked for.
    plugin: String,
    /// The model, as a link field names it: `department` or `hr.department`.
    target: String,
    ids: Vec<String>,
}

#[derive(Debug, Serialize)]
struct TitlesAnswer {
    titles: HashMap<String, String>,
}

fn refuse(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn empty() -> Response {
    Json(TitlesAnswer {
        titles: HashMap::new(),
    })
    .into_response()
}

/// A model this person may read titles of: where its records are, and how a title is made.
struct Readable {
    org: aether_core::state::Db,
    table: String,
    /// `(field name, column id)` of every field a title uses.
    columns: Vec<(String, String)>,
    template: Option<String>,
    /// The column searched for options, from `title_field` (or the template's first field).
    search_column: String,
    /// Whether that column has a `fulltext_partial` index, which finds and ranks by the beginnings of words.
    partial: bool,
}

impl Readable {
    /// The SELECT list: each used column under its field name.
    fn select(&self) -> String {
        self.columns
            .iter()
            .map(|(name, column)| format!("{column} AS `{name}`"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn title_of(&self, row: &Value) -> Option<String> {
        let text = |name: &str| match row.get(name) {
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Null) | None => None,
            Some(other) => Some(other.to_string()),
        };
        let title = match &self.template {
            Some(template) => fill_template(template, text),
            None => self.columns.first().and_then(|(name, _)| text(name))?,
        };
        (!title.trim().is_empty()).then_some(title)
    }
}

/// The scope (`<plugin>.<scope>`) the plugin keeps `model`'s records in, from its `plugin.toml` `[data]`.
async fn data_scope(
    layout: &aether_core::app_dir::AppDir,
    plugin: &str,
    revision: Option<&str>,
    version: &str,
    model: &str,
) -> Option<String> {
    let index = revisions::read_index(layout, plugin, revision.unwrap_or(version))
        .await
        .ok()??;
    let entry = index.files.get("plugin.toml")?;
    let path = layout
        .root()
        .join(revisions::relative_path(plugin, entry, "plugin.toml"));
    let text = tokio::fs::read_to_string(path).await.ok()?;
    PluginManifest::parse(&text).ok()?.data_scope(model)
}

/// The key of the scope `spec` (`<plugin>.<scope>`) the person works in now, as the plugin that provides it answers.
/// `None` when it names none.
async fn current_scope(
    state: &AppState,
    identity: &aether_core::access::identity::Identity,
    user_id: &str,
    spec: &str,
) -> Result<Option<String>, String> {
    let (plugin, name) = spec
        .split_once('.')
        .ok_or_else(|| format!("`{spec}` is not `<plugin>.<scope>`"))?;
    let answer = aether_core::plugin_manager::api::run_user_call(
        state,
        &identity.org_db,
        user_id,
        plugin,
        &format!("rule_scope_{name}_current"),
        json!({}),
        &identity.audit.request_id,
    )
    .await
    .map_err(|error| format!("{error:?}"))?;
    Ok(answer.as_str().filter(|key| !key.is_empty()).map(str::to_string))
}

/// Find `target` for a caller and check they may read titles of it. `Ok(None)`: not available
/// (unknown, not installed, or limited by rules): the page keeps showing the id.
async fn readable(
    state: &AppState,
    identity: &aether_core::access::identity::Identity,
    user_id: &str,
    plugin_of_page: &str,
    target: &str,
) -> Result<Option<Readable>, String> {
    let (plugin, model_name) = match target.split_once('.') {
        Some((plugin, model)) => (plugin.to_string(), model.to_string()),
        None => (plugin_of_page.to_string(), target.to_string()),
    };
    let org = state
        .org(&identity.org_db)
        .await
        .map_err(|e| e.to_string())?;
    let rows = installed::list_cached(&state.cache, &identity.org_db, &org)
        .await
        .map_err(|e| e.to_string())?;
    let Some(version) = rows
        .iter()
        .find(|row| row.is_enabled && row.plugin_name == plugin)
        .map(|row| row.version.clone())
    else {
        return Ok(None);
    };
    let core = state.core().await.map_err(|e| e.to_string())?;
    let models = surface::models_cached(&state.cache, &core, &plugin, &version)
        .await
        .map_err(|e| e.to_string())?;
    let Some(definition) = models
        .into_iter()
        .find(|(name, _)| *name == model_name)
        .map(|(_, definition)| definition)
    else {
        return Ok(None);
    };
    let Ok(model) = serde_json::from_value::<ModelDef>(definition) else {
        return Ok(None);
    };
    let Some(table) = model.model_id.clone() else {
        return Ok(None);
    };
    let column_of = |name: &str| {
        model
            .fields
            .iter()
            .find(|field| field.name == name)
            .and_then(|field| field.id.clone())
    };
    let used: Vec<String> = match (&model.title_template, &model.title_field) {
        (Some(template), _) => template_fields(template),
        (None, Some(title)) => vec![title.clone()],
        (None, None) => return Ok(None),
    };
    let mut columns = Vec::new();
    for name in used {
        let Some(column) = column_of(&name) else {
            return Ok(None);
        };
        columns.push((name, column));
    }
    let search_name = model
        .title_field
        .clone()
        .or_else(|| columns.first().map(|(name, _)| name.clone()));
    let Some(search_column) = search_name.as_deref().and_then(column_of) else {
        return Ok(None);
    };
    let partial = model
        .fields
        .iter()
        .any(|field| Some(&field.name) == search_name.as_ref() && field.index == Some(IndexKind::FulltextPartial));

    let roles =
        aether_core::plugin_manager::api::effective_roles(state, &identity.org_db, &org, user_id)
            .await
            .map_err(|e| e.to_string())?;
    let layout = aether_core::app_dir::AppDir::new(&state.config.app_dir);
    let revision = surface_revision(&core, &plugin, &version).await;
    if !may_read_titles(
        &layout,
        &plugin,
        revision.as_deref(),
        &version,
        &model_name,
        &roles,
    )
    .await
    {
        return Ok(None);
    }
    // A model kept per company is read in the database of the company the person works in; with none, show nothing.
    let org = match data_scope(&layout, &plugin, revision.as_deref(), &version, &model_name).await {
        None => org,
        Some(spec) => match current_scope(state, identity, user_id, &spec).await {
            Ok(Some(key)) => state.databases().company(&identity.org_db, &key).await.map_err(|e| e.to_string())?,
            Ok(None) => return Ok(None),
            Err(error) => {
                log::warn!("record titles of `{target}`: scope `{spec}`: {error}");
                return Ok(None);
            }
        },
    };
    Ok(Some(Readable {
        org,
        table,
        columns,
        template: model.title_template.clone(),
        search_column,
        partial,
    }))
}

async fn caller(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<(aether_core::access::identity::Identity, String), Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = match identify(state, headers, peer_ip, uri).await {
        Ok(identity) => identity,
        Err(error) => {
            let (status, message) = error.http();
            return Err(refuse(status, message));
        }
    };
    match &identity.actor {
        Actor::User(user_id) => {
            let user_id = user_id.clone();
            Ok((identity, user_id))
        }
        _ => Err(refuse(StatusCode::UNAUTHORIZED, "not authenticated")),
    }
}

async fn titles(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<TitlesBody>,
) -> Response {
    let (identity, user_id) = match caller(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let wanted: Vec<RecordId> = body
        .ids
        .iter()
        .take(MAX_IDS)
        .filter_map(|id| id.split_once(':'))
        .map(|(table, key)| RecordId::new(table, key.to_string()))
        .collect();
    if wanted.is_empty() {
        return empty();
    }
    let result: Result<Option<HashMap<String, String>>, String> = async {
        let Some(model) = readable(&state, &identity, &user_id, &body.plugin, &body.target).await?
        else {
            return Ok(None);
        };
        // `table` and the columns come from the stored model definition, never from the request.
        let sql = format!(
            "SELECT <string> id AS id, {} FROM {} WHERE id IN $ids;",
            model.select(),
            model.table
        );
        let query = model.org.query(sql).bind(("ids", wanted));
        let mut response = query
            .await
            .and_then(|r| r.check())
            .map_err(|e| e.to_string())?;
        let rows: Vec<Value> = response.take(0).map_err(|e| e.to_string())?;
        let mut out = HashMap::new();
        for row in rows {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            if let Some(title) = model.title_of(&row) {
                // Ids with unusual characters come back wrapped in angle brackets.
                out.insert(id.replace(['⟨', '⟩'], ""), title);
            }
        }
        Ok(Some(out))
    }
    .await;

    match result {
        Ok(Some(titles)) => Json(TitlesAnswer { titles }).into_response(),
        Ok(None) => empty(),
        Err(error) => {
            log::warn!("record titles for `{}`: {error}", body.target);
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not read the titles",
            )
        }
    }
}

#[derive(Debug, Deserialize)]
struct OptionsBody {
    plugin: String,
    target: String,
    /// What the person typed; blank lists the first records.
    #[serde(default)]
    q: String,
    #[serde(default)]
    limit: Option<usize>,
}

/// `POST /api/ui/records/options`: records of a model by title, for a link picker that was given
/// no `source` function: `{ options: [{ id, title }] }`.
async fn options(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<OptionsBody>,
) -> Response {
    let (identity, user_id) = match caller(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let limit = body.limit.unwrap_or(50).clamp(1, 200);
    let result: Result<Vec<Value>, String> = async {
        let Some(model) = readable(&state, &identity, &user_id, &body.plugin, &body.target).await?
        else {
            return Ok(Vec::new());
        };
        let column = &model.search_column;
        let needle = body.q.trim().to_lowercase();
        let words = index_words(&needle);
        let (score, filter, order, bound) = if needle.is_empty() {
            ("", String::new(), column.clone(), None)
        } else if model.partial && !words.is_empty() {
            (", search::score(1) AS _score", format!("WHERE {column} @1@ $q"), format!("_score DESC, {column}"), Some(words))
        } else {
            ("", format!("WHERE string::lowercase(<string> {column}) CONTAINS $q"), column.clone(), Some(needle))
        };
        let sql = format!(
            "SELECT <string> id AS id, {}{score} FROM {} {filter} ORDER BY {order} LIMIT {limit};",
            model.select(),
            model.table,
        );
        let mut query = model.org.query(sql);
        if let Some(bound) = bound {
            query = query.bind(("q", bound));
        }
        let mut response = query
            .await
            .and_then(|r| r.check())
            .map_err(|e| e.to_string())?;
        let rows: Vec<Value> = response.take(0).map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let id = row.get("id")?.as_str()?.replace(['⟨', '⟩'], "");
                let title = model.title_of(&row)?;
                Some(json!({ "id": id, "title": title }))
            })
            .collect())
    }
    .await;
    match result {
        Ok(options) => Json(json!({ "options": options })).into_response(),
        Err(error) => {
            log::warn!("record options for `{}`: {error}", body.target);
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not read the records",
            )
        }
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
struct RevisionRow {
    revision: Option<String>,
}

async fn surface_revision(
    core: &surrealdb::Surreal<surrealdb::engine::any::Any>,
    plugin: &str,
    version: &str,
) -> Option<String> {
    let mut response = core
        .query("SELECT revision FROM plugins WHERE name = $name AND version = $version LIMIT 1;")
        .bind(("name", plugin.to_string()))
        .bind(("version", version.to_string()))
        .await
        .ok()?;
    let rows: Vec<RevisionRow> = response.take(0).ok()?;
    rows.into_iter().next()?.revision
}

/// Whether `roles` may read this model's records without a record-level condition, according to
/// the plugin's rule files. No rules, or no rule on reading, means open.
async fn may_read_titles(
    layout: &aether_core::app_dir::AppDir,
    plugin: &str,
    revision: Option<&str>,
    version: &str,
    model: &str,
    roles: &[String],
) -> bool {
    let folder = revision.unwrap_or(version);
    let Ok(Some(index)) = revisions::read_index(layout, plugin, folder).await else {
        return true;
    };
    for (logical, entry) in &index.files {
        if !(logical.starts_with("rules/") && logical.ends_with(".json")) {
            continue;
        }
        let path = layout
            .root()
            .join(revisions::relative_path(plugin, entry, logical));
        let Ok(text) = tokio::fs::read_to_string(&path).await else {
            continue;
        };
        let Ok(set) = RuleSet::parse(&text) else {
            continue;
        };
        if set.model != model {
            continue;
        }
        let reads: Vec<_> = set
            .access
            .iter()
            .filter(|rule| rule.operations.contains(&Operation::Read))
            .collect();
        if reads.is_empty() {
            return true;
        }
        return reads.iter().any(|rule| {
            rule.when.is_none()
                && (rule.roles.is_empty()
                    || rule.roles.iter().any(|role| {
                        let full = aether_core::data_model::rules::qualify(plugin, role);
                        roles
                            .iter()
                            .any(|held| *held == full)
                    }))
        });
    }
    true
}
