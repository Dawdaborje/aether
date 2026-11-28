//! `GET /api/ui/theme` and `GET /api/ui/themes`.
//!
//! The theme is the active theme of the caller's organization: the one an
//! installed theme plugin brought with it (colours, the layout component that
//! renders the app, and its navigation). When the organization cannot be
//! determined (a login page with no tenancy configured, say) or has no theme,
//! the built-in default theme is served so the app always renders.

use std::net::SocketAddr;

use aether_web::api::theme::default_theme;
use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use surrealdb::types::SurrealValue;

use aether_core::access::identity::{IdentityError, identify, with_retry_after};
use aether_core::plugin_manager::theme_overrides;
use aether_core::state::{AppState, Databases};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/theme", get(get_theme))
        .route("/api/ui/themes", get(list_themes))
        .route("/api/ui/themes/active", post(activate_theme))
}

#[derive(Debug, Deserialize, SurrealValue)]
struct ActiveTheme {
    color_mode: Option<String>,
    name: Option<String>,
    label: Option<String>,
    tokens: Option<Value>,
    layout: Option<String>,
    error_pages: Option<String>,
    nav: Option<Value>,
    layout_def: Option<Value>,
    error_pages_def: Option<Value>,
    shell: Option<Value>,
    plugin_name: Option<String>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct ThemeListRow {
    name: String,
    label: String,
    is_system: bool,
    layout: Option<String>,
    tokens: Option<Value>,
}

/// A few light-mode colours, enough to draw a preview swatch of a theme.
fn preview(tokens: Option<&Value>) -> Value {
    let light = tokens.and_then(|tokens| tokens.get("light"));
    let pick = |key: &str| {
        light
            .and_then(|light| light.get(key))
            .cloned()
            .unwrap_or(Value::Null)
    };
    json!({
        "background": pick("background"),
        "foreground": pick("foreground"),
        "primary": pick("primary"),
        "sidebar": pick("sidebar"),
    })
}

/// The organization's database session, or the response to send when it is unavailable.
pub(crate) async fn org_session(state: &Databases, org_db: &str) -> Result<aether_core::state::Db, Response> {
    state.org(org_db).await.map_err(|error| {
        log::error!("theme: organization `{org_db}`: {error}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "database error" })),
        )
            .into_response()
    })
}

/// The only organization of this instance, when there is exactly one: whom an anonymous visitor
/// can be shown (the sign-in screen).
async fn only_organization(state: &AppState) -> Option<String> {
    let names = match state.cache.warm_get_org_databases() {
        Ok(Some(names)) => names,
        _ => aether_core::access::org_databases::refresh(state).await.ok()?,
    };
    match names.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

fn fallback() -> Response {
    Json(json!(default_theme("fallback"))).into_response()
}

async fn get_theme(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let mut chain = None;
    let (org_name, request_id) = match identify(&state, &headers, peer_ip, &uri).await {
        Ok(identity) => {
            chain = Some(aether_core::pages_api::locale_chain(&state.config, &identity, &headers));
            (identity.org_db.clone(), identity.audit.request_id.clone())
        }
        Err(IdentityError::RateLimited) => {
            return with_retry_after(
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({ "error": "too many requests" })),
                )
                    .into_response(),
            );
        }
        Err(IdentityError::Database(error)) => {
            log::error!("theme request: {error}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "database error" })),
            )
                .into_response();
        }
        // No organization the caller is in or names. An instance with exactly one organization
        // shows that organization's look (its sign-in screen included); otherwise the default.
        Err(error) => match only_organization(&state).await {
            Some(db) => (db, String::from("-")),
            None => {
                log::debug!("theme request: serving the fallback theme ({error})");
                return fallback();
            }
        },
    };

    // Someone not signed in yet: the languages their browser asks for, then the server's.
    let chain = chain.unwrap_or_else(|| {
        let accepted = headers
            .get(axum::http::header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok())
            .map(aether_localization::parse_accept_language)
            .unwrap_or_default();
        let mut sources: Vec<Option<&str>> = accepted.iter().map(|locale| Some(locale.as_str())).collect();
        sources.push(Some(state.config.i18n.default_locale.as_str()));
        aether_localization::fallback_chain(&sources)
    });

    if let Ok(Some(cached)) = state.cache.warm_get_theme_json(&org_name) {
        if cached.is_null() {
            return fallback();
        }
        return Json(translated(&state, &org_name, cached, &chain).await).into_response();
    }

