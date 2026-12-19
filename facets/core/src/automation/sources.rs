//! `automation::sources`: what a person may build an automation on, so an editor offers nothing they
//! could not have saved.

use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::data_model::{FieldDef, FieldType, ModelDef, Operation};
use crate::kernel::PluginHostContext;
use crate::kernel::host::guard;
use crate::plugin_manager::api::declared_for_user;
use crate::plugin_manager::installed;
use crate::plugin_manager::runtime::Declared;
use crate::state::AppState;

fn fail(error: impl ToString) -> String {
    error.to_string()
}

/// How long a person's list is kept: a role or company they gain or lose shows after this at most.
const PERSON_TTL: Duration = Duration::from_secs(60);
/// What a plugin version declares does not change; this only lets go of versions no longer used.
const DETAILS_TTL: Duration = Duration::from_secs(3600);

/// Every model of an installed plugin that `user` reads something of: `{ plugin, model, label, scoped, shared,
/// can_change }`. `{ plugins }` asks about those plugins only. `{ model: "plugin.model" }` asks about that one model,
/// with what may be named in it (`fields`, `roles`, `actions`).
pub(super) async fn sources(state: &AppState, org_db: &str, user: &str, payload: &Value) -> Result<Value, String> {
    let wanted = payload.get("model").and_then(Value::as_str).and_then(|name| name.split_once('.'));
    let only = payload.get("plugins").and_then(Value::as_array);
    // The short list is asked for on every step of the editor: kept a little while for each person.
    let kept = format!("automation.sources:{user}:{}", only.map(|names| Value::Array(names.clone())).unwrap_or_default());
    if wanted.is_none()
        && let Ok(Some(found)) = state.cache.kernel_org_get(org_db, &kept)
        && let Ok(value) = serde_json::from_slice(found.as_slice())
    {
        return Ok(value);
    }
    let asked = |plugin: &str| match wanted {
        Some((name, _)) => name == plugin,
        None => only.is_none_or(|names| names.iter().any(|name| name.as_str() == Some(plugin))),
    };
    let db = state.org(org_db).await.map_err(fail)?;
    let roles = crate::roles::roles_of(&db, user).await.map_err(fail)?;
    let admin = roles.iter().any(|role| role == "org_admin");
    let rows = installed::list_cached(&state.cache, org_db, &db).await.map_err(fail)?;
    let rule_cache = aether_core_base::access::RuleCache::default();
    let mut sources = Vec::new();
    for row in rows.iter().filter(|row| row.is_enabled && asked(&row.plugin_name)) {
        // A plugin that refuses this person offers them nothing.
        let Ok((declared, person)) =
            declared_for_user(state, org_db, user, &row.plugin_name, &row.version, "automation:sources", "automation-sources", &rule_cache)
                .await
        else {
            continue;
        };
        let details = details(state, org_db, &rows, row, &declared, &person).await?;
        for model in &declared.models {
            if wanted.is_some_and(|(_, name)| name != model.name) {
                continue;
            }
            let Some(grant) = person.models.get(&model.name) else {
                continue;
            };
            // The list only needs whether they read some; the model asked about gets the full check.
            let readable = if wanted.is_some() {
                guard::scope(&person, grant, Operation::Read, "s").await.map(|scope| scope.is_some())
            } else {
                guard::reads_some(&person, grant).await
            };
            let (Ok(true), Some(schema)) = (readable, &grant.schema) else {
                continue;
            };
            // Without a company to work in, only an administrator can save one (for every company).
            if let Some(spec) = &schema.scope
                && !admin
                && guard::current_scope(&person, spec).await.map_err(fail)?.is_none()
            {
                continue;
            }
            let described = &details["models"][&model.name];
            let mut source = json!({
                "plugin": row.plugin_name,
                "model": model.name,
                "label": described["label"],
                "scoped": schema.scope.is_some(),
                "shared": schema.shared,
                "can_change": !schema.shared && person.granted_capabilities.contains("db::mutate"),
            });
            if wanted.is_some() {
                let hidden = crate::kernel::host::automation::hidden_fields(&person, &model.name).await.map_err(fail)?;
                let fields: Vec<&Value> = described["fields"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|field| field["name"].as_str().is_none_or(|name| !hidden.contains(name)))
                    .collect();
                source["fields"] = json!(fields);
                source["roles"] = details["roles"].clone();
                source["actions"] = details["actions"].clone();
            }
            sources.push(source);
        }
    }
    let answer = json!({ "admin": admin, "sources": sources });
    if wanted.is_none() {
        let _ = state.cache.kernel_org_set(org_db, &kept, serde_json::to_vec(&answer).map_err(fail)?, Some(PERSON_TTL));
    }
    Ok(answer)
}

