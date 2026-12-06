//! `/api/ui/manuals`: end-user manuals and glossary terms, shown inside the app.
//!
//! A manual or term goes only to a signed-in member who may open at least one page it is tied to, decided by the
//! same check pages use ([`PageAccess`]). Anything else answers 404, so its existence is not revealed. A general
//! manual (no `pages`) goes to every member, in the library and search but never in a page's panel. The kernel's
//! own manuals (`facets/core/manuals/`) are compiled in and appear as the plugin `kernel`, labelled "Aether".

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};

use aether_docs::manuals::{Manual, PluginManuals, Term};
use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use include_dir::{Dir, include_dir};
use serde::Deserialize;
use serde_json::{Value, json};
use surrealdb::types::SurrealValue;

use crate::access::audit::Actor;
use crate::access::identity::{Identity, identify};
use crate::pages_api::{MAX_ROUTE_BYTES, PageAccess, PageRow, extends_of, locale_chain, resolve_with};
use crate::plugin_manager::{installed, manuals::build_from, pages::RoutePattern, surface};
use crate::state::AppState;
use crate::system_screens::screen_for;

/// The plugin name the kernel's manuals appear under.
pub const KERNEL: &str = "kernel";
const KERNEL_APP: &str = "Aether";
const MAX_HITS: usize = 50;

static KERNEL_DIR: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/manuals");

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/manuals", get(get_library))
        .route("/api/ui/manuals/for", get(get_for_route))
        .route("/api/ui/manuals/glossary", get(get_glossary))
        .route("/api/ui/manuals/search", get(get_search))
        .route("/api/ui/manuals/{plugin}/{*slug}", get(get_manual))
}

/// The kernel's own manuals, built once (a unit test builds them, so a broken one fails `cargo test`).
pub fn kernel_manuals() -> Arc<PluginManuals> {
    static BUILT: OnceLock<Arc<PluginManuals>> = OnceLock::new();
    BUILT.get_or_init(|| Arc::new(build_kernel().expect("the kernel manuals are valid"))).clone()
}

fn build_kernel() -> Result<PluginManuals, Vec<String>> {
    fn collect(dir: &Dir<'static>, out: &mut Vec<(String, String)>) {
        for file in dir.files() {
            if let Some(text) = file.contents_utf8() {
                out.push((file.path().to_string_lossy().replace('\\', "/"), text.to_string()));
            }
        }
        for sub in dir.dirs() {
            collect(sub, out);
        }
    }
    let mut entries = Vec::new();
    collect(&KERNEL_DIR, &mut entries);
    entries.sort();
    build_from(KERNEL, env!("CARGO_PKG_VERSION"), entries)
}

// ---------------------------------------------------------------------------------------------------------------
// What one caller may see, computed once per request.

struct Source {
    plugin: String,
    app: String,
    version: String,
    manuals: Arc<PluginManuals>,
}

struct View {
    access: PageAccess,
    /// The kernel first, then enabled plugins with manuals, by app label.
    sources: Vec<Source>,
    /// Canonical route -> the page an enabled plugin declares there.
    pages: HashMap<String, PageRow>,
    locales: Vec<String>,
}

#[derive(Deserialize, SurrealValue)]
struct LabelRow {
    name: String,
    version: String,
    label: Option<String>,
    app_label: Option<String>,
}