    match organization_theme(&state, &org_name, &request_id, Override::Published).await {
        Ok(Some(body)) => {
            let _ = state.cache.warm_set_theme_json(&org_name, &body);
            Json(translated(&state, &org_name, body, &chain).await).into_response()
        }
        Ok(None) => {
            let _ = state.cache.warm_set_theme_json(&org_name, &Value::Null);
            fallback()
        }
        Err(response) => response,
    }
}

/// Which theme edit [`organization_theme`] merges over the theme's tokens.
pub(crate) enum Override<'a> {
    /// The organization's published edit, if any.
    Published,
    /// This one (the editor's preview of a draft).
    Given(&'a Value),
}

/// The organization's published theme edit for `theme`, or `None`.
pub(crate) async fn published_override(
    org_db: &aether_core::state::Db,
    theme: &str,
) -> Result<Option<Value>, surrealdb::Error> {
    let mut response = org_db
        .query("SELECT VALUE published FROM ui_theme_overrides WHERE theme = $theme LIMIT 1;")
        .bind(("theme", theme.to_string()))
        .await?
        .check()?;
    let found: Vec<Option<Value>> = response.take(0)?;
    Ok(found.into_iter().next().flatten())
}

/// `tokens` with `edit` applied; a part of the edit that no longer passes the theme checks is
/// left out and logged.
fn with_edit(tokens: &Value, edit: Option<&Value>, org_name: &str, theme: &str) -> Value {
    let Some(edit) = edit else {
        return tokens.clone();
    };
    let (merged, dropped) = theme_overrides::apply(tokens, edit);
    if !dropped.is_empty() {
        log::warn!(
            "theme edit of `{theme}` in `{org_name}`: skipped {} (no longer valid for the theme)",
            dropped.join(", ")
        );
    }
    merged
}

/// What `GET /api/ui/theme` answers for `org_name`, with the edit `edit` merged in. `None` means
/// the built-in default, unedited (the caller serves [`fallback`]).
pub(crate) async fn organization_theme(
    state: &AppState,
    org_name: &str,
    request_id: &str,
    edit: Override<'_>,
) -> Result<Option<Value>, Response> {
    let database_error = || {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "database error" })),
        )
            .into_response()
    };
    let org_db = org_session(state.databases(), org_name).await?;
    let found = org_db
        .query(
            "SELECT color_mode, \
                    active_theme.name AS name, active_theme.label AS label, \
                    active_theme.tokens AS tokens, active_theme.layout AS layout, \
                    active_theme.error_pages AS error_pages, \
                    active_theme.nav AS nav, \
                    active_theme.layout_def AS layout_def, \
                    active_theme.error_pages_def AS error_pages_def, \
                    active_theme.shell AS shell, \
                    active_theme.plugin_name AS plugin_name \
             FROM ui_theme_config LIMIT 1;",
        )
        .await
        .and_then(|response| response.check());
    let mut response = match found {
        Ok(response) => response,
        Err(error) => {
            log::error!("theme lookup in `{org_name}`: {error}");
            return Err(database_error());
        }
    };
    let rows: Vec<ActiveTheme> = match response.take(0) {
        Ok(rows) => rows,
        Err(error) => {
            log::error!("theme decode in `{org_name}`: {error}");
            return Err(database_error());
        }
    };

    let Some(ActiveTheme {
        color_mode,
        name: Some(name),
        label,
        tokens: Some(tokens),
        layout,
        error_pages,
        nav,
        layout_def,
        error_pages_def,
        shell,
        plugin_name,
    }) = rows.into_iter().next()
    else {
        // No theme plugin is active: the built-in default, edited if the organization edited it.
        let edit = match edit {
            Override::Given(edit) => Some(edit.clone()),
            Override::Published => match published_override(&org_db, theme_overrides::BUILTIN_KEY).await {
                Ok(edit) => edit,
                Err(error) => {
                    log::error!("theme edit lookup in `{org_name}`: {error}");
                    return Err(database_error());
                }
            },
        };
        let Some(edit) = edit.filter(|edit| edit.as_object().is_some_and(|map| !map.is_empty())) else {
            log::debug!("{request_id} organization `{org_name}` has no active theme; serving the fallback");
            return Ok(None);
        };
        let mut body = json!(default_theme("organization"));
        body["tokens"] = with_edit(&body["tokens"], Some(&edit), org_name, theme_overrides::BUILTIN_KEY);
        return Ok(Some(body));
    };

    let edit = match edit {
        Override::Given(edit) => Some(edit.clone()),
        Override::Published => match published_override(&org_db, &name).await {
            Ok(edit) => edit,
            Err(error) => {
                log::error!("theme edit lookup in `{org_name}`: {error}");
                return Err(database_error());
            }
        },
    };
    log::debug!("{request_id} theme `{name}` for organization `{org_name}`");
    Ok(Some(json!({
        "name": name,
        "label": label.unwrap_or_else(|| name.clone()),
        "color_mode": color_mode.unwrap_or_else(|| "system".to_string()),
        "source": "organization",
        "tokens": with_edit(&tokens, edit.as_ref(), org_name, &name),
        "layout": layout.unwrap_or_else(|| "default".to_string()),
        "error_pages": error_pages.unwrap_or_else(|| "default".to_string()),
        "nav": nav,
        "layout_def": layout_def,
        "error_pages_def": error_pages_def,
        "shell": shell.map(|shell| resolve_shell_assets(shell, plugin_name.as_deref())),
        // The theme plugin, whose text catalog translates its sign-in screens.
        "plugin": plugin_name,
    })))
}