/// What a plugin offers whoever asks, in the server's words: `{ models: { name: { label, fields } }, roles, actions }`.
/// Kept per version of it and of the plugins it depends on (whose actions it offers).
async fn details(
    state: &AppState,
    org_db: &str,
    rows: &[crate::cache::InstalledPluginWarm],
    row: &crate::cache::InstalledPluginWarm,
    declared: &Declared,
    person: &PluginHostContext,
) -> Result<Value, String> {
    let mut key = format!("automation.details:{}@{}", row.plugin_name, row.version);
    let offering: Vec<&crate::cache::InstalledPluginWarm> = std::iter::once(&row.plugin_name)
        .chain(&declared.manifest.plugin.dependencies)
        .filter_map(|plugin| rows.iter().find(|found| found.is_enabled && &found.plugin_name == plugin))
        .collect();
    for found in offering.iter().skip(1) {
        key.push_str(&format!("|{}@{}", found.plugin_name, found.version));
    }
    if let Ok(Some(found)) = state.cache.kernel_org_get(org_db, &key)
        && let Ok(value) = serde_json::from_slice(found.as_slice())
    {
        return Ok(value);
    }
    let core = state.core().await.map_err(fail)?;
    let mut actions = Vec::new();
    for found in offering {
        let mut response = core
            .query("SELECT VALUE automation_actions FROM plugins WHERE name = $name AND version = $version LIMIT 1;")
            .bind(("name", found.plugin_name.clone()))
            .bind(("version", found.version.clone()))
            .await
            .and_then(|response| response.check())
            .map_err(fail)?;
        let stored: Vec<Option<Vec<Value>>> = response.take(0).map_err(fail)?;
        for action in stored.into_iter().flatten().flatten() {
            let name = format!("{}.{}", action["plugin"].as_str().unwrap_or(""), action["name"].as_str().unwrap_or(""));
            actions.push(json!({ "name": name, "label": action["name"], "input": action["input"] }));
        }
    }
    let roles: Vec<Value> = declared
        .manifest
        .roles
        .iter()
        .map(|role| json!({ "name": role.name, "label": role.label.as_ref().unwrap_or(&role.name) }))
        .collect();
    let models: Map<String, Value> = declared
        .models
        .iter()
        .map(|model| {
            let schema = declared.schemas.get(&model.name);
            let fields: Vec<Value> = schema
                .map(|schema| schema.fields().filter(|field| !field.deprecated).map(describe).collect())
                .unwrap_or_default();
            (model.name.clone(), json!({ "label": label(model), "fields": fields }))
        })
        .collect();
    let mut details = json!({ "models": models, "roles": roles, "actions": actions });
    translate(person, &row.plugin_name, &mut details).await;
    let _ = state.cache.kernel_org_set(org_db, &key, serde_json::to_vec(&details).map_err(fail)?, Some(DETAILS_TTL));
    Ok(details)
}

/// Every `"label": "%key%"` in `value`, in the plugin's own words.
// shortcut: the server's language, not the reader's; take their locale when the kernel passes one along.
async fn translate(person: &PluginHostContext, plugin: &str, value: &mut Value) {
    let mut queue = vec![value];
    while let Some(value) = queue.pop() {
        match value {
            Value::Array(items) => queue.extend(items),
            Value::Object(map) => {
                for (name, value) in map {
                    let key = value.as_str().and_then(|text| text.strip_prefix('%')?.strip_suffix('%'));
                    match (name.as_str(), key, &person.caller) {
                        ("label", Some(key), Some(caller)) => {
                            let found = caller.translate(plugin, key, &Map::new(), None).await;
                            *value = Value::String(found.unwrap_or_else(|| key.to_string()));
                        }
                        _ => queue.push(value),
                    }
                }
            }
            _ => {}
        }
    }
}

fn label(model: &ModelDef) -> &str {
    model.label.as_deref().unwrap_or(&model.name)
}

fn describe(field: &FieldDef) -> Value {
    // What a `set` can put a value in: not rows, pictures or whatever the kernel calculates.
    let settable = !matches!(
        field.kind,
        FieldType::Many2many | FieldType::Child | FieldType::Json | FieldType::Image | FieldType::File
    ) && field.compute.is_none()
        && field.related.is_none()
        && field.sequence.is_none()
        && !field.multiple;
    let options: Vec<Value> = field
        .options
        .iter()
        .map(|option| json!({ "value": option.value, "label": option.label.as_ref().unwrap_or(&option.value) }))
        .collect();
    json!({
        "name": field.name,
        "label": field.label.as_ref().unwrap_or(&field.name),
        "type": field.kind,
        "options": options,
        "settable": settable,
    })
}