fn internal(context: &str, error: impl std::fmt::Display) -> StatusCode {
    log::error!("manuals {context}: {error}");
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn view(state: &AppState, identity: &Identity, locales: &[String]) -> Result<View, StatusCode> {
    if !matches!(identity.actor, Actor::User(_)) {
        return Err(if identity.foreign_user { StatusCode::FORBIDDEN } else { StatusCode::UNAUTHORIZED });
    }
    let access = PageAccess::for_identity(state, identity).await.map_err(|refusal| refusal.status)?;
    let org = state.org(&identity.org_db).await.map_err(|e| internal("organization", e))?;
    let enabled: Vec<(String, String)> = installed::list_cached(&state.cache, &identity.org_db, &org)
        .await
        .map_err(|e| internal("installed plugins", e))?
        .into_iter()
        .filter(|row| row.is_enabled)
        .map(|row| (row.plugin_name, row.version))
        .collect();
    let left_out = crate::plugin_manager::api::scope_hidden(state, identity, &enabled).await;
    let enabled: Vec<(String, String)> = enabled.into_iter().filter(|(name, _)| !left_out.contains(name)).collect();
    let core = state.core().await.map_err(|e| internal("core", e))?;
    let (manuals, all_pages) = futures::try_join!(
        futures::future::try_join_all(enabled.iter().map(|(n, v)| surface::manuals_cached(&state.cache, &core, n, v))),
        futures::future::try_join_all(enabled.iter().map(|(n, v)| surface::pages_cached(&state.cache, &core, n, v))),
    )
    .map_err(|e| internal("catalog", e))?;

    let names: Vec<String> = enabled.iter().map(|(n, _)| n.clone()).collect();
    let mut response = core
        .query("SELECT name, version, label, app.label AS app_label FROM plugins WHERE name IN $names;")
        .bind(("names", names))
        .await
        .and_then(|r| r.check())
        .map_err(|e| internal("app labels", e))?;
    let labels: Vec<LabelRow> = response.take(0).map_err(|e| internal("app labels", e))?;
    let app_of = |name: &str, version: &str| {
        labels
            .iter()
            .find(|row| row.name == name && row.version == version)
            .and_then(|row| row.app_label.clone().or_else(|| row.label.clone()))
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| name.to_string())
    };

    let mut sources: Vec<Source> = enabled
        .iter()
        .zip(manuals)
        .filter_map(|((name, version), manuals)| {
            Some(Source { plugin: name.clone(), app: app_of(name, version), version: version.clone(), manuals: manuals? })
        })
        .collect();
    sources.sort_by_key(|s| s.app.to_lowercase());
    let kernel = kernel_manuals();
    sources.insert(0, Source { plugin: KERNEL.into(), app: KERNEL_APP.into(), version: kernel.version.clone(), manuals: kernel });

    let mut pages = HashMap::new();
    for page in all_pages.iter().flat_map(|p| p.iter()) {
        // A contribution is never served as a page of its own.
        if extends_of(&page.component_tree).is_some() {
            continue;
        }
        if let Ok(route) = RoutePattern::parse(&page.route) {
            pages.entry(route.canonical()).or_insert_with(|| PageRow::from_warm(page));
        }
    }
    Ok(View { access, sources, pages, locales: locales.to_vec() })
}

impl View {
    /// May the caller open the page a `pages` entry declares? Kernel screens by their gate; plugin routes by the
    /// page an enabled plugin declares with that route. An entry no page answers grants nothing.
    fn may_open_entry(&self, entry: &str) -> bool {
        if let Some(gate) = screen_for(entry) {
            return self.access.may_open_screen(gate);
        }
        RoutePattern::parse(entry)
            .ok()
            .and_then(|route| self.pages.get(&route.canonical()))
            .is_some_and(|row| self.access.may_open(row))
    }

    /// Library rule: at least one page the caller may open, or none at all (a general item).
    fn visible(&self, pages: &[String]) -> bool {
        pages.is_empty() || pages.iter().any(|p| self.may_open_entry(p))
    }

    /// The entries the caller may open; the others are not named, so they reveal nothing.
    fn openable(&self, pages: &[String]) -> Vec<String> {
        pages.iter().filter(|p| self.may_open_entry(p)).cloned().collect()
    }

    fn manual<'a>(&self, source: &'a Source, manual: &'a Manual) -> &'a Manual {
        self.locales.iter().find_map(|l| source.manuals.locales.get(l)?.manuals.get(&manual.slug)).unwrap_or(manual)
    }

