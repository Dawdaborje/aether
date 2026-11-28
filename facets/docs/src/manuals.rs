//! A plugin's end-user manuals and glossary: markdown under `manuals/` and `manuals/glossary.toml`, tied to pages,
//! shown inside the app to people who may open those pages. Not the same thing as `[docs]` (developer docs for
//! the docs site); the two share only the renderer and the sanitizer.
//!
//! The author is not trusted, exactly as for docs: raw HTML is shown as text, the result is sanitized, and files,
//! sizes, links and images are limited and checked. Every problem is reported, not only the first.

use crate::model::{Chunk, Heading};
use crate::plugin_docs::{MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES, SourceFile, frontmatter, humanize, path_problem, sanitize, slug_of};
use crate::render::render_with;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const MAX_TERMS: usize = 500;
pub const MAX_DEFINITION_CHARS: usize = 1000;

/// The manuals and glossary of one version of one plugin, rendered. This is what the catalog stores.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManuals {
    pub plugin: String,
    pub version: String,
    /// Default locale, sorted by `order`.
    pub manuals: Vec<Manual>,
    /// Default locale, in file order.
    pub glossary: Vec<Term>,
    /// Translations, by locale (`fr`, `pt-BR`). Their `pages`, `see` and `manual` are copied from the default.
    pub locales: BTreeMap<String, LocaleOverride>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LocaleOverride {
    /// By slug.
    pub manuals: BTreeMap<String, Manual>,
    /// By id.
    pub terms: BTreeMap<String, Term>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manual {
    pub slug: String,
    pub title: String,
    pub summary: String,
    /// Route patterns as written (`/contacts/{id}`). Empty: a general manual.
    pub pages: Vec<String>,
    pub order: u32,
    /// Sanitized. Links to other manuals are `href="manual:<plugin>/<slug>#anchor"`.
    pub html: String,
    pub headings: Vec<Heading>,
    pub chunks: Vec<Chunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Term {
    pub id: String,
    pub term: String,
    pub aliases: Vec<String>,
    /// Sanitized inline HTML (no surrounding paragraph).
    pub definition_html: String,
    pub pages: Vec<String>,
    pub see: Vec<String>,
    /// Slug of a manual of this plugin to "Read more".
    pub manual: Option<String>,
}

/// One parsed `glossary.toml` (the caller parses the TOML into this).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Glossary {
    #[serde(default)]
    pub term: Vec<RawTerm>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawTerm {
    pub id: String,
    pub term: Option<String>,
    pub aliases: Option<Vec<String>>,
    pub definition: Option<String>,
    pub pages: Option<Vec<String>>,
    pub see: Option<Vec<String>>,
    pub manual: Option<String>,
}

/// A glossary file with its path relative to the manuals folder: `glossary.toml` or `<locale>/glossary.toml`.
#[derive(Debug, Clone)]
pub struct GlossarySource {
    pub path: String,
    pub glossary: Glossary,
}

/// Checks and renders the manuals of a plugin. `files` are the `.md` files, paths relative to `manuals/`.
pub fn build(plugin: &str, version: &str, files: &[SourceFile], glossary: &[GlossarySource]) -> Result<PluginManuals, Vec<String>> {
    let mut errors = Vec::new();
    if files.is_empty() && glossary.is_empty() {
        return Err(vec!["the manuals folder has no .md files and no glossary.toml".into()]);
    }
    if files.len() > MAX_FILES {
        errors.push(format!("{} manual files in all locales; at most {MAX_FILES} are allowed", files.len()));
    }
    let total: usize = files.iter().map(|f| f.text.len()).sum();
    if total > MAX_TOTAL_BYTES {
        errors.push(format!("the manuals are {} KB in all locales; at most {} KB are allowed", total / 1024, MAX_TOTAL_BYTES / 1024));
    }

    // Default-locale path -> slug, which links resolve against; and each file's locale.
    let mut by_path: HashMap<String, String> = HashMap::new();
    let mut taken: HashSet<(Option<&str>, String)> = HashSet::new();
    let mut split: Vec<(Option<&str>, &str)> = Vec::new();
    for f in files {
        if let Some(problem) = path_problem(&f.path) {
            errors.push(format!("{}: {problem}", f.path));
        }
        if f.text.len() > MAX_FILE_BYTES {
            errors.push(format!("{}: {} KB; a file may be at most {} KB", f.path, f.text.len() / 1024, MAX_FILE_BYTES / 1024));
        }
        let (locale, inner) = locale_of(&f.path);
        let slug = slug_of(inner);
        if !taken.insert((locale, slug.clone())) {
            errors.push(format!("{}: the manual address `{slug}` is used by another file too", f.path));
        }
        if locale.is_none() {
            by_path.insert(inner.to_string(), slug);
        }
        split.push((locale, inner));
    }
    for (f, (locale, inner)) in files.iter().zip(&split) {
        if locale.is_some() && !by_path.contains_key(*inner) {
            errors.push(format!("{}: there is no default-locale file `{inner}`", f.path));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let mut manuals = Vec::new();
    let mut locales: BTreeMap<String, LocaleOverride> = BTreeMap::new();
    let mut translated = Vec::new();
    for (i, (f, (locale, inner))) in files.iter().zip(&split).enumerate() {
        let (meta, body) = match frontmatter(&f.text) {
            Ok(x) => x,
            Err(e) => {
                errors.push(format!("{}: {e}", f.path));
                continue;
            }
        };
        let slug = slug_of(inner);
        let stem_title = {
            let mut parts = inner.trim_end_matches(".md").rsplit('/');
            match (parts.next(), parts.next()) {
                (Some("README"), Some(dir)) => humanize(dir),
                (Some("README"), None) => "Overview".to_string(),
                (Some(name), _) => humanize(name),
                _ => "Untitled".to_string(),
            }
        };
        // A link in `fr/a.md` to `b.md` means `fr/b.md`, which is the manual `b` whether or not it is translated.
        let resolve = |t: &str| by_path.get(t).or_else(|| locale.and_then(|l| t.strip_prefix(l)?.strip_prefix('/')).and_then(|t| by_path.get(t))).cloned();
        let image = |src: &str| asset_url(plugin, &f.path, src);
        let first = render_with(&f.path, body, &stem_title, false, &resolve, Some(&image), &mut errors);
        let title = meta
            .title
            .or_else(|| first.headings.iter().find(|h| h.level == 1).map(|h| h.text.clone()))
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(stem_title);
        // Rendered once for the errors, once more with the real title so the first chunk is named right.
        let r = render_with(&f.path, body, &title, false, &resolve, Some(&image), &mut Vec::new());
        let pages = match (locale, meta.pages) {
            (Some(_), Some(_)) => {
                errors.push(format!("{}: `pages` is set in the default-locale file only", f.path));
                Vec::new()
            }
            (_, pages) => page_list(pages.as_deref().unwrap_or("").split(','), &f.path, &mut errors),
        };
        let manual = Manual {
            slug: slug.clone(),
            title,
            summary: meta.summary.unwrap_or_default(),
            pages,
            order: meta.order.unwrap_or(if slug == "index" { 0 } else { 1000 + i as u32 }),
            html: clean(plugin, &r.html),
            headings: r.headings,
            chunks: r.chunks,
        };
        match locale {
            Some(l) => translated.push((l.to_string(), manual)),
            None => manuals.push(manual),
        }
    }
    for (l, mut m) in translated {
        if let Some(d) = manuals.iter().find(|d| d.slug == m.slug) {
            (m.pages, m.order) = (d.pages.clone(), d.order);
        }
        locales.entry(l).or_default().manuals.insert(m.slug.clone(), m);
    }

    let slugs: HashSet<&str> = manuals.iter().map(|m| m.slug.as_str()).collect();
    let terms = build_glossary(plugin, glossary, &by_path, &slugs, &mut locales, &mut errors);
    if !errors.is_empty() {
        errors.sort();
        errors.dedup();
        return Err(errors);
    }
    manuals.sort_by(|a, b| (a.order, &a.slug).cmp(&(b.order, &b.slug)));
    Ok(PluginManuals { plugin: plugin.to_string(), version: version.to_string(), manuals, glossary: terms, locales })
}

fn build_glossary(
    plugin: &str,
    sources: &[GlossarySource],
    by_path: &HashMap<String, String>,
    slugs: &HashSet<&str>,
    locales: &mut BTreeMap<String, LocaleOverride>,
    errors: &mut Vec<String>,
) -> Vec<Term> {
    let mut default: Option<&Glossary> = None;
    let mut translations = Vec::new();
    for s in sources {
        match s.path.split_once('/') {
            None if s.path == "glossary.toml" => default = Some(&s.glossary),
            Some((l, "glossary.toml")) if is_locale(l) => translations.push((l, s)),
            _ => errors.push(format!("{}: a glossary is `glossary.toml` or `<locale>/glossary.toml`", s.path)),
        }
    }
    let raw = default.map(|g| g.term.as_slice()).unwrap_or_default();
    if raw.len() > MAX_TERMS {
        errors.push(format!("glossary.toml: {} glossary terms; at most {MAX_TERMS} are allowed", raw.len()));
        return Vec::new();
    }
    let ids: HashSet<&str> = raw.iter().map(|t| t.id.as_str()).collect();
    let mut seen = HashSet::new();
    let mut terms = Vec::new();
    for t in raw {
        let at = format!("glossary.toml: term `{}`", t.id);
        if t.id.is_empty() || !t.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            errors.push(format!("{at}: an id may only use a-z, 0-9 and _"));
        }
        if !seen.insert(t.id.as_str()) {
            errors.push(format!("glossary.toml: term `{}` is defined twice", t.id));
        }
        let word = t.term.clone().unwrap_or_default();
        if word.trim().is_empty() {
            errors.push(format!("{at}: `term` is empty"));
        }
        let Some(definition) = &t.definition else {
            errors.push(format!("{at}: `definition` is missing"));
            continue;
        };
        for s in t.see.iter().flatten().filter(|s| !ids.contains(s.as_str())) {
            errors.push(format!("{at}: `see` names the unknown term `{s}`"));
        }
        if let Some(m) = t.manual.as_deref().filter(|m| !slugs.contains(m)) {
            errors.push(format!("{at}: `manual` names the unknown manual `{m}`"));
        }
        terms.push(Term {
            id: t.id.clone(),
            term: word,
            aliases: t.aliases.clone().unwrap_or_default(),
            definition_html: definition_html(plugin, &at, definition, &ids, by_path, errors),
            pages: page_list(t.pages.iter().flatten().map(String::as_str), &at, errors),
            see: t.see.clone().unwrap_or_default(),
            manual: t.manual.clone(),
        });
    }

    for (l, s) in translations {
        for t in &s.glossary.term {
            let at = format!("{}: term `{}`", s.path, t.id);
            let Some(d) = terms.iter().find(|d| d.id == t.id) else {
                errors.push(format!("{}: term `{}` is not in the default glossary", s.path, t.id));
                continue;
            };
            if t.pages.is_some() || t.see.is_some() || t.manual.is_some() {
                errors.push(format!("{at}: a translation holds only id, term, aliases and definition"));
            }
            let mut out = d.clone();
            if let Some(w) = t.term.clone().filter(|w| !w.trim().is_empty()) {
                out.term = w;
            }
            if let Some(a) = t.aliases.clone() {
                out.aliases = a;
            }
            if let Some(def) = &t.definition {
                out.definition_html = definition_html(plugin, &at, def, &ids, by_path, errors);
            }
            locales.entry(l.to_string()).or_default().terms.insert(out.id.clone(), out);
        }
    }
    terms
}

/// Renders a definition: inline markdown only, `#<id>` links to terms of this plugin, `.md` links to its manuals.
fn definition_html(plugin: &str, at: &str, text: &str, ids: &HashSet<&str>, by_path: &HashMap<String, String>, errors: &mut Vec<String>) -> String {
    use pulldown_cmark::{Event, Parser, Tag};
    let chars = text.chars().count();
    if chars > MAX_DEFINITION_CHARS {
        errors.push(format!("{at}: the definition is {chars} characters; at most {MAX_DEFINITION_CHARS} are allowed"));
    }
    let mut paragraphs = 0;
    for ev in Parser::new(text) {
        match ev {
            Event::Start(Tag::Paragraph) => paragraphs += 1,
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => {}
            Event::Start(Tag::Link { dest_url, .. }) => {
                if let Some(id) = dest_url.strip_prefix('#').filter(|id| !ids.contains(id)) {
                    errors.push(format!("{at}: link `#{id}` names no term of this plugin"));
                }
            }
            Event::Start(_) | Event::Rule => paragraphs += 2,
            _ => {}
        }
    }
    if paragraphs > 1 {
        errors.push(format!("{at}: a definition is inline text only (bold, italic, code and links)"));
    }
    let r = render_with(at, text, "", false, &|t| by_path.get(t).cloned(), Some(&|_| Err("is not allowed in a definition".into())), errors);
    let html = clean(plugin, &r.html);
    let html = html.trim();
    html.strip_prefix("<p>").and_then(|h| h.strip_suffix("</p>")).unwrap_or(html).to_string()
}

/// Sanitizes, then names the plugin in links between manuals. Text cannot hold `<a`, so only real links change.
fn clean(plugin: &str, html: &str) -> String {
    sanitize(html).replace("<a href=\"doc:", &format!("<a href=\"manual:{plugin}/"))
}

fn page_list<'a>(entries: impl Iterator<Item = &'a str>, at: &str, errors: &mut Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for p in entries.map(str::trim).filter(|p| !p.is_empty()) {
        if p.starts_with('/') {
            out.push(p.to_string());
        } else {
            errors.push(format!("{at}: page `{p}` must start with /"));
        }
    }
    out
}

/// `fr/a.md` is (`fr`, `a.md`); a top-level folder is a locale when named like `fr`, `ast` or `pt-BR`.
fn locale_of(path: &str) -> (Option<&str>, &str) {
    match path.split_once('/') {
        Some((l, rest)) if is_locale(l) => (Some(l), rest),
        _ => (None, path),
    }
}

fn is_locale(s: &str) -> bool {
    let (lang, region) = match s.split_once('-') {
        Some((l, r)) => (l, Some(r)),
        None => (s, None),
    };
    (2..=3).contains(&lang.len())
        && lang.chars().all(|c| c.is_ascii_lowercase())
        && region.is_none_or(|r| r.len() == 2 && r.chars().all(|c| c.is_ascii_uppercase()))
}

/// An image in the manual at `rel` (relative to `manuals/`) must name a file in the plugin's own `assets/`.
fn asset_url(plugin: &str, rel: &str, src: &str) -> Result<String, String> {
    const WHY: &str = "must point into the plugin's own assets/ folder, such as ../assets/screen.png";
    if src.contains([':', '?', '#', '\\']) || src.starts_with('/') {
        return Err(WHY.into());
    }
    let mut parts: Vec<&str> = vec!["manuals"];
    parts.extend(rel.split('/'));
    parts.pop(); // the file itself
    for seg in src.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err("leaves the plugin package".into());
                }
            }
            s => parts.push(s),
        }
    }
    match parts.split_first() {
        Some((&"assets", rest)) if !rest.is_empty() && rest.iter().all(|s| s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))) => {
            Ok(format!("/api/ui/plugins/{plugin}/assets/{}", rest.join("/")))
        }
        _ => Err(WHY.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> Vec<SourceFile> {
        list.iter().map(|(p, t)| SourceFile { path: (*p).into(), text: (*t).into() }).collect()
    }

    fn terms(path: &str, list: Vec<RawTerm>) -> GlossarySource {
        GlossarySource { path: path.into(), glossary: Glossary { term: list } }
    }

    fn term(id: &str, word: &str, definition: &str) -> RawTerm {
        RawTerm { id: id.into(), term: Some(word.into()), definition: Some(definition.into()), ..Default::default() }
    }

    fn errors_of(f: &[(&str, &str)], g: &[GlossarySource]) -> Vec<String> {
        build("crm", "1.0.0", &files(f), g).unwrap_err()
    }

    fn has(errors: &[String], needle: &str) -> bool {
        errors.iter().any(|e| e.contains(needle))
    }

    #[test]
    fn a_good_package_builds() {
        let m = build(
            "crm",
            "1.0.0",
            &files(&[
                ("contacts.md", "---\ntitle: Working with contacts\nsummary: Create, find and merge contacts.\npages: /contacts, /contacts/{id}, /users\norder: 10\n---\n# Contacts\n\nSee [importing from CSV](importing/csv.md#steps).\n\n![The list](../assets/screens/list.png)\n\n[site](https://example.com)\n"),
                ("importing/README.md", "# Importing\n\nOverview."),
                ("importing/csv.md", "# CSV\n\n## Steps\n\nBack to [contacts](../contacts.md).\n\n![x](../../assets/csv.png)"),
                ("README.md", "General help, no pages."),
                ("fr/contacts.md", "---\ntitle: Travailler avec les contacts\n---\nVoir [CSV](importing/csv.md).\n\n![La liste](../../assets/screens/list.png)"),
            ]),
            &[
                terms(
                    "glossary.toml",
                    vec![
                        RawTerm { pages: Some(vec!["/crm/leads".into()]), see: Some(vec!["opportunity".into()]), manual: Some("contacts".into()), aliases: Some(vec!["Prospect".into()]), ..term("lead", "Lead", "A person that **might** buy, before an [opportunity](#opportunity).") },
                        term("opportunity", "Opportunity", "A likely sale. See [contacts](contacts.md)."),
                    ],
                ),
                terms("fr/glossary.toml", vec![RawTerm { id: "lead".into(), term: Some("Piste".into()), ..Default::default() }]),
            ],
        )
        .unwrap();

        let slugs: Vec<&str> = m.manuals.iter().map(|x| x.slug.as_str()).collect();
        assert_eq!(slugs, ["index", "contacts", "importing", "importing/csv"]);
        let c = &m.manuals[1];
        assert_eq!(c.title, "Working with contacts");
        assert_eq!(c.summary, "Create, find and merge contacts.");
        assert_eq!(c.pages, ["/contacts", "/contacts/{id}", "/users"]);
        assert!(c.html.contains("href=\"manual:crm/importing/csv#steps\""), "{}", c.html);
        assert!(c.html.contains("src=\"/api/ui/plugins/crm/assets/screens/list.png\""), "{}", c.html);
        assert!(c.html.contains("href=\"https://example.com\""), "{}", c.html);
        assert!(m.manuals[3].html.contains("src=\"/api/ui/plugins/crm/assets/csv.png\""));
        assert!(m.manuals[3].html.contains("href=\"manual:crm/contacts\""));
        assert!(m.manuals[0].pages.is_empty());
        assert_eq!(m.manuals[0].title, "Overview");

        // The French manual keeps the default `pages`, and its link resolves inside the locale's tree.
        let fr = &m.locales["fr"];
        let fc = &fr.manuals["contacts"];
        assert_eq!(fc.title, "Travailler avec les contacts");
        assert_eq!(fc.pages, c.pages);
        assert!(fc.html.contains("href=\"manual:crm/importing/csv\""), "{}", fc.html);
        assert!(fc.html.contains("src=\"/api/ui/plugins/crm/assets/screens/list.png\""));

        let lead = &m.glossary[0];
        assert_eq!(lead.definition_html, "A person that <strong>might</strong> buy, before an <a href=\"#opportunity\" rel=\"noopener noreferrer nofollow\">opportunity</a>.");
        assert_eq!((lead.pages.as_slice(), lead.see.as_slice(), lead.manual.as_deref()), (&["/crm/leads".to_string()][..], &["opportunity".to_string()][..], Some("contacts")));
        assert!(m.glossary[1].definition_html.contains("href=\"manual:crm/contacts\""));
        // The translation replaces the word, keeps the rest.
        let fl = &fr.terms["lead"];
        assert_eq!(fl.term, "Piste");
        assert_eq!((fl.definition_html.as_str(), &fl.pages, &fl.aliases), (lead.definition_html.as_str(), &lead.pages, &lead.aliases));
    }

    #[test]
    fn a_glossary_alone_is_enough() {
        let m = build("crm", "1", &[], &[terms("glossary.toml", vec![term("a", "A", "x")])]).unwrap();
        assert!(m.manuals.is_empty() && m.glossary.len() == 1);
        assert!(build("crm", "1", &[], &[]).is_err());
    }

    #[test]
    fn bad_links_are_load_errors() {
        let e = errors_of(&[("a.md", "[gone](missing.md) [up](../../x.md) [js](javascript:alert(1)) [txt](x.txt)")], &[]);
        assert!(has(&e, "does not exist"), "{e:?}");
        assert!(has(&e, "leaves the documentation folder"), "{e:?}");
        assert!(has(&e, "unsupported scheme `javascript:`"), "{e:?}");
        assert!(has(&e, "not to a .md page"), "{e:?}");
    }

    #[test]
    fn locale_files_need_a_default_and_cannot_move_a_manual() {
        let e = errors_of(&[("a.md", "x"), ("fr/b.md", "y")], &[]);
        assert!(has(&e, "fr/b.md: there is no default-locale file `b.md`"), "{e:?}");
        let e = errors_of(&[("a.md", "x"), ("pt-BR/a.md", "---\npages: /elsewhere\n---\ny")], &[]);
        assert!(has(&e, "pt-BR/a.md: `pages` is set in the default-locale file only"), "{e:?}");
        // A folder that is not a locale name is an ordinary manual folder.
        assert!(build("crm", "1", &files(&[("importing/a.md", "x"), ("Fr/a.md", "y")]), &[]).is_ok());
    }

    #[test]
    fn images_must_come_from_the_plugins_assets() {
        for src in ["https://example.com/x.png", "pic.png", "../../outside.png", "../pages/x.png", "/api/ui/x.png", "data:image/png;base64,AA", "../assets/", "../assets/a%20b.png"] {
            let e = errors_of(&[("a.md", &format!("![x]({src})"))], &[]);
            assert!(has(&e, &format!("image `{src}`")), "{src}: {e:?}");
        }
        assert!(build("crm", "1", &files(&[("deep/er/a.md", "![x](../../../assets/a/b.png)")]), &[]).is_ok());
    }

    #[test]
    fn pages_must_be_routes() {
        let e = errors_of(&[("a.md", "---\npages: /ok, contacts\n---\nx")], &[]);
        assert!(has(&e, "a.md: page `contacts` must start with /"), "{e:?}");
        let e = errors_of(&[], &[terms("glossary.toml", vec![RawTerm { pages: Some(vec!["leads".into()]), ..term("a", "A", "x") }])]);
        assert!(has(&e, "term `a`: page `leads` must start with /"), "{e:?}");
    }

    #[test]
    fn glossary_mistakes_are_load_errors() {
        let g = |list| errors_of(&[("a.md", "x")], &[terms("glossary.toml", list)]);
        assert!(has(&g(vec![term("Bad-Id", "B", "x")]), "term `Bad-Id`: an id may only use a-z, 0-9 and _"));
        assert!(has(&g(vec![term("a", "A", "x"), term("a", "A2", "y")]), "term `a` is defined twice"));
        assert!(has(&g(vec![term("a", "", "x")]), "term `a`: `term` is empty"));
        assert!(has(&g(vec![RawTerm { definition: None, ..term("a", "A", "") }]), "term `a`: `definition` is missing"));
        assert!(has(&g(vec![term("a", "A", "see [b](#nope)")]), "term `a`: link `#nope` names no term of this plugin"));
        assert!(has(&g(vec![RawTerm { see: Some(vec!["nope".into()]), ..term("a", "A", "x") }]), "term `a`: `see` names the unknown term `nope`"));
        assert!(has(&g(vec![RawTerm { manual: Some("nope".into()), ..term("a", "A", "x") }]), "term `a`: `manual` names the unknown manual `nope`"));
        assert!(has(&g(vec![term("a", "A", "# Heading")]), "term `a`: a definition is inline text only"));
        assert!(has(&g(vec![term("a", "A", "one\n\ntwo")]), "term `a`: a definition is inline text only"));
        assert!(has(&g(vec![term("a", "A", "![i](../assets/x.png)")]), "term `a`: a definition is inline text only"));
        assert!(has(&g(vec![term("a", "A", &"x".repeat(MAX_DEFINITION_CHARS + 1))]), "term `a`: the definition is 1001 characters"));

        // Translations: only known ids, and only the words.
        let t = |list| errors_of(&[("a.md", "x")], &[terms("glossary.toml", vec![term("a", "A", "x")]), terms("fr/glossary.toml", list)]);
        assert!(has(&t(vec![term("ghost", "G", "x")]), "fr/glossary.toml: term `ghost` is not in the default glossary"));
        assert!(has(&t(vec![RawTerm { pages: Some(vec!["/x".into()]), ..term("a", "A", "x") }]), "fr/glossary.toml: term `a`: a translation holds only id, term, aliases and definition"));
        // A glossary file must sit at the top or in a locale folder.
        assert!(has(&errors_of(&[("a.md", "x")], &[terms("misc/glossary.toml", vec![])]), "misc/glossary.toml: a glossary is `glossary.toml` or `<locale>/glossary.toml`"));
    }

    #[test]
    fn limits_are_enforced_over_all_locales() {
        let big = "x".repeat(MAX_FILE_BYTES + 1);
        assert!(has(&errors_of(&[("big.md", &big)], &[]), "a file may be at most"));
        let many: Vec<SourceFile> = (0..MAX_FILES / 2 + 1).flat_map(|i| [SourceFile { path: format!("p{i}.md"), text: "x".into() }, SourceFile { path: format!("fr/p{i}.md"), text: "x".into() }]).collect();
        assert!(has(&build("crm", "1", &many, &[]).unwrap_err(), "at most 100"));
        let half = "x".repeat(MAX_FILE_BYTES);
        let heavy: Vec<SourceFile> = (0..4).flat_map(|i| [SourceFile { path: format!("p{i}.md"), text: half.clone() }, SourceFile { path: format!("de/p{i}.md"), text: half.clone() }]).collect();
        assert!(has(&build("crm", "1", &heavy, &[]).unwrap_err(), "at most 1024 KB"));
        let lots: Vec<RawTerm> = (0..=MAX_TERMS).map(|i| term(&format!("t{i}"), "T", "x")).collect();
        assert!(has(&errors_of(&[], &[terms("glossary.toml", lots)]), "501 glossary terms; at most 500"));
    }

    #[test]
    fn untrusted_markup_cannot_run() {
        let m = build(
            "crm",
            "1",
            &files(&[("README.md", "# T\n\n<script>alert(1)</script>\n\n<img src=x onerror=alert(2)>\n\n<a href=\"javascript:alert(3)\">x</a>\n")]),
            &[terms("glossary.toml", vec![term("a", "A", "Before <script>alert(4)</script> <b onclick=x>b</b>")])],
        )
        .unwrap();
        let html = &m.manuals[0].html;
        for tag in ["<script", "<img", "<a href=\"javascript"] {
            assert!(!html.contains(tag), "{tag} survived: {html}");
        }
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"), "{html}");
        let d = &m.glossary[0].definition_html;
        assert!(!d.contains("<script") && !d.contains("<b") && d.contains("&lt;script&gt;"), "{d}");
    }
}