/// Turn `assets/…` references in a theme's branding into URLs the browser can load:
/// the theme plugin's asset route. https URLs are left as they are; an asset of a
/// theme with no plugin behind it cannot be served and is dropped.
fn resolve_shell_assets(mut shell: Value, plugin: Option<&str>) -> Value {
    resolve_screen_images(&mut shell, plugin);
    let Some(branding) = shell.get_mut("branding").and_then(Value::as_object_mut) else {
        return shell;
    };
    for key in ["logo", "favicon"] {
        let Some(reference) = branding.get(key).and_then(Value::as_str) else {
            continue;
        };
        match (reference.strip_prefix("assets/"), plugin) {
            (None, _) => {}
            (Some(path), Some(plugin)) => {
                let url = format!("/api/ui/plugins/{plugin}/assets/{path}");
                branding.insert(key.to_string(), Value::String(url));
            }
            (Some(_), None) => {
                branding.remove(key);
            }
        }
    }
    shell
}

/// A sign-in screen's `<image src="assets/…">` becomes the plugin's asset route; an image of a
/// theme with no plugin behind it cannot be served and loses its `src`.
fn resolve_screen_images(shell: &mut Value, plugin: Option<&str>) {
    let Some(screens) = shell.get_mut("screens").and_then(Value::as_object_mut) else {
        return;
    };
    for screen in screens.values_mut() {
        resolve_background(screen, plugin);
        for part in ["aside", "main"] {
            if let Some(panel) = screen.get_mut(part) {
                resolve_background(panel, plugin);
                resolve_blocks(panel, plugin);
            }
        }
    }
}

/// An asset reference as a URL the browser can load, or `None` when no plugin serves it.
fn asset_url(reference: &str, plugin: Option<&str>) -> Option<String> {
    match (reference.strip_prefix("assets/"), plugin) {
        (None, _) => Some(reference.to_string()),
        (Some(path), Some(plugin)) => Some(format!("/api/ui/plugins/{plugin}/assets/{path}")),
        (Some(_), None) => None,
    }
}

fn resolve_background(object: &mut Value, plugin: Option<&str>) {
    let Some(object) = object.as_object_mut() else { return };
    if let Some(reference) = object.get("background").and_then(Value::as_str) {
        match asset_url(reference, plugin) {
            Some(url) => object.insert("background".into(), Value::String(url)),
            None => object.remove("background"),
        };
    }
}

/// The blocks of a panel or container: image sources and section backgrounds, at any depth. An
/// image that cannot be served is left out.
fn resolve_blocks(holder: &mut Value, plugin: Option<&str>) {
    let Some(blocks) = holder.get_mut("blocks").and_then(Value::as_array_mut) else {
        return;
    };
    blocks.retain_mut(|block| {
        if let Some(props) = block.get_mut("props") {
            resolve_background(props, plugin);
            if let Some(src) = props.get("src").and_then(Value::as_str) {
                match asset_url(src, plugin) {
                    Some(url) => props["src"] = Value::String(url),
                    None => return false,
                }
            }
        }
        resolve_blocks(block, plugin);
        true
    });
}