    fn term<'a>(&self, source: &'a Source, term: &'a Term) -> &'a Term {
        self.locales.iter().find_map(|l| source.manuals.locales.get(l)?.terms.get(&term.id)).unwrap_or(term)
    }

    fn term_json(&self, source: &Source, term: &Term) -> Value {
        let shown = self.term(source, term);
        let manuals = &source.manuals;
        // A link to a manual or term the caller may not see would name it: leave it out.
        let manual = term.manual.as_ref().filter(|slug| manuals.manuals.iter().any(|m| &&m.slug == slug && self.visible(&m.pages)));
        let see: Vec<&String> = term.see.iter().filter(|id| manuals.glossary.iter().any(|t| &&t.id == id && self.visible(&t.pages))).collect();
        json!({
            "plugin": source.plugin, "app": source.app, "id": term.id, "term": shown.term, "aliases": shown.aliases,
            "definition_html": shown.definition_html, "see": see, "manual": manual,
        })
    }
}

/// Whether `route` is a path the caller may open, by the exact check the page itself uses (without its side
/// effects). Kernel screens are checked first.
async fn may_open_path(state: &AppState, identity: &mut Identity, view: &View, route: &str) -> Result<bool, StatusCode> {
    if let Some(gate) = screen_for(route) {
        return Ok(view.access.may_open_screen(gate));
    }
    match resolve_with(state, identity, route, false).await {
        Ok(found) => Ok(view.access.may_open(&found.page)),
        Err(refusal) if refusal.status == StatusCode::INTERNAL_SERVER_ERROR => Err(refusal.status),
        Err(_) => Ok(false),
    }
}

fn matches(pages: &[String], route: &str) -> bool {
    pages.iter().any(|p| RoutePattern::parse(p).is_ok_and(|pattern| pattern.matches(route).is_some()))
}

fn check_route(route: &str) -> Result<(), StatusCode> {
    if route.len() > MAX_ROUTE_BYTES || !route.starts_with('/') { Err(StatusCode::NOT_FOUND) } else { Ok(()) }
}

// ---------------------------------------------------------------------------------------------------------------
// The answers. Public so the integration tests can call them with an identity.

/// The page panel for `route`: its manuals and terms, if the caller may open it.
pub async fn for_route(state: &AppState, identity: &mut Identity, route: &str, locales: &[String]) -> Result<Value, StatusCode> {
    check_route(route)?;
    let view = view(state, identity, locales).await?;
    if !may_open_path(state, identity, &view, route).await? {
        return Ok(json!({ "manuals": [], "terms": [] }));
    }
    let mut manuals = Vec::new();
    let mut terms = Vec::new();
    for source in &view.sources {
        for m in source.manuals.manuals.iter().filter(|m| matches(&m.pages, route)) {
            let shown = view.manual(source, m);
            manuals.push(json!({ "plugin": source.plugin, "app": source.app, "slug": m.slug, "title": shown.title, "summary": shown.summary }));
        }
        for t in source.manuals.glossary.iter().filter(|t| matches(&t.pages, route)) {
            let shown = view.term(source, t);
            terms.push(json!({ "plugin": source.plugin, "app": source.app, "id": t.id, "term": shown.term, "definition_html": shown.definition_html }));
        }
    }
    Ok(json!({ "manuals": manuals, "terms": terms }))
}

/// Every manual the caller may read, by app (the kernel first).
pub async fn library(state: &AppState, identity: &mut Identity, locales: &[String]) -> Result<Value, StatusCode> {
    let view = view(state, identity, locales).await?;
    let apps: Vec<Value> = view
        .sources
        .iter()
        .filter_map(|source| {
            let manuals: Vec<Value> = source
                .manuals
                .manuals
                .iter()
                .filter(|m| view.visible(&m.pages))
                .map(|m| {
                    let shown = view.manual(source, m);
                    json!({ "slug": m.slug, "title": shown.title, "summary": shown.summary, "pages": view.openable(&m.pages) })
                })
                .collect();
            (!manuals.is_empty()).then(|| json!({ "plugin": source.plugin, "app": source.app, "manuals": manuals }))
        })
        .collect();
    Ok(json!({ "apps": apps }))
}

