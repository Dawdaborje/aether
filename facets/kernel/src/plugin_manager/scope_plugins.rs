//! The scope facts of an installed plugin, read from its manifest: the provided scope (`<plugin>.<scope>`) it keeps its
//! data in, the scope it provides for people to work in, and its dependencies. Every scope (every company) has every
//! plugin of its organization; a different set of plugins needs a separate organization.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

use surrealdb::{Surreal, engine::any::Any as Client};

use super::{models::plugin_def::PluginManifest, revisions};
use crate::app_dir::AppDir;

/// The app folder, the plugin and its version.
type Key = (PathBuf, String, String);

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
    /// The functions of its setup commands (`on_install` or `on_upgrade`, no required arguments), run in a new key.
    pub setup: Vec<String>,
}

static SCOPES: OnceLock<Mutex<HashMap<Key, Facts>>> = OnceLock::new();

/// The provided scope (`<plugin>.<scope>`) the installed plugin `plugin` at `version` keeps its data in.
pub async fn provided_scope(core: &Surreal<Client>, layout: &AppDir, plugin: &str, version: &str) -> Option<String> {
    facts(core, layout, plugin, version).await?.scope
}

/// The facts of the installed plugin `plugin` at `version`, from its manifest. Read once: a stored version never
/// changes (a rebuild is stored as `<version>+<stamp>`). A failed read is not kept, so a repaired plugin is found again.
pub async fn facts(core: &Surreal<Client>, layout: &AppDir, plugin: &str, version: &str) -> Option<Facts> {
    let key = (layout.root().to_path_buf(), plugin.to_string(), version.to_string());
    let cache = SCOPES.get_or_init(Default::default);
    if let Some(found) = cache.lock().ok().and_then(|map| map.get(&key).cloned()) {
        return Some(found);
    }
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
            setup: manifest
                .command
                .iter()
                .filter(|command| (command.on_install || command.on_upgrade) && !command.args.iter().any(|arg| arg.required))
                .map(|command| command.function.clone())
                .collect(),
        })
    }
    .await?;
    if let Ok(mut map) = cache.lock() {
        map.insert(key, found.clone());
    }
    Some(found)
}
