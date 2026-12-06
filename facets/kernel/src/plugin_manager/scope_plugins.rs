//! Which plugins a scope has.
//!
//! A plugin that keeps its data in a scope another plugin provides (`[data] isolation = "<plugin>.<scope>"`, for example
//! one company) is not necessarily wanted in every one of that scope's members: a company may use payroll while
//! another does not. The provider says which plugins the scope the caller works in has, by answering
//! `rule_scope_<scope>_plugins` with a list of plugin names, or nothing when it does not limit them. A scoped plugin
//! that is not listed is hidden from the launcher and refuses calls while the caller works in that scope. Plugins that
//! keep their data for the whole organization are never limited.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

use serde_json::Value;
use surrealdb::{Surreal, engine::remote::ws::Client};

use super::{models::plugin_def::PluginManifest, revisions};
use crate::app_dir::AppDir;

/// The function of the scope's provider that lists the plugins the current scope has.
pub fn function_for(scope_name: &str) -> String {
    format!("{}{scope_name}_plugins", crate::kernel::host::guard::SCOPE_PREFIX)
}

/// Whether `plugin` is left out by the provider's `answer`: a list that does not name it. Anything else (no answer,
/// not a list) limits nothing.
pub fn is_blocked(answer: &Value, plugin: &str) -> bool {
    answer
        .as_array()
        .is_some_and(|names| !names.iter().any(|name| name.as_str() == Some(plugin)))
}

type Key = (String, String, String);

/// What the kernel reads from a plugin's manifest to decide where it may be offered.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub label: String,
    /// The provided scope (`<plugin>.<scope>`) it keeps its data in, if any.
    pub scope: Option<String>,
    pub dependencies: Vec<String>,
    /// The scope this plugin provides that people work in one at a time (`[plugin.meta] working_scope`).
    pub working_scope: Option<String>,
    /// The manifest's `[data]` declaration, to tell which of its models are kept per scope.
    pub data: Option<super::models::plugin_def::PluginDataDef>,
}

static SCOPES: OnceLock<Mutex<HashMap<Key, Option<Facts>>>> = OnceLock::new();

/// The provided scope (`<plugin>.<scope>`) the installed plugin `plugin` at `version` keeps its data in.
pub async fn provided_scope(core: &Surreal<Client>, layout: &AppDir, plugin: &str, version: &str) -> Option<String> {
    facts(core, layout, plugin, version).await?.scope
}

/// The facts of the installed plugin `plugin` at `version`, from its manifest. Looked up once per version and revision.
pub async fn facts(core: &Surreal<Client>, layout: &AppDir, plugin: &str, version: &str) -> Option<Facts> {
    let mut response = core
        .query("SELECT VALUE revision FROM plugins WHERE name = $name AND version = $version LIMIT 1;")
        .bind(("name", plugin.to_string()))
        .bind(("version", version.to_string()))
        .await
        .ok()?
        .check()
        .ok()?;
    let revision: Option<Option<String>> = response.take(0).ok();
    let revision = revision.flatten();
    let key = (plugin.to_string(), version.to_string(), revision.clone().unwrap_or_default());
    let cache = SCOPES.get_or_init(Default::default);
    if let Some(found) = cache.lock().ok().and_then(|map| map.get(&key).cloned()) {
        return found;
    }
    let folder = revision.as_deref().unwrap_or(version);
    let found = async {
        let index = revisions::read_index(layout, plugin, folder).await.ok()??;
        let entry = index.files.get("plugin.toml")?;
        let path = layout.root().join(revisions::relative_path(plugin, entry, "plugin.toml"));
        let text = tokio::fs::read_to_string(path).await.ok()?;
        let manifest = PluginManifest::parse(&text).ok()?;
        Some(Facts {
            label: manifest.plugin.label.clone(),
            scope: manifest.provided_scope().map(str::to_string),
            dependencies: manifest.plugin.dependencies.clone(),
            working_scope: manifest.plugin.meta.as_ref().and_then(|meta| meta.working_scope.clone()),
            data: manifest.data.clone(),
        })
    }
    .await;
    if let Ok(mut map) = cache.lock() {
        map.insert(key, found.clone());
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_list_that_leaves_the_plugin_out_blocks_it() {
        assert!(is_blocked(&json!(["hr"]), "payroll"));
        assert!(is_blocked(&json!([]), "hr"));
        assert!(!is_blocked(&json!(["hr", "payroll"]), "payroll"));
        assert!(!is_blocked(&Value::Null, "payroll"), "no answer limits nothing");
        assert!(!is_blocked(&json!("all"), "payroll"));
    }
}