/// One manual; 404 when it does not exist or the caller may not read it.
pub async fn manual(state: &AppState, identity: &mut Identity, plugin: &str, slug: &str, locales: &[String]) -> Result<Value, StatusCode> {
    let view = view(state, identity, locales).await?;
    let slug = slug.trim_matches('/');
    let (source, m) = view
        .sources
        .iter()
        .find(|s| s.plugin == plugin)
        .and_then(|s| Some((s, s.manuals.manuals.iter().find(|m| m.slug == slug)?)))
        .filter(|(_, m)| view.visible(&m.pages))
        .ok_or(StatusCode::NOT_FOUND)?;
    let shown = view.manual(source, m);
    Ok(json!({
        "plugin": source.plugin, "app": source.app, "version": source.version, "slug": m.slug, "title": shown.title,
        "html": shown.html, "headings": shown.headings, "pages": view.openable(&m.pages),
    }))
}

/// Visible terms by word. With `route`, only the terms of that page (if the caller may open it) and general terms.
pub async fn glossary(state: &AppState, identity: &mut Identity, route: Option<&str>, locales: &[String]) -> Result<Value, StatusCode> {
    if let Some(route) = route {
        check_route(route)?;
    }
    let view = view(state, identity, locales).await?;
    let on_page = match route {
        Some(route) => Some((route, may_open_path(state, identity, &view, route).await?)),
        None => None,
    };
    let mut terms: Vec<(String, Value)> = Vec::new();
    for source in &view.sources {
        for t in &source.manuals.glossary {
            let shown = match on_page {
                Some((route, may)) => t.pages.is_empty() || (may && matches(&t.pages, route)),
                None => view.visible(&t.pages),
            };
            if shown {
                terms.push((view.term(source, t).term.to_lowercase(), view.term_json(source, t)));
            }
        }
    }
    terms.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(json!({ "terms": terms.into_iter().map(|(_, t)| t).collect::<Vec<_>>() }))
}

/// A plain case-insensitive search over the manuals and terms the caller may read. At most 50 hits.
pub async fn search(state: &AppState, identity: &mut Identity, q: &str, locales: &[String]) -> Result<Value, StatusCode> {
    let view = view(state, identity, locales).await?;
    let needle = q.trim().to_lowercase();
    let mut hits = Vec::new();
    if needle.is_empty() {
        return Ok(json!({ "hits": hits }));
    }
    'all: for source in &view.sources {
        for m in source.manuals.manuals.iter().filter(|m| view.visible(&m.pages)) {
            let shown = view.manual(source, m);
            for chunk in &shown.chunks {
                if let Some(snippet) = snippet(&format!("{}\n{}", chunk.heading, chunk.markdown), &needle) {
                    hits.push(json!({ "kind": "manual", "plugin": source.plugin, "slug": m.slug, "title": shown.title, "snippet": snippet, "anchor": chunk.anchor }));
                    if hits.len() >= MAX_HITS {
                        break 'all;
                    }
                }
            }
        }
        for t in source.manuals.glossary.iter().filter(|t| view.visible(&t.pages)) {
            let shown = view.term(source, t);
            let text = format!("{} {} {}", shown.term, shown.aliases.join(" "), shown.definition_html);
            if text.to_lowercase().contains(&needle) {
                hits.push(json!({ "kind": "term", "plugin": source.plugin, "id": t.id, "title": shown.term, "snippet": shown.term, "anchor": t.id }));
                if hits.len() >= MAX_HITS {
                    break 'all;
                }
            }
        }
    }
    Ok(json!({ "hits": hits }))
}

