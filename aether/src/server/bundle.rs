//! The plugins this build carries: none in the slim edition, see `scripts/pack_plugins.py`.

use std::collections::BTreeSet;
use std::io::{Cursor, Read};

use aether_core::plugin_manager::catalog::PluginSpec;

use crate::cli::db::DbContext;
use crate::cli::runner::load_plugins_into_catalog;

static BUNDLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plugins.zip"));

/// The workspace whose plugins a new organization starts with; the rest wait in the catalog.
const BASE: &str = "base";

type Error = Box<dyn std::error::Error + Send + Sync>;

struct Carried {
    workspace: String,
    name: String,
    version: String,
}

/// Every plugin in `bundle`, read from its `<workspace>/<folder>/plugin.toml`.
fn carried(bundle: &[u8]) -> Result<Vec<Carried>, Error> {
    if bundle.is_empty() {
        return Ok(Vec::new());
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bundle))?;
    let mut found = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        let parts: Vec<&str> = file.name().split('/').collect();
        let [workspace, _, "plugin.toml"] = parts.as_slice() else { continue };
        let workspace = workspace.to_string();
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        let manifest: toml_edit::DocumentMut = text.parse()?;
        let field = |key: &str| {
            manifest.get("plugin").and_then(|p| p.get(key)).and_then(|v| v.as_str()).map(str::to_string)
        };
        let (Some(name), Some(version)) = (field("name"), field("version")) else {
            return Err(format!("a packed plugin in `{workspace}` has no name or version").into());
        };
        found.push(Carried { workspace, name, version });
    }
    Ok(found)
}

/// What a new organization gets installed.
pub fn base_plugins() -> Result<Vec<PluginSpec>, Error> {
    carried(BUNDLE)?
        .into_iter()
        .filter(|plugin| plugin.workspace == BASE)
        .map(|plugin| plugin.name.parse::<PluginSpec>().map_err(Error::from))
        .collect()
}

/// Put the carried plugin versions the catalog lacks into it. A version already there is left as it
/// is, and no organization is upgraded.
pub async fn load_into_catalog(ctx: &DbContext) -> Result<(), Error> {
    let plugins = carried(BUNDLE)?;
    if plugins.is_empty() {
        return Ok(());
    }
    let core = ctx.databases.platform().await.map_err(|error| error.to_string())?;
    let loaded: Vec<String> = core
        .query("SELECT VALUE string::concat(name, '@', version) FROM plugins;")
        .await?
        .check()?
        .take(0)?;
    let loaded: BTreeSet<String> = loaded.into_iter().collect();
    let behind: BTreeSet<&str> = plugins
        .iter()
        .filter(|plugin| !loaded.contains(&format!("{}@{}", plugin.name, plugin.version)))
        .map(|plugin| plugin.workspace.as_str())
        .collect();
    if behind.is_empty() {
        return Ok(());
    }
    log::warn!("Adding the plugins this build carries to the catalog…");
    let folder = ctx.config.app_dir.join("bundled");
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    zip::ZipArchive::new(Cursor::new(BUNDLE))?.extract(&folder)?;
    let entries: Vec<_> = behind.iter().map(|workspace| folder.join(workspace)).collect();
    load_plugins_into_catalog(ctx, &entries, &[folder]).await
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn plugins_are_read_from_the_packed_manifests() -> Result<(), Error> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("base/workspace.toml", options)?;
        zip.start_file("base/currency/plugin.toml", options)?;
        zip.write_all(b"[plugin]\nname = \"currency\"\nversion = \"1.2.0\"\n")?;
        let bytes = zip.finish()?.into_inner();

        let found = carried(&bytes)?;

        assert_eq!(found.len(), 1);
        assert_eq!((found[0].workspace.as_str(), found[0].name.as_str(), found[0].version.as_str()), ("base", "currency", "1.2.0"));
        assert!(carried(&[])?.is_empty());
        Ok(())
    }
}
