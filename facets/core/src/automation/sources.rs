//! `automation::sources`: what a person may build an automation on, so an editor offers nothing they
//! could not have saved.

use serde_json::{Map, Value, json};

use crate::data_model::{FieldDef, FieldType, ModelDef, Operation};
use crate::kernel::PluginHostContext;
use crate::kernel::host::guard;
use crate::plugin_manager::api::host_for_user;
use crate::plugin_manager::installed;
use crate::state::AppState;

fn fail(error: impl ToString) -> String {
    error.to_string()
}

/// Every model of an installed plugin that `user` reads something of, with what they may name in it.
// shortcut: one plugin context per plugin on each call, keep the answer if the editor gets slow.
pub(super) async fn sources(state: &AppState, org_db: &str, user: &str) -> Result<Value, String> {
    let db = state.org(org_db).await.map_err(fail)?;
    let core = state.core().await.map_err(fail)?;
    let roles = crate::roles::roles_of(&db, user).await.map_err(fail)?;
    let admin = roles.iter().any(|role| role == "org_admin");
    let rows = installed::list_cached(&state.cache, org_db, &db).await.map_err(fail)?;
    let mut sources = Vec::new();
    for row in rows.iter().filter(|row| row.is_enabled) {
        // A plugin that refuses this person offers them nothing.
        let Ok((loaded, person)) = host_for_user(state, org_db, user, &row.plugin_name, "automation:sources", "automation-sources").await
        else {
            continue;
        };
        let mut actions = Vec::new();
        for plugin in std::iter::once(&row.plugin_name).chain(&loaded.manifest.plugin.dependencies) {
            let Some(found) = rows.iter().find(|row| row.is_enabled && &row.plugin_name == plugin) else {
                continue;
            };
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
        let offered: Vec<Value> = loaded
            .manifest
            .roles
            .iter()
            .map(|role| json!({ "name": role.name, "label": role.label.as_ref().unwrap_or(&role.name) }))
            .collect();
        for model in &loaded.models {
            let Some(grant) = person.models.get(&model.name) else {
                continue;
            };
            let readable = guard::scope(&person, grant, Operation::Read, "s").await;
            let (Ok(Some(_)), Some(schema)) = (readable, &grant.schema) else {
                continue;
            };
            // Without a company to work in, only an administrator can save one (for every company).
            if let Some(spec) = &schema.scope
                && !admin
                && guard::current_scope(&person, spec).await.map_err(fail)?.is_none()
            {
                continue;
            }
            let hidden = crate::kernel::host::automation::hidden_fields(&person, &model.name).await.map_err(fail)?;
            let mut source = json!({
                "plugin": row.plugin_name,
                "model": model.name,
                "label": label(model),
                "scoped": schema.scope.is_some(),
                "shared": schema.shared,
                "can_change": !schema.shared && person.granted_capabilities.contains("db::mutate"),
                "fields": schema.fields().filter(|field| !field.deprecated && !hidden.contains(&field.name)).map(describe).collect::<Vec<_>>(),
                "roles": offered,
                "actions": actions,
            });
            translate(&person, &row.plugin_name, &mut source).await;
            sources.push(source);
        }
    }
    Ok(json!({ "admin": admin, "sources": sources }))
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
