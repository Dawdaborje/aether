//! Collects a plugin's end-user manuals (its `manuals/` folder) when the plugin is loaded: reads the markdown and
//! `glossary.toml` files, checks and renders them (see `aether_docs::manuals`), and checks the routes they name.
//!
//! There is no `plugin.toml` table: a `manuals/` folder means the plugin has manuals. Nothing outside the plugin is
//! read, the same as for `[docs]` (see [`super::docs`]).

use super::pages::RoutePattern;
use aether_docs::manuals::{Glossary, GlossarySource, PluginManuals, build};
use aether_docs::plugin_docs::{MAX_FILES, SourceFile};
use std::fs;
use std::path::{Path, PathBuf};

pub const MANUALS_DIR: &str = "manuals";

/// The manuals of a package, read and checked.
#[derive(Debug)]
pub struct Read {
    pub manuals: PluginManuals,
    /// Routes that may be another plugin's or a kernel screen: they cannot be checked at load.
    pub warnings: Vec<String>,
    /// Every file read, relative to the package (`manuals/...`), to store with it.
    pub files: Vec<PathBuf>,
}

/// The manuals of the package, or `None` without a `manuals/` folder. `own_shapes` are the shapes
/// ([`RoutePattern::shape`]) of the pages this plugin declares. `Err` holds every problem found.
pub fn read(package_dir: &Path, plugin: &str, version: &str, own_shapes: &[String]) -> Result<Option<Read>, Vec<String>> {
    let package = fs::canonicalize(package_dir).map_err(|e| vec![format!("cannot read the plugin folder: {e}")])?;
    let Ok(root) = fs::canonicalize(package.join(MANUALS_DIR)) else {
        return Ok(None);
    };
    if !root.starts_with(&package) || !root.is_dir() {
        return Err(vec![format!("`{MANUALS_DIR}` must be a folder inside the plugin")]);
    }
    let mut paths = Vec::new();
    let mut problems = Vec::new();
    let keep = |p: &Path| p.extension().is_some_and(|e| e == "md") || p.file_name().is_some_and(|n| n == "glossary.toml");
    super::docs::collect(&root, &root, MANUALS_DIR, &keep, &mut paths, &mut problems);
    if !problems.is_empty() {
        return Err(problems);
    }
    if paths.len() > MAX_FILES {
        return Err(vec![format!("{} files under `{MANUALS_DIR}`; at most {MAX_FILES} are allowed", paths.len())]);
    }
    paths.sort();
    let mut entries = Vec::new();
    for path in &paths {
        let relative = path.strip_prefix(&root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        match fs::read_to_string(path) {
            Ok(text) => entries.push((relative, text)),
            Err(e) => problems.push(format!("{relative}: cannot be read as UTF-8 text ({e})")),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let files = entries.iter().map(|(p, _)| Path::new(MANUALS_DIR).join(p)).collect();
    let manuals = build_from(plugin, version, entries)?;
    let warnings = check_pages(&manuals, own_shapes)?;
    Ok(Some(Read { manuals, warnings, files }))
}

/// Builds manuals from `(path relative to the manuals folder, text)` pairs: `.md` files and `glossary.toml` files.
/// Used for plugins (from disk) and for the kernel's own manuals (compiled in).
pub fn build_from(plugin: &str, version: &str, entries: Vec<(String, String)>) -> Result<PluginManuals, Vec<String>> {
    let mut files = Vec::new();
    let mut glossary = Vec::new();
    let mut problems = Vec::new();
    for (path, text) in entries {
        if path == "glossary.toml" || path.ends_with("/glossary.toml") {
            match toml::from_str::<Glossary>(&text) {
                Ok(parsed) => glossary.push(GlossarySource { path, glossary: parsed }),
                Err(e) => problems.push(format!("{path}: {}", e.message())),
            }
        } else {
            files.push(SourceFile { path, text });
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    build(plugin, version, &files, &glossary)
}

/// Every `pages` entry must be a route. One that looks like this plugin's own (its first segment is that of a page
/// the plugin declares) must name a declared page: that is an error. Any other route cannot be checked here and
/// is a warning.
fn check_pages(manuals: &PluginManuals, own_shapes: &[String]) -> Result<Vec<String>, Vec<String>> {
    let first = |route: &str| route.trim_start_matches('/').split('/').next().unwrap_or_default().to_string();
    let own_firsts: Vec<String> = own_shapes.iter().map(|s| first(s)).collect();
    let owners = manuals
        .manuals
        .iter()
        .map(|m| (format!("manual `{}`", m.slug), &m.pages))
        .chain(manuals.glossary.iter().map(|t| (format!("glossary term `{}`", t.id), &t.pages)));
    let (mut errors, mut warnings) = (Vec::new(), Vec::new());
    for (owner, pages) in owners {
        for page in pages {
            match RoutePattern::parse(page) {
                Err(why) => errors.push(format!("{owner}: page `{page}` {why}")),
                Ok(route) if own_shapes.contains(&route.shape()) => {}
                Ok(_) if own_firsts.contains(&first(page)) => {
                    errors.push(format!("{owner}: page `{page}` looks like a route of this plugin, but none of its pages declares it"))
                }
                Ok(_) => warnings.push(format!(
                    "{owner}: page `{page}` is not a page of this plugin; it is checked when someone opens it (another plugin's page or a kernel screen)"
                )),
            }
        }
    }
    if errors.is_empty() { Ok(warnings) } else { Err(errors) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, body) in files {
            let target = dir.path().join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, body).unwrap();
        }
        dir
    }

    fn shapes() -> Vec<String> {
        vec!["/crm/contacts".into(), "/crm/contacts/{}".into()]
    }

    #[test]
    fn no_manuals_folder_means_no_manuals() {
        let dir = package(&[("pages/a.xml", "x")]);
        assert!(read(dir.path(), "crm", "1.0.0", &shapes()).unwrap().is_none());
    }

    #[test]
    fn reads_checks_and_warns() {
        let dir = package(&[
            ("manuals/contacts.md", "---\npages: /crm/contacts, /crm/contacts/{contact}, /users, /other/thing\n---\n# Contacts\n"),
            ("manuals/fr/contacts.md", "# Contacts (fr)"),
            ("manuals/glossary.toml", "[[term]]\nid = \"lead\"\nterm = \"Lead\"\ndefinition = \"A maybe buyer.\"\npages = [\"/crm/contacts\"]\n"),
            ("manuals/notes.txt", "ignored"),
            ("manuals/.hidden.md", "ignored"),
        ]);
        let r = read(dir.path(), "crm", "1.0.0", &shapes()).unwrap().unwrap();
        assert_eq!(r.manuals.manuals.len(), 1);
        assert_eq!(r.manuals.glossary[0].id, "lead");
        assert!(r.manuals.locales["fr"].manuals.contains_key("contacts"));
        let files: Vec<String> = r.files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert_eq!(files, ["manuals/contacts.md", "manuals/fr/contacts.md", "manuals/glossary.toml"]);
        // `/crm/contacts/{contact}` has the shape of a declared page, so it is fine; the other two are warnings.
        assert_eq!(r.warnings.len(), 2, "{:?}", r.warnings);
        assert!(r.warnings.iter().any(|w| w.contains("page `/users` is not a page of this plugin")));
        assert!(r.warnings.iter().any(|w| w.contains("page `/other/thing`")));
    }

    #[test]
    fn own_routes_must_be_declared_and_routes_must_parse() {
        let dir = package(&[("manuals/a.md", "---\npages: /crm/ghost, /bad route\n---\nx")]);
        let e = read(dir.path(), "crm", "1", &shapes()).unwrap_err();
        assert!(e.iter().any(|m| m.contains("manual `a`: page `/crm/ghost` looks like a route of this plugin")), "{e:?}");
        assert!(e.iter().any(|m| m.contains("manual `a`: page `/bad route` may only contain")), "{e:?}");

        let dir = package(&[("manuals/glossary.toml", "[[term]]\nid = \"a\"\nterm = \"A\"\ndefinition = \"x\"\npages = [\"/crm/nope\"]\n")]);
        assert!(read(dir.path(), "crm", "1", &shapes()).unwrap_err()[0].contains("glossary term `a`: page `/crm/nope`"));
    }

    #[test]
    fn build_errors_and_bad_toml_are_reported() {
        let dir = package(&[("manuals/glossary.toml", "[[term]]\nid = \"a\"\nterm = \"A\"\ndefinition = \"x\"\ncolour = \"red\"\n")]);
        let e = read(dir.path(), "crm", "1", &shapes()).unwrap_err();
        assert!(e[0].starts_with("glossary.toml: unknown field `colour`"), "{e:?}");

        let dir = package(&[("manuals/a.md", "[gone](missing.md)")]);
        assert!(read(dir.path(), "crm", "1", &shapes()).unwrap_err()[0].contains("does not exist"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_manuals_folder_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.md"), "top secret").unwrap();
        let dir = package(&[("manuals/a.md", "x")]);
        std::os::unix::fs::symlink(outside.path().join("secret.md"), dir.path().join("manuals/leak.md")).unwrap();
        assert!(read(dir.path(), "crm", "1", &shapes()).unwrap_err()[0].contains("leads outside the manuals folder"));

        let dir = package(&[]);
        std::os::unix::fs::symlink(outside.path(), dir.path().join("manuals")).unwrap();
        assert!(read(dir.path(), "crm", "1", &shapes()).unwrap_err()[0].contains("inside the plugin"));
    }
}