/// The theme reply with its sign-in screens in the reader's language. Without screens, or when the
/// catalogs cannot be read, it is returned as it is (the screens keep their own words).
async fn translated(state: &AppState, org_name: &str, mut body: Value, chain: &[String]) -> Value {
    if body.get("shell").and_then(|shell| shell.get("screens")).is_none() {
        return body;
    }
    let translator = async {
        let org = state.org(org_name).await?;
        let installed = aether_core::plugin_manager::installed::list_cached(&state.cache, org_name, &org).await?;
        let installed = aether_core::plugin_manager::installed::enabled_pairs(&installed);
        let core = state.core().await?;
        aether_core::plugin_manager::i18n::translator_for_cached(Some(&state.cache), &core, &installed).await
    };
    match translator.await {
        Ok(translator) => translate_screens(&mut body, &translator, chain),
        Err(error) => log::warn!("sign-in screen text not translated: {error}"),
    }
    body
}

/// Put the screens' `%key%` text into the reader's language, from the theme plugin's catalog
/// (`body.plugin`). Done per request: the theme reply is cached for every reader.
fn translate_screens(body: &mut Value, translator: &aether_localization::Translator, chain: &[String]) {
    let Some(plugin) = body.get("plugin").and_then(Value::as_str).map(str::to_string) else {
        return;
    };
    if let Some(screens) = body.get_mut("shell").and_then(|shell| shell.get_mut("screens")) {
        aether_localization::resolve_tree(screens, &plugin, translator, chain);
    }
}