/// About 160 characters of `text` around the first match of `needle` (already lower case).
fn snippet(text: &str, needle: &str) -> Option<String> {
    let at = text.to_lowercase().find(needle)?;
    let mut start = at.saturating_sub(60).min(text.len());
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let snippet: String = text[start..].chars().take(160).collect();
    Some(snippet.split_whitespace().collect::<Vec<_>>().join(" "))
}

// ---------------------------------------------------------------------------------------------------------------
// HTTP.

#[derive(Deserialize)]
struct RouteQuery {
    route: Option<String>,
}

#[derive(Deserialize)]
struct SearchQuery {
    q: Option<String>,
}

fn answer(result: Result<Value, StatusCode>) -> Response {
    let mut response = match result {
        Ok(body) => Json(body).into_response(),
        Err(status) => {
            let message = match status {
                StatusCode::NOT_FOUND => "not found",
                StatusCode::UNAUTHORIZED => "not authenticated",
                StatusCode::FORBIDDEN => "not a member of this organization",
                _ => "manuals unavailable",
            };
            (status, Json(json!({ "error": message }))).into_response()
        }
    };
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store, private"));
    response
}

/// Who is asking, and the languages to answer in.
async fn caller(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<(Identity, Vec<String>), Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = identify(state, headers, peer_ip, uri).await.map_err(|error| {
        let (status, message) = error.http();
        (status, Json(json!({ "error": message }))).into_response()
    })?;
    let locales = locale_chain(&state.config, &identity, headers);
    Ok((identity, locales))
}

async fn get_for_route(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Query(query): Query<RouteQuery>,
) -> Response {
    let (mut identity, locales) = match caller(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let route = query.route.unwrap_or_default();
    answer(for_route(&state, &mut identity, &route, &locales).await)
}

async fn get_library(State(state): State<AppState>, peer: Option<Extension<ConnectInfo<SocketAddr>>>, headers: HeaderMap, uri: Uri) -> Response {
    let (mut identity, locales) = match caller(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    answer(library(&state, &mut identity, &locales).await)
}

async fn get_manual(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path((plugin, slug)): Path<(String, String)>,
) -> Response {
    let (mut identity, locales) = match caller(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    answer(manual(&state, &mut identity, &plugin, &slug, &locales).await)
}

async fn get_glossary(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Query(query): Query<RouteQuery>,
) -> Response {
    let (mut identity, locales) = match caller(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    answer(glossary(&state, &mut identity, query.route.as_deref(), &locales).await)
}

async fn get_search(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Query(query): Query<SearchQuery>,
) -> Response {
    let (mut identity, locales) = match caller(&state, peer, &headers, &uri).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    answer(search(&state, &mut identity, query.q.as_deref().unwrap_or(""), &locales).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_manuals_build_and_name_only_kernel_screens() {
        let built = build_kernel().unwrap_or_else(|e| panic!("kernel manuals: {e:?}"));
        let slugs: Vec<&str> = built.manuals.iter().map(|m| m.slug.as_str()).collect();
        for want in ["apps", "profile", "users", "roles", "organization_settings"] {
            assert!(slugs.contains(&want), "{want} missing: {slugs:?}");
        }
        let pages = built.manuals.iter().flat_map(|m| &m.pages).chain(built.glossary.iter().flat_map(|t| &t.pages));
        for page in pages {
            assert!(RoutePattern::parse(page).is_ok() && screen_for(page).is_some(), "`{page}` is not a kernel screen");
        }
        assert_eq!(kernel_manuals().plugin, KERNEL);
    }

    #[test]
    fn snippets_sit_around_the_match() {
        let text = format!("{} needle here", "x ".repeat(100));
        let s = snippet(&text, "needle").unwrap();
        assert!(s.contains("needle here") && s.len() <= 160, "{s}");
        assert_eq!(snippet("Café crème", "crème").as_deref(), Some("Café crème"));
        assert!(snippet("abc", "z").is_none());
    }
}