async fn list_themes(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = match identify(&state, &headers, peer_ip, &uri).await {
        Ok(identity) => identity,
        Err(IdentityError::RateLimited) => {
            return with_retry_after(
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({ "error": "too many requests" })),
                )
                    .into_response(),
            );
        }
        Err(_) => {
            return Json(json!({ "themes": [], "active": null, "source": "fallback" }))
                .into_response();
        }
    };

    let org_db = match org_session(state.databases(), &identity.org_db).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let listed = org_db
        .query(
            "SELECT name, label, is_system, layout, tokens FROM ui_themes ORDER BY name; \
             SELECT VALUE active_theme.name FROM ui_theme_config LIMIT 1;",
        )
        .await
        .and_then(|response| response.check());
    let mut response = match listed {
        Ok(response) => response,
        Err(error) => {
            log::error!("theme list in `{}`: {error}", identity.org_db);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "database error" })),
            )
                .into_response();
        }
    };
    let themes: Vec<ThemeListRow> = response.take(0).unwrap_or_default();
    let active: Vec<String> = response.take(1).unwrap_or_default();
    Json(json!({
        "themes": themes
            .into_iter()
            .map(|row| json!({
                "name": row.name,
                "label": row.label,
                "is_system": row.is_system,
                "layout": row.layout.unwrap_or_else(|| "default".to_string()),
                "preview": preview(row.tokens.as_ref()),
            }))
            .collect::<Vec<_>>(),
        // `null`: no theme is active, so the built-in default is.
        "active": active.into_iter().next(),
        "source": "organization",
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct ActivateBody {
    /// The theme to activate, or `null` to go back to the built-in default.
    name: Option<String>,
}

/// `POST /api/ui/themes/active` `{ "name": "ocean" }`: make an installed theme
/// the organization's active one; `{ "name": null }` returns to the built-in
/// default. Developers only.
async fn activate_theme(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<ActivateBody>,
) -> Response {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = match identify(&state, &headers, peer_ip, &uri).await {
        Ok(identity) => identity,
        Err(error) => {
            if matches!(error, IdentityError::Database(_) | IdentityError::Audit(_)) {
                log::error!("theme activation identity: {error}");
            }
            let (status, message) = error.http();
            return with_retry_after((status, Json(json!({ "error": message }))).into_response());
        }
    };
    let is_developer = identity
        .session
        .as_ref()
        .is_some_and(|session| session.user.is_super_user);
    if !is_developer {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "developer access required" })),
        )
            .into_response();
    }

    use aether_core::plugin_manager::catalog::{CatalogError, activate_theme as activate};
    let Some(name) = body.name else {
        let cleared = async {
            let org = state.org(&identity.org_db).await?;
            org.query("DELETE ui_theme_config;").await?.check()?;
            Ok::<(), surrealdb::Error>(())
        }
        .await;
        return match cleared {
            Ok(()) => {
                crate::plugins_changed(&state, &identity.org_db);
                log::info!(
                    "{} organization `{}` returned to the built-in theme",
                    identity.audit.request_id,
                    identity.org_db
                );
                Json(json!({ "ok": true, "active": null })).into_response()
            }
            Err(error) => {
                log::error!("clearing the theme of `{}`: {error}", identity.org_db);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": "database error" })),
                )
                    .into_response()
            }
        };
    };
    match activate(
        &state.fresh_session(),
        &state.namespace,
        &identity.org_db,
        &name,
    )
    .await
    {
        Ok(()) => {
            crate::plugins_changed(&state, &identity.org_db);
            log::info!(
                "{} theme `{name}` activated for organization `{}`",
                identity.audit.request_id,
                identity.org_db
            );
            Json(json!({ "ok": true, "active": name })).into_response()
        }
        Err(CatalogError::ThemeNotInstalled(name)) => (
            StatusCode::NOT_FOUND,
            Json(
                json!({ "error": format!("theme `{name}` is not installed in this organization") }),
            ),
        )
            .into_response(),
        Err(error) => {
            log::error!("theme activation in `{}`: {error}", identity.org_db);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "database error" })),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branding_assets_point_at_the_theme_plugin() {
        let shell = json!({ "branding": {
            "logo": "assets/brand/logo.svg",
            "favicon": "https://cdn.example/fav.ico",
            "product_name": "Sea"
        } });
        let resolved = resolve_shell_assets(shell.clone(), Some("sea_theme"));
        assert_eq!(
            resolved["branding"]["logo"],
            "/api/ui/plugins/sea_theme/assets/brand/logo.svg"
        );
        assert_eq!(
            resolved["branding"]["favicon"],
            "https://cdn.example/fav.ico"
        );

        let orphan = resolve_shell_assets(shell, None);
        assert!(orphan["branding"].get("logo").is_none());
        assert_eq!(orphan["branding"]["product_name"], "Sea");
    }

    #[test]
    fn screen_images_and_backgrounds_resolve_at_any_depth() {
        let shell = json!({ "screens": { "login": {
            "name": "login", "layout": "overlay", "background": "assets/bg.jpg",
            "aside": { "background": "https://cdn.example/a.png", "blocks": [] },
            "main": { "background": "assets/main.png", "blocks": [
                { "type": "card", "blocks": [
                    { "type": "section", "props": { "background": "assets/s.png" }, "blocks": [
                        { "type": "image", "props": { "src": "assets/logo.svg" } },
                        { "type": "text", "props": { "text": "kept" } }
                    ] }
                ] }
            ] }
        } } });
        let resolved = resolve_shell_assets(shell.clone(), Some("sea"));
        let login = &resolved["screens"]["login"];
        assert_eq!(login["background"], "/api/ui/plugins/sea/assets/bg.jpg");
        assert_eq!(login["aside"]["background"], "https://cdn.example/a.png");
        assert_eq!(login["main"]["background"], "/api/ui/plugins/sea/assets/main.png");
        let section = &login["main"]["blocks"][0]["blocks"][0];
        assert_eq!(section["props"]["background"], "/api/ui/plugins/sea/assets/s.png");
        assert_eq!(section["blocks"][0]["props"]["src"], "/api/ui/plugins/sea/assets/logo.svg");

        // With no plugin to serve them, assets go: the image block and the background settings.
        let orphan = resolve_shell_assets(shell, None);
        let login = &orphan["screens"]["login"];
        assert!(login.get("background").is_none());
        assert!(login["main"].get("background").is_none());
        let section = &login["main"]["blocks"][0]["blocks"][0];
        assert!(section["props"].get("background").is_none());
        assert_eq!(section["blocks"].as_array().map(Vec::len), Some(1));
        assert_eq!(section["blocks"][0]["props"]["text"], "kept");
    }

    #[test]
    fn screen_text_is_translated_with_the_theme_plugins_catalog() {
        let catalogs = aether_localization::Catalogs::from_files(
            "en",
            [("en", r#"{"sign_in": "Sign in", "hello": "Hello"}"#), ("fr", r#"{"sign_in": "Connexion"}"#)],
        )
        .unwrap();
        let mut translator = aether_localization::Translator::new();
        translator.add_plugin("sea", &catalogs);
        let mut body = json!({ "plugin": "sea", "shell": { "screens": { "login": { "main": { "blocks": [
            { "type": "card", "blocks": [ { "type": "heading", "props": { "text": "%sign_in%" } } ] },
            { "type": "text", "props": { "text": "%hello%" } },
            { "type": "link", "props": { "label": "Plain words", "href": "/register" } }
        ] } } } } });
        translate_screens(&mut body, &translator, &aether_localization::fallback_chain(&[Some("fr-FR")]));
        let blocks = &body["shell"]["screens"]["login"]["main"]["blocks"];
        assert_eq!(blocks[0]["blocks"][0]["props"]["text"], "Connexion");
        assert_eq!(blocks[1]["props"]["text"], "Hello", "falls back to the theme's default language");
        assert_eq!(blocks[2]["props"]["label"], "Plain words");
    }
}
