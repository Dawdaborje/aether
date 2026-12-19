//! `GET /api/ui/pages/{route}`: serve a plugin page to the web app.
//!
//! The page is looked up among the plugins installed (and enabled) in the
//! caller's organization. A page marked `public="true"` is served to anyone,
//! issuing an anonymous visitor identity on first contact; any other page needs
//! a logged-in member. Every outcome, including refusals, is recorded in
//! `page_visits`; if that record cannot be written the request fails.

use std::{collections::BTreeMap, net::SocketAddr};

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::{Value, json};
use surrealdb::types::SurrealValue;

use crate::access::{
    audit::{Actor, PageVisit, record_page_visit},
    identity::{
        Identity, IdentityError, ensure_visitor, identify, with_retry_after, with_visitor_cookie,
    },
};
use crate::overlay_store;
use crate::plugin_manager::components::{
    collect_uses, expand_tree, registry_for_versions, wrap_page_tree,
};
use crate::plugin_manager::field_hints;
use crate::plugin_manager::installed;
use crate::plugin_manager::overlays::{self, Context as OverlayContext, ModelInfo};
use crate::plugin_manager::page_patch;
use crate::plugin_manager::pages::RoutePattern;
use crate::plugin_manager::surface;
use crate::org_admin::{MemberPermissions, member_permissions};
use crate::state::AppState;
use crate::system_screens::Gate;

pub(crate) const MAX_ROUTE_BYTES: usize = 200;

/// Mounted at the router root; the paths are spelled out because the web app
/// requests the root page as `/api/ui/pages/` (empty slug).
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/list-records", axum::routing::post(list_records))
        .route("/api/ui/pages", get(get_root_page))
        .route("/api/ui/pages/", get(get_root_page))
        .route("/api/ui/pages/{*slug}", get(get_page))
}

#[derive(Debug, Deserialize, SurrealValue)]
struct InstalledRow {
    plugin_name: String,
    version: String,
}

#[derive(Debug, Deserialize, SurrealValue)]
pub(crate) struct PageRow {
    /// The page's route as declared (a pattern such as `/chat/{channel}` or a literal path).
    pub(crate) route: String,
    pub(crate) title: String,
    pub(crate) is_public: bool,
    /// The layout the page asks for, overriding the theme's.
    layout: Option<String>,
    /// Content layout component; expanded into the page body before serve.
    #[serde(default)]
    wrap: Option<String>,
    /// Roles that may open this page (OR). Empty = any member.
    #[serde(default)]
    pub(crate) required_roles: Option<Vec<String>>,
    component_tree: Value,
    pub(crate) plugin_name: String,
    pub(crate) plugin_version: String,
}

impl PageRow {
    pub(crate) fn from_warm(page: &surface::WarmPage) -> Self {
        Self {
            route: page.route.clone(),
            title: page.title.clone(),
            is_public: page.is_public,
            layout: page.layout.clone(),
            wrap: page.wrap.clone(),
            required_roles: page.required_roles.clone(),
            component_tree: page.component_tree.clone(),
            plugin_name: page.plugin_name.clone(),
            plugin_version: page.plugin_version.clone(),
        }
    }
}

/// Everything needed to answer "may this caller open this page?", fetched once per request. Pages and manuals
/// both ask here, so the two can never disagree.
pub(crate) struct PageAccess {
    /// The signed-in member, if any. `identify` has already downgraded users who do not belong to the organization.
    user: Option<String>,
    /// Super users open `SuperUser` and `Developer` screens; everything else needs roles like anyone.
    is_super_user: bool,
    user_roles: Vec<String>,
    /// Every role defined in the organization (a page that names no roles needs one of its own plugin's).
    org_roles: Vec<String>,
    /// What the member may do in the organization, for kernel screens; `None` when not loaded ([`Self::for_pages`]).
    flags: Option<MemberPermissions>,
}

impl PageAccess {
    /// Roles and the kernel-screen flags (the same computation `/api/auth/me` reports).
    pub(crate) async fn for_identity(state: &AppState, identity: &Identity) -> Result<Self, Refusal> {
        let mut access = Self::for_pages(state, identity).await?;
        if let Some(user) = &access.user {
            let (core, org) = tokio::try_join!(state.core(), state.org(&identity.org_db))
                .map_err(|error| internal("databases for member permissions", error))?;
            let flags = member_permissions(&state.cache, &core, &org, &identity.org_db, user)
                .await
                .map_err(|error| internal("member permissions", error))?;
            access.flags = Some(flags);
        }
        Ok(access)
    }

    /// Roles only: what [`Self::may_open`] needs. The page path uses it, so serving a page does not pay for the
    /// screen flags; [`Self::may_open_screen`] then opens only `Member` screens, and a super user's.
    pub(crate) async fn for_pages(state: &AppState, identity: &Identity) -> Result<Self, Refusal> {
        let user = match &identity.actor {
            Actor::User(user_id) => Some(user_id.clone()),
            _ => None,
        };
        let is_super_user = identity
            .session
            .as_ref()
            .map(|session| session.user.is_super_user)
            .unwrap_or(false);
        let mut access = Self { user, is_super_user, user_roles: Vec::new(), org_roles: Vec::new(), flags: None };
        if let Some(user_id) = &access.user {
            let org_db = state
                .org(&identity.org_db)
                .await
                .map_err(|error| internal("organization for page roles", error))?;
            access.user_roles = crate::plugin_manager::api::effective_roles(state, &identity.org_db, &org_db, user_id)
                .await
                .map_err(|error| internal("page roles", error))?;
            access.org_roles = crate::roles::all_names(&org_db)
                .await
                .map_err(|error| internal("organization roles", error))?;
        }
        Ok(access)
    }

    /// A public page: anyone. Otherwise a signed-in member who holds the roles the page needs
    /// (a page that names no roles needs a role of its own plugin, when the plugin offers any).
    pub(crate) fn may_open(&self, page: &PageRow) -> bool {
        if page.is_public {
            return true;
        }
        let required = page.required_roles.as_deref().unwrap_or(&[]);
        self.user.is_some()
            && crate::roles::allows_in_plugin(&self.user_roles, required, &page.plugin_name, &self.org_roles)
    }

    /// A kernel screen; see [`crate::system_screens::SCREENS`].
    pub(crate) fn may_open_screen(&self, gate: Gate) -> bool {
        if self.user.is_none() {
            return false;
        }
        let has = |flag: fn(&MemberPermissions) -> bool| self.flags.as_ref().is_some_and(flag);
        match gate {
            Gate::Member => true,
            Gate::ManageUsers => has(|p| p.can_manage_users),
            Gate::ManageRoles => has(|p| p.can_manage_roles),
            Gate::Developer => self.is_super_user || has(|p| p.is_org_developer),
            Gate::ManageOrg => has(|p| p.can_manage_org),
            Gate::SuperUser => self.is_super_user,
        }
    }
}

#[derive(Debug, Deserialize)]
struct ListRecords {
    /// The address of the page showing the list.
    route: String,
    /// The plugin of that list (a contributed tab's is not the page's).
    plugin: String,
    model: String,
    /// `filter`, `q`, `fields`, `order`, `limit`, `offset`: as `db::search` takes them.
    #[serde(flatten)]
    search: serde_json::Map<String, Value>,
}

/// Whether `tree` has a `<view type="list">` of `model` that names no `source`.
fn declares_model_list(tree: &Value, model: &str, inherited: Option<&str>) -> bool {
    let own = tree["model"].as_str().filter(|name| !name.is_empty()).or(inherited);
    let list = tree["type"] == "list" || (tree["type"] == "view" && matches!(tree["viewType"].as_str(), None | Some("list")));
    if list && own == Some(model) && tree["source"].as_str().is_none_or(str::is_empty) {
        return true;
    }
    tree["children"]
        .as_array()
        .is_some_and(|children| children.iter().any(|child| declares_model_list(child, model, own)))
}

/// `POST /api/ui/list-records`: the rows of a list that has a `model` and no `source`. It is `db::search` in the
/// context of the page's plugin and as the person, so the plugin's grants, the model's rules and the company apply.
/// Answered only for a page the person may open and that declares such a list: nothing else becomes readable.
// shortcut: a list that reaches the page through `<use component>` is not found; declare it on the page.
async fn list_records(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    axum::Json(body): axum::Json<ListRecords>,
) -> Response {
    let refuse = |status: StatusCode, message: &str| (status, axum::Json(json!({ "error": message }))).into_response();
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let mut identity = match identify(&state, &headers, peer_ip, &uri).await {
        Ok(identity) => identity,
        Err(error) => {
            let (status, message) = error.http();
            return refuse(status, message);
        }
    };
    let Actor::User(user) = identity.actor.clone() else {
        return refuse(StatusCode::UNAUTHORIZED, "not authenticated");
    };
    let mut found = match resolve(&state, &mut identity, &body.route).await {
        Ok(found) => found,
        Err(refusal) => return refuse(refusal.status, "page not found"),
    };
    let tabs = permitted_contributions(&state, &identity, &mut found).await;
    let declared = std::iter::once(&found.page)
        .chain(&tabs)
        .any(|page| page.plugin_name == body.plugin && declares_model_list(&page.component_tree, &body.model, None));
    if !declared {
        return refuse(StatusCode::NOT_FOUND, "this page has no such list");
    }
    let request = &identity.audit.request_id;
    let loaded = crate::plugin_manager::api::host_for_user(&state, &identity.org_db, &user, &body.plugin, "records:list", request).await;
    let (plugin, person) = match loaded {
        Ok(loaded) => loaded,
        Err(error) => {
            let status = StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            return refuse(status, &error.message);
        }
    };
    let mut payload = serde_json::Map::new();
    for key in ["filter", "q", "fields", "order", "limit", "offset"] {
        if let Some(value) = body.search.get(key) {
            payload.insert(key.into(), value.clone());
        }
    }
    // The model's own order, else newest first.
    payload.entry("order").or_insert_with(|| {
        let sort = plugin.models.iter().find(|model| model.name == body.model).and_then(|model| model.view.as_ref()?.sort.first());
        json!(sort.map_or_else(
            || "-id".to_string(),
            |key| if key.dir.as_deref() == Some("desc") { format!("-{}", key.field) } else { key.field.clone() },
        ))
    });
    payload.insert("model".into(), json!(body.model));
    match crate::kernel::kernel_command(&person, "db::search", Value::Object(payload)).await {
        Ok(mut reply) => axum::Json(reply["data"].take()).into_response(),
        Err(error) => {
            log::warn!("list of `{}.{}`: {error}", body.plugin, body.model);
            refuse(StatusCode::BAD_REQUEST, &error.to_string())
        }
    }
}

async fn get_root_page(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    jar: CookieJar,
) -> Response {
    serve_page(state.0, peer, headers, uri, jar, "/".to_string()).await
}

async fn get_page(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    uri: Uri,
    jar: CookieJar,
) -> Response {
    let trimmed = slug.trim_matches('/');
    let route = if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("/{trimmed}")
    };
    serve_page(state, peer, headers, uri, jar, route).await
}

fn failure(jar: CookieJar, status: StatusCode, message: &str) -> Response {
    (status, jar, Json(json!({ "error": message }))).into_response()
}

async fn serve_page(
    state: AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    jar: CookieJar,
    route: String,
) -> Response {
    with_retry_after(serve_page_inner(state, peer, headers, uri, jar, route).await)
}

async fn serve_page_inner(
    state: AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    jar: CookieJar,
    route: String,
) -> Response {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let mut identity = match identify(&state, &headers, peer_ip, &uri).await {
        Ok(identity) => identity,
        Err(error) => {
            if matches!(error, IdentityError::Database(_) | IdentityError::Audit(_)) {
                log::error!("page request identity: {error}");
            }
            let (status, message) = error.http();
            return failure(jar, status, message);
        }
    };

    let outcome = resolve(&state, &mut identity, &route).await;
    // The audit row names the page's declared route (the pattern) and, as the
    // path, what was actually requested.
    let (status, plugin, matched_route) = match &outcome {
        Ok(found) => (
            StatusCode::OK,
            Some(found.page.plugin_name.as_str()),
            Some(found.page.route.as_str()),
        ),
        Err(refusal) => (
            refusal.status,
            refusal.plugin.as_deref(),
            refusal.route.as_deref(),
        ),
    };

    let recorded = async {
        let org = state.org(&identity.org_db).await?;
        record_page_visit(
            &org,
            &identity.audit,
            &PageVisit {
                plugin,
                route: matched_route,
                path: &route,
                method: "GET",
                status: status.as_u16(),
            },
        )
        .await
        .map_err(|error| surrealdb::Error::internal(error.to_string()))
    }
    .await;
    if let Err(error) = recorded {
        log::error!("page visit audit failed: {error}");
        return failure(jar, StatusCode::INTERNAL_SERVER_ERROR, "audit unavailable");
    }

    let jar = with_visitor_cookie(&state, &identity, jar);
    match outcome {
        Ok(mut found) => {
            let mut contributions = permitted_contributions(&state, &identity, &mut found).await;
            if let Err(error) =
                expand_page_components(&state, &identity, &mut found.page, &mut contributions).await
            {
                log::error!("page component expand: {error}");
                return failure(
                    jar,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "page could not be built",
                );
            }
            // Each tab is worded and typed by the plugin that wrote it, not by the page's.
            for tab in &mut contributions {
                if let Err(error) = add_field_hints(&state, tab).await {
                    log::warn!("tab field hints for `{}`: {error}", tab.route);
                }
                localize(&state, &identity, &headers, tab).await;
            }
            merge_contributions(&mut found.page.component_tree, contributions);
            // The organization's overlays, after the plugins' patches. A failure to read
            // them serves the page as the plugins built it.
            if let Err(error) = apply_overlays(&state, &identity, &mut found).await {
                log::warn!("overlays for `{}`: {error}", found.page.route);
            }
            // A page that fails to get model hints still works: its fields just keep
            // whatever `fieldType` the author wrote.
            if let Err(error) = add_field_hints(&state, &mut found.page).await {
                log::warn!("page field hints for `{}`: {error}", found.page.route);
            }
            let language = localize(&state, &identity, &headers, &mut found.page).await;
            let record = page_record(&state, &identity, &found.page, found.params.get("id")).await;
            (
                jar,
                Json(json!({
                    "route": found.page.route,
                    "path": route,
                    "params": found.params,
                    "record": record,
                    "locale": language.locale,
                    "dir": language.dir,
                    "title": found.page.title,
                    "source": found.page.plugin_name,
                    "plugin": found.page.plugin_name,
                    "version": found.page.plugin_version,
                    "public": found.page.is_public,
                    "layout": found.page.layout,
                    "page": found.page.component_tree,
                })),
            )
                .into_response()
        }
        Err(refusal) => failure(jar, refusal.status, refusal.message),
    }
}

/// The routes a contributed page says it extends (comma separated); `None` for an ordinary page.
pub(crate) fn extends_of(tree: &Value) -> Option<Vec<&str>> {
    let raw = tree.get("extends").and_then(Value::as_str)?;
    let targets: Vec<&str> = raw
        .split(',')
        .map(str::trim)
        .filter(|target| !target.is_empty())
        .collect();
    (!targets.is_empty()).then_some(targets)
}

/// The contributions this caller may see: those with `roles` they hold.
async fn permitted_contributions(
    state: &AppState,
    identity: &Identity,
    found: &mut Found,
) -> Vec<PageRow> {
    let all = std::mem::take(&mut found.contributions);
    if all.iter().all(|page| {
        page.required_roles
            .as_deref()
            .is_none_or(<[String]>::is_empty)
    }) {
        return all;
    }
    let Actor::User(user_id) = &identity.actor else {
        return Vec::new();
    };
    let roles = async {
        let org = state.org(&identity.org_db).await.ok()?;
        crate::plugin_manager::api::effective_roles(state, &identity.org_db, &org, user_id)
            .await
            .ok()
    }
    .await;
    let Some(roles) = roles else {
        return Vec::new();
    };
    all.into_iter()
        .filter(|page| {
            let required = page.required_roles.as_deref().unwrap_or(&[]);
            required.is_empty() || crate::roles::allows(&roles, required)
        })
        .collect()
}

/// Add each contribution to `tree` as a tab of its first notebook. When the page has no
/// notebook one is added to its first form view (or to the page itself). The tab carries
/// `plugin`, so the web app calls the contributing plugin's functions from inside it, and
/// `params`, which maps the page's route values onto the names that plugin expects.
fn merge_contributions(tree: &mut Value, mut contributions: Vec<PageRow>) {
    if contributions.is_empty() {
        return;
    }
    let order = |page: &PageRow| {
        page.component_tree
            .get("sort")
            .and_then(Value::as_str)
            .and_then(|sort| sort.parse::<i64>().ok())
            .unwrap_or(0)
    };
    contributions.sort_by(|a, b| {
        order(a)
            .cmp(&order(b))
            .then_with(|| a.plugin_name.cmp(&b.plugin_name))
            .then_with(|| a.title.cmp(&b.title))
    });
    // A contribution with `<xpath>` elements edits the page; any other adds a tab. The
    // edits go first, in the same order as tabs, so a tab sees the page as patched.
    let (patches, contributions): (Vec<PageRow>, Vec<PageRow>) = contributions
        .into_iter()
        .partition(|page| page_patch::is_patch(&page.component_tree));
    for patch in &patches {
        for problem in page_patch::apply(tree, &patch.component_tree) {
            log::warn!(
                "page patch `{}` of plugin `{}`: {problem}",
                patch.title,
                patch.plugin_name
            );
        }
    }
    if contributions.is_empty() {
        return;
    }
    // One plugin's content, scoped to that plugin: a tab of its own, or a `scope` inside a shared tab.
    let scoped = |page: &PageRow, kind: &str| {
        let mut node = serde_json::Map::new();
        node.insert("type".into(), json!(kind));
        node.insert("plugin".into(), json!(page.plugin_name));
        if let Some(params) = page.component_tree.get("params") {
            node.insert("params".into(), params.clone());
        }
        if let Some(children) = page.component_tree.get("children") {
            node.insert("children".into(), children.clone());
        }
        node
    };
    // Contributions with the same title share one tab, in the place of the first; each keeps its own plugin and
    // shows under its `section` heading. A title only one plugin uses is a tab of its own, as before.
    let mut groups: Vec<(String, Vec<PageRow>)> = Vec::new();
    for page in contributions {
        match groups.iter_mut().find(|(title, _)| *title == page.title) {
            Some((_, members)) => members.push(page),
            None => groups.push((page.title.clone(), vec![page])),
        }
    }
    let tabs: Vec<Value> = groups
        .into_iter()
        .map(|(title, members)| {
            let mut tab = if let [only] = members.as_slice() {
                scoped(only, "page")
            } else {
                let sections = members
                    .iter()
                    .map(|page| {
                        let mut section = scoped(page, "scope");
                        if let Some(heading) = page.component_tree.get("section") {
                            section.insert("title".into(), heading.clone());
                        }
                        Value::Object(section)
                    })
                    .collect::<Vec<_>>();
                let mut tab = serde_json::Map::new();
                tab.insert("type".into(), json!("page"));
                tab.insert("children".into(), Value::Array(sections));
                tab
            };
            tab.insert("title".into(), json!(title));
            Value::Object(tab)
        })
        .collect();

    fn push_children(node: &mut Value, tabs: Vec<Value>) {
        if let Some(object) = node.as_object_mut() {
            let children = object
                .entry("children")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(list) = children.as_array_mut() {
                list.extend(tabs);
            }
        }
    }
    fn first_of<'a>(node: &'a mut Value, kind: &str) -> Option<&'a mut Value> {
        if node.get("type").and_then(Value::as_str) == Some(kind) {
            return Some(node);
        }
        node.get_mut("children")?
            .as_array_mut()?
            .iter_mut()
            .find_map(|child| first_of(child, kind))
    }

    if let Some(notebook) = first_of(tree, "notebook") {
        push_children(notebook, tabs);
        return;
    }
    let mut notebook = json!({ "type": "notebook", "children": tabs });
    match first_of(tree, "view") {
        Some(view) => push_children(view, vec![notebook.take()]),
        None => push_children(tree, vec![notebook.take()]),
    }
}

/// The model a page shows, read from its plugin's catalogued models.
async fn page_model_info(state: &AppState, page: &PageRow) -> Result<Option<ModelInfo>, String> {
    let Some(name) = overlays::page_model(&page.component_tree) else {
        return Ok(None);
    };
    let core = state.core().await.map_err(|error| error.to_string())?;
    let rows = surface::models_cached(&state.cache, &core, &page.plugin_name, &page.plugin_version)
        .await
        .map_err(|error| error.to_string())?;
    Ok(rows
        .iter()
        .find(|(model, _)| *model == name)
        .map(|(_, definition)| ModelInfo::from_definition(definition)))
}

/// The roles the caller holds, and whether they are a super user (for overlay conditions only).
async fn caller_roles(state: &AppState, identity: &Identity) -> (Vec<String>, bool) {
    let super_user = identity
        .session
        .as_ref()
        .is_some_and(|session| session.user.is_super_user);
    let Actor::User(user_id) = &identity.actor else {
        return (Vec::new(), super_user);
    };
    let roles = async {
        let org = state.org(&identity.org_db).await.ok()?;
        crate::plugin_manager::api::effective_roles(state, &identity.org_db, &org, user_id)
            .await
            .ok()
    }
    .await
    .unwrap_or_default();
    (roles, super_user)
}

/// Apply the organization's published overlays of the page to its tree: those for everyone,
/// then those for a role the caller holds.
async fn apply_overlays(
    state: &AppState,
    identity: &Identity,
    found: &mut Found,
) -> Result<(), String> {
    let stored = overlay_store::published_for_page(state, &identity.org_db, &found.page.route)
        .await
        .map_err(|error| error.to_string())?;
    if stored.is_empty() {
        return Ok(());
    }
    let Some(model) = page_model_info(state, &found.page).await? else {
        return Ok(());
    };
    let (roles, super_user) = caller_roles(state, identity).await;
    let documents: Vec<&Value> = stored
        .iter()
        .filter(|overlay| {
            overlay.roles.is_empty() || overlay.roles.iter().any(|role| roles.contains(role))
        })
        .map(|overlay| &overlay.document)
        .collect();
    if documents.is_empty() {
        return Ok(());
    }
    let context = OverlayContext {
        roles,
        super_user,
        params: found.params.clone().into_iter().collect(),
    };
    for problem in overlays::apply(&mut found.page.component_tree, &documents, &model, &context) {
        log::info!("overlay on `{}` skipped an op: {problem}", found.page.route);
    }
    Ok(())
}

/// A page as the editor of overlays sees it: built by its plugin and the other plugins'
/// patches and tabs, before any overlay, with its model.
pub struct EditorPage {
    pub route: String,
    pub title: String,
    pub plugin: String,
    pub version: String,
    pub tree: Value,
    pub model: Option<ModelInfo>,
}

/// Build the page at `path` for the overlay editor, as `identity` would be served it without
/// overlays. `Err` carries the status and message to answer.
pub async fn editor_page(
    state: &AppState,
    identity: &mut Identity,
    path: &str,
) -> Result<EditorPage, (StatusCode, &'static str)> {
    build_editor_page(state, identity, path, true).await
}

/// The page at `path` as the plugins build it, every contribution included and nobody's access
/// checked: for the kernel itself (`overlay::*` called by a job or the command line).
pub async fn editor_page_for_kernel(
    state: &AppState,
    identity: &mut Identity,
    path: &str,
) -> Result<EditorPage, (StatusCode, &'static str)> {
    build_editor_page(state, identity, path, false).await
}

async fn build_editor_page(
    state: &AppState,
    identity: &mut Identity,
    path: &str,
    check_access: bool,
) -> Result<EditorPage, (StatusCode, &'static str)> {
    // The editor names a page by its declared route (`/deals/{id}`); served paths never match a
    // parameter with braces, so each `{param}` stands in as a sample value for the lookup.
    let probe: Vec<&str> = path
        .split('/')
        .map(|segment| if segment.starts_with('{') && segment.ends_with('}') { "sample" } else { segment })
        .collect();
    let mut found = resolve_with(state, identity, &probe.join("/"), check_access)
        .await
        .map_err(|refusal| (refusal.status, refusal.message))?;
    let mut contributions = if check_access {
        permitted_contributions(state, identity, &mut found).await
    } else {
        std::mem::take(&mut found.contributions)
    };
    expand_page_components(state, identity, &mut found.page, &mut contributions)
        .await
        .map_err(|error| {
            log::error!("overlay editor page expand: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, "page could not be built")
        })?;
    merge_contributions(&mut found.page.component_tree, contributions);
    let model = page_model_info(state, &found.page).await.map_err(|error| {
        log::error!("overlay editor model: {error}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error")
    })?;
    Ok(EditorPage {
        route: found.page.route,
        title: found.page.title,
        plugin: found.page.plugin_name,
        version: found.page.plugin_version,
        tree: found.page.component_tree,
        model,
    })
}

/// A page an overlay can change: one of an enabled plugin that shows a model.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CustomizablePage {
    pub route: String,
    pub title: String,
    pub plugin: String,
    pub model: String,
}

/// The pages of the organization's enabled plugins that show a model, by route.
pub async fn customizable_pages(
    state: &AppState,
    org_db: &str,
) -> Result<Vec<CustomizablePage>, String> {
    let org = state.org(org_db).await.map_err(|error| error.to_string())?;
    let installed = installed::list_cached(&state.cache, org_db, &org)
        .await
        .map_err(|error| error.to_string())?;
    let core = state.core().await.map_err(|error| error.to_string())?;
    let mut out = Vec::new();
    for row in installed.iter().filter(|row| row.is_enabled) {
        let pages = surface::pages_cached(&state.cache, &core, &row.plugin_name, &row.version)
            .await
            .map_err(|error| error.to_string())?;
        for page in pages.iter() {
            if extends_of(&page.component_tree).is_some() {
                continue;
            }
            if let Some(model) = overlays::page_model(&page.component_tree) {
                out.push(CustomizablePage {
                    route: page.route.clone(),
                    title: page.title.clone(),
                    plugin: page.plugin_name.clone(),
                    model,
                });
            }
        }
    }
    out.sort_by(|a, b| a.route.cmp(&b.route));
    out.dedup_by(|a, b| a.route == b.route);
    Ok(out)
}

/// Apply overlay `documents` to an editor page the way serving would, for a preview.
pub fn preview_overlays(
    page: &mut EditorPage,
    documents: &[&Value],
    roles: Vec<String>,
) -> Vec<String> {
    let Some(model) = page.model.as_ref() else {
        return vec!["the page shows no model".into()];
    };
    let context = OverlayContext {
        roles,
        super_user: false,
        params: Default::default(),
    };
    overlays::apply(&mut page.tree, documents, model, &context)
}

/// Tell the page's fields what the model says they are (see `plugin_manager::field_hints`).
async fn add_field_hints(state: &AppState, page: &mut PageRow) -> Result<(), String> {
    let core = state.core().await.map_err(|error| error.to_string())?;
    let rows = surface::models_cached(&state.cache, &core, &page.plugin_name, &page.plugin_version)
        .await
        .map_err(|error| error.to_string())?;
    let models = field_hints::index_models(rows);
    field_hints::annotate_fields(&mut page.component_tree, &models);
    Ok(())
}

/// The full id of the record a record page (`/orders/{id}` with `model="order"`) shows. The address carries the key
/// alone, and the web app hands plugin functions this in its place. Nothing unless the page's model really holds that
/// key: a list of an order's lines is `/orders/{id}` too, and names the line's model.
async fn page_record(state: &AppState, identity: &Identity, page: &PageRow, key: Option<&String>) -> Option<String> {
    let key = key?;
    let core = state.core().await.ok()?;
    let models = surface::models_cached(&state.cache, &core, &page.plugin_name, &page.plugin_version)
        .await
        .ok()?;
    let id = record_id(&page.route, &page.component_tree, key, &models)?;
    let model = page.component_tree.get("model")?.as_str()?;
    let loaded = state.plugin_runtime.ensure_loaded(&core, &page.plugin_name, &page.plugin_version).await.ok()?;
    let schema = loaded.schemas.get(model)?;
    let org = state.org(&identity.org_db).await.ok()?;
    let data = crate::chatter::api::data_database(state, identity, &org, schema.scope.as_deref()).await.ok()?;
    let mut response = data
        .query("SELECT VALUE id FROM type::record($table, $key);")
        .bind(("table", schema.table.clone()))
        .bind(("key", key.clone()))
        .await
        .and_then(|response| response.check())
        .ok()?;
    let found: Vec<surrealdb::types::RecordId> = response.take(0).ok()?;
    (!found.is_empty()).then_some(id)
}

/// Only a route that ends in `{id}` is sure to carry the key of the page's own model: `/orders/{id}/lines/new` may
/// name the model of what it adds.
fn record_id(route: &str, tree: &Value, key: &str, models: &[(String, Value)]) -> Option<String> {
    if !route.ends_with("/{id}") || key.contains(':') {
        return None;
    }
    let model = tree.get("model")?.as_str()?;
    let table = models.iter().find(|(name, _)| name == model)?.1.get("model_id")?.as_str()?;
    Some(format!("{table}:{key}"))
}

/// Resolve page `wrap=` and `<use>` nodes against the components of plugins
/// installed in this organization, so the browser only sees built-in widget tags.
async fn expand_page_components(
    state: &AppState,
    identity: &Identity,
    page: &mut PageRow,
    contributions: &mut [PageRow],
) -> Result<(), String> {
    let wrap = page
        .wrap
        .as_deref()
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    let has_uses = !collect_uses(&page.component_tree).is_empty()
        || contributions
            .iter()
            .any(|tab| !collect_uses(&tab.component_tree).is_empty());
    if wrap.is_none() && !has_uses {
        return Ok(());
    }
    let org = state
        .org(&identity.org_db)
        .await
        .map_err(|error| error.to_string())?;
    let installed = installed::list_cached(&state.cache, &identity.org_db, &org)
        .await
        .map_err(|error| error.to_string())?;
    let installed = installed::enabled_pairs(&installed);

    let core = state.core().await.map_err(|error| error.to_string())?;
    let mut rows = Vec::new();
    for (name, version) in &installed {
        let mut batch = surface::components_cached(&state.cache, &core, name, version)
            .await
            .map_err(|error| error.to_string())?;
        rows.append(&mut batch);
    }
    let registry = registry_for_versions(rows, &installed);
    if let Some(wrap) = wrap.as_deref() {
        page.component_tree = wrap_page_tree(&page.component_tree, wrap, &page.title)
            .map_err(|error| error.to_string())?;
    }
    page.component_tree = expand_tree(&page.component_tree, &page.plugin_name, &registry)
        .map_err(|error| error.to_string())?;
    // A contributed tab resolves its short component names against the plugin that wrote it.
    for tab in contributions {
        tab.component_tree = expand_tree(&tab.component_tree, &tab.plugin_name, &registry)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// The language a page was served in.
struct Language {
    locale: String,
    /// `ltr` or `rtl`.
    dir: &'static str,
}

/// Put the page's `%key%` text into the reader's language. The reader's languages are, best
/// first: for a logged-in member their own, then the organization's, then the server's; a
/// visitor who is not logged in is offered what their browser asks for before the
/// organization's. A page whose plugins have no text for any of them keeps its own words.
async fn localize(
    state: &AppState,
    identity: &Identity,
    headers: &HeaderMap,
    page: &mut PageRow,
) -> Language {
    let chain = locale_chain(&state.config, identity, headers);
    let locale = chain.first().cloned().unwrap_or_else(|| "en".to_string());
    let dir = if aether_localization::is_rtl(&locale) {
        "rtl"
    } else {
        "ltr"
    };

    match translator(state, identity).await {
        Ok(translator) => {
            let plugin = page.plugin_name.clone();
            let mut title = Value::String(std::mem::take(&mut page.title));
            aether_localization::resolve_tree(&mut title, &plugin, &translator, &chain);
            page.title = title.as_str().unwrap_or_default().to_string();
            aether_localization::resolve_tree(
                &mut page.component_tree,
                &plugin,
                &translator,
                &chain,
            );
        }
        Err(error) => log::warn!("page text not localized: {error}"),
    }
    Language { locale, dir }
}

/// The languages to try for this reader, best first.
pub fn locale_chain(
    config: &crate::config_manager::models::AetherConfig,
    identity: &Identity,
    headers: &HeaderMap,
) -> Vec<String> {
    let accepted = headers
        .get(axum::http::header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
        .map(aether_localization::parse_accept_language)
        .unwrap_or_default();
    let server = config.i18n.default_locale.as_str();
    let mut sources: Vec<Option<&str>> = Vec::new();
    if !matches!(identity.actor, Actor::User(_)) {
        sources.extend(accepted.iter().map(|locale| Some(locale.as_str())));
    }
    sources.push(Some(server));
    aether_localization::fallback_chain(&sources)
}

/// Put the `%key%` text of a model's labels (model, field and option labels) into the
/// reader's language. `plugin` is the plugin that owns the model.
pub(crate) async fn localize_model_text(
    state: &AppState,
    identity: &Identity,
    headers: &HeaderMap,
    plugin: &str,
    texts: &mut Value,
) {
    let chain = locale_chain(&state.config, identity, headers);
    match translator(state, identity).await {
        Ok(translator) => aether_localization::resolve_tree(texts, plugin, &translator, &chain),
        Err(error) => log::warn!("model text not localized: {error}"),
    }
}

/// The text of the plugins installed in the caller's organization, in install order.
pub async fn translator(
    state: &AppState,
    identity: &Identity,
) -> Result<aether_localization::Translator, surrealdb::Error> {
    translator_in(state, &identity.org_db).await
}

/// The text of every plugin enabled in organization `org_db`.
pub async fn translator_in(state: &AppState, org_db: &str) -> Result<aether_localization::Translator, surrealdb::Error> {
    let org = state.org(org_db).await?;
    let installed = installed::list_cached(&state.cache, org_db, &org).await?;
    let installed = installed::enabled_pairs(&installed);
    let core = state.core().await?;
    crate::plugin_manager::i18n::translator_for_cached(Some(&state.cache), &core, &installed).await
}

pub(crate) struct Refusal {
    pub(crate) status: StatusCode,
    message: &'static str,
    /// The plugin and declared route that matched, when one did (for the audit row).
    plugin: Option<String>,
    route: Option<String>,
}

impl Refusal {
    fn new(status: StatusCode, message: &'static str) -> Self {
        Self {
            status,
            message,
            plugin: None,
            route: None,
        }
    }

    fn for_page(status: StatusCode, message: &'static str, page: &PageRow) -> Self {
        Self {
            status,
            message,
            plugin: Some(page.plugin_name.clone()),
            route: Some(page.route.clone()),
        }
    }
}

/// A page that matched the request and the URL parameters it captured.
pub(crate) struct Found {
    pub(crate) page: PageRow,
    params: BTreeMap<String, String>,
    /// Pages of other (or the same) installed plugins that declared `extends` this page's route:
    /// their bodies are added to it as tabs when it is served.
    contributions: Vec<PageRow>,
}

fn internal(context: &str, error: impl std::fmt::Display) -> Refusal {
    log::error!("page request {context}: {error}");
    Refusal::new(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

/// Find the page for `path` among the installed plugins' pages: an exact route
/// first, then the most specific matching `{param}` pattern (the one with the
/// most literal segments).
fn pick_page(
    installed: &[InstalledRow],
    exact: Vec<PageRow>,
    patterns: Vec<PageRow>,
    path: &str,
) -> Option<Found> {
    let is_installed = |page: &PageRow| {
        installed
            .iter()
            .any(|row| row.plugin_name == page.plugin_name && row.version == page.plugin_version)
    };

    if let Some(page) = exact.into_iter().find(|page| is_installed(page)) {
        return Some(Found {
            page,
            params: BTreeMap::new(),
            contributions: Vec::new(),
        });
    }
    patterns
        .into_iter()
        .filter(|page| is_installed(page))
        .filter_map(|page| {
            let pattern = RoutePattern::parse(&page.route).ok()?;
            let params = pattern.matches(path)?;
            Some((pattern.literal_segments(), page, params))
        })
        .max_by(|(left, a, _), (right, b, _)| {
            // Most literal segments wins; ties fall back to a stable order.
            left.cmp(right).then_with(|| b.route.cmp(&a.route))
        })
        .map(|(_, page, params)| Found {
            page,
            params,
            contributions: Vec::new(),
        })
}

/// Kernel screens that plugins can add tabs to with `extends`. The web app draws the screen; only the tabs are served.
const EXTENSIBLE_SCREENS: &[&str] = &["/users/{id}"];

/// An empty page standing for the screen at `path`, for contributions to hang on. It belongs to no plugin.
fn screen_host(path: &str) -> Option<Found> {
    EXTENSIBLE_SCREENS.iter().find_map(|route| {
        let params = RoutePattern::parse(route).ok()?.matches(path)?;
        let page = PageRow {
            route: route.to_string(),
            title: String::new(),
            is_public: false,
            layout: None,
            wrap: None,
            required_roles: None,
            component_tree: json!({ "type": "page", "children": [] }),
            plugin_name: String::new(),
            plugin_version: String::new(),
        };
        Some(Found { page, params, contributions: Vec::new() })
    })
}

/// Find the page and decide whether this caller may see it.
async fn resolve(state: &AppState, identity: &mut Identity, route: &str) -> Result<Found, Refusal> {
    resolve_with(state, identity, route, true).await
}

/// [`resolve`], or with `check_access` false the page alone, for the kernel's own work on it.
pub(crate) async fn resolve_with(
    state: &AppState,
    identity: &mut Identity,
    route: &str,
    check_access: bool,
) -> Result<Found, Refusal> {
    if route.len() > MAX_ROUTE_BYTES {
        return Err(Refusal::new(StatusCode::NOT_FOUND, "page not found"));
    }

    let org = state
        .org(&identity.org_db)
        .await
        .map_err(|error| internal("organization selection", error))?;
    let installed = installed::list_cached(&state.cache, &identity.org_db, &org)
        .await
        .map_err(|error| internal("installed plugins", error))?;
    let installed: Vec<InstalledRow> = installed
        .into_iter()
        .filter(|row| row.is_enabled)
        .map(|row| InstalledRow {
            plugin_name: row.plugin_name,
            version: row.version,
        })
        .collect();

    let core = state
        .core()
        .await
        .map_err(|error| internal("core selection", error))?;
    // Every installed plugin's pages, read at once: one after another, a cold cache meant one
    // database round trip per plugin before the first page could be served.
    let all_pages = futures::future::try_join_all(
        installed
            .iter()
            .map(|row| surface::pages_cached(&state.cache, &core, &row.plugin_name, &row.version)),
    )
    .await
    .map_err(|error| internal("page lookup", error))?;
    let mut exact = Vec::new();
    let mut patterns = Vec::new();
    let mut contributions = Vec::new();
    // Only the pages that could answer `route` are copied out of the shared cache.
    for page in all_pages.iter().flat_map(|pages| pages.iter()) {
        let row = || PageRow::from_warm(page);
        // A contribution is never served as a page of its own.
        if extends_of(&page.component_tree).is_some() {
            contributions.push(row());
        } else if !page.is_pattern && page.route == route {
            exact.push(row());
        } else if page.is_pattern
            && RoutePattern::parse(&page.route)
                .is_ok_and(|pattern| pattern.matches(route).is_some())
        {
            patterns.push(row());
        }
    }
    // Prefer an installed exact match; only then consider patterns.
    let patterns = if exact.iter().any(|page| {
        installed
            .iter()
            .any(|row| row.plugin_name == page.plugin_name && row.version == page.plugin_version)
    }) {
        Vec::new()
    } else {
        patterns
    };

    let request_id = identity.audit.request_id.clone();
    let found = pick_page(&installed, exact, patterns, route).or_else(|| screen_host(route)).map(|mut found| {
        if let Ok(host) = RoutePattern::parse(&found.page.route) {
            let shape = host.shape();
            found.contributions = contributions
                .into_iter()
                .filter(|page| {
                    extends_of(&page.component_tree).is_some_and(|targets| {
                        targets.into_iter().any(|target| {
                            RoutePattern::parse(target).is_ok_and(|t| t.shape() == shape)
                        })
                    })
                })
                .collect();
        }
        found
    });
    let Some(found) = found else {
        let installed_names: Vec<&str> = installed
            .iter()
            .map(|row| row.plugin_name.as_str())
            .collect();
        // Someone who is not logged in is asked to log in instead of being told
        // what does or does not exist; a logged-in user gets the real answer.
        let refusal = if matches!(identity.actor, Actor::User(_)) {
            Refusal::new(StatusCode::NOT_FOUND, "page not found")
        } else {
            Refusal::new(StatusCode::UNAUTHORIZED, "not authenticated")
        };
        log::info!(
            "{request_id} page `{route}` in organization `{}`: no installed plugin serves it ({} plugin(s) installed: {installed_names:?}) -> {}",
            identity.org_db,
            installed.len(),
            refusal.status
        );
        return Err(refusal);
    };
    log::info!(
        "{request_id} page `{route}` in organization `{}`: plugin {}@{} route `{}` (public: {}, params: {:?})",
        identity.org_db,
        found.page.plugin_name,
        found.page.plugin_version,
        found.page.route,
        found.page.is_public,
        found.params
    );

    if !check_access {
        return Ok(found);
    }

    if found.page.is_public {
        ensure_visitor(state, identity)
            .await
            .map_err(|error| match error {
                IdentityError::RateLimited => Refusal::for_page(
                    StatusCode::TOO_MANY_REQUESTS,
                    "too many requests",
                    &found.page,
                ),
                other => internal("visitor creation", other),
            })?;
        return Ok(found);
    }

    // A private page needs a logged-in member. `identify` has already downgraded
    // users who do not belong to the organization.
    let Actor::User(user_id) = &identity.actor else {
        let (status, message) = if identity.foreign_user {
            (StatusCode::FORBIDDEN, "not a member of this organization")
        } else {
            (StatusCode::UNAUTHORIZED, "not authenticated")
        };
        log::info!(
            "{request_id} page `{route}` is private; {} cannot see it -> {status}",
            identity.actor.kind()
        );
        return Err(Refusal::for_page(status, message, &found.page));
    };

    // A page that names no roles needs a role of its own plugin (when the plugin offers any).
    // A kernel screen goes by its own gate, not by a plugin's roles.
    let screen = crate::system_screens::screen_for(route).filter(|_| found.page.plugin_name.is_empty());
    let may_open = match screen {
        Some(gate) => PageAccess::for_identity(state, identity).await?.may_open_screen(gate),
        None => PageAccess::for_pages(state, identity).await?.may_open(&found.page),
    };
    if !may_open {
        let required = found.page.required_roles.as_deref().unwrap_or(&[]);
        log::info!(
            "{request_id} page `{route}` needs roles {required:?}; `{user_id}` lacks them -> 403"
        );
        return Err(Refusal::for_page(
            StatusCode::FORBIDDEN,
            "you do not have permission to open this page",
            &found.page,
        ));
    }

    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(route: &str, plugin: &str) -> PageRow {
        PageRow {
            route: route.to_string(),
            title: route.to_string(),
            is_public: true,
            layout: None,
            wrap: None,
            required_roles: None,
            component_tree: Value::Null,
            plugin_name: plugin.to_string(),
            plugin_version: "1".to_string(),
        }
    }

    fn access(user: bool, is_super_user: bool, roles: &[&str], org_roles: &[&str], flags: Option<MemberPermissions>) -> PageAccess {
        let list = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        PageAccess {
            user: user.then(|| "users:ann".to_string()),
            is_super_user,
            user_roles: list(roles),
            org_roles: list(org_roles),
            flags,
        }
    }

    fn private(plugin: &str, roles: Option<&[&str]>) -> PageRow {
        PageRow {
            is_public: false,
            required_roles: roles.map(|r| r.iter().map(|n| n.to_string()).collect()),
            ..page("/x", plugin)
        }
    }

    #[test]
    fn only_listed_screens_take_plugin_tabs() {
        let host = screen_host("/users/abc").expect("the member screen");
        assert_eq!(host.params.get("id").map(String::as_str), Some("abc"));
        assert!(host.page.plugin_name.is_empty() && !host.page.is_public);
        assert!(screen_host("/users").is_none());
        assert!(screen_host("/roles/admin").is_none());
    }

    #[test]
    fn may_open_follows_the_page_rules() {
        // Public pages: anyone, even without a member.
        assert!(access(false, false, &[], &[], None).may_open(&page("/p", "crm")));
        // Private pages need a member.
        assert!(!access(false, false, &[], &[], None).may_open(&private("crm", None)));
        // Named roles: one of them (OR).
        let sales = private("crm", Some(&["crm.sales", "crm.boss"]));
        assert!(access(true, false, &["crm.boss"], &[], None).may_open(&sales));
        assert!(!access(true, false, &["hr.clerk"], &[], None).may_open(&sales));
        // No roles named: a role of the page's own plugin, when the organization has any.
        let plain = private("crm", None);
        assert!(!access(true, false, &["hr.clerk"], &["crm.sales", "hr.clerk"], None).may_open(&plain));
        assert!(access(true, false, &["crm.sales"], &["crm.sales", "hr.clerk"], None).may_open(&plain));
        assert!(access(true, false, &["hr.clerk"], &["hr.clerk"], None).may_open(&plain), "a plugin without roles is open to members with a role");
        assert!(!access(true, false, &[], &["hr.clerk"], None).may_open(&plain), "a member with no roles sees nothing");
        // Being a super user opens no plugin page: the roles decide.
        assert!(!access(true, true, &[], &["crm.sales"], None).may_open(&sales));
        assert!(access(true, true, &["crm.sales"], &["crm.sales"], None).may_open(&sales));
    }

    #[test]
    fn may_open_screen_checks_every_gate() {
        use crate::system_screens::Gate;
        let all = [Gate::Member, Gate::ManageUsers, Gate::ManageRoles, Gate::Developer, Gate::ManageOrg, Gate::SuperUser];
        let open = |a: &PageAccess| all.iter().filter(|g| a.may_open_screen(**g)).copied().collect::<Vec<_>>();

        assert!(open(&access(false, false, &[], &[], None)).is_empty(), "no member, no screen");
        assert_eq!(open(&access(true, false, &[], &[], Some(MemberPermissions::default()))), [Gate::Member]);
        assert_eq!(open(&access(true, false, &[], &[], None)), [Gate::Member], "flags not loaded: nothing beyond members");
        assert_eq!(
            open(&access(true, true, &[], &[], Some(MemberPermissions::default()))),
            [Gate::Member, Gate::Developer, Gate::SuperUser],
            "a super user opens the developers' screens and their own; the rest needs roles"
        );
        let flag = |f: fn(&mut MemberPermissions)| {
            let mut p = MemberPermissions::default();
            f(&mut p);
            open(&access(true, false, &[], &[], Some(p)))
        };
        assert_eq!(flag(|p| p.can_manage_users = true), [Gate::Member, Gate::ManageUsers]);
        assert_eq!(flag(|p| p.can_manage_roles = true), [Gate::Member, Gate::ManageRoles]);
        assert_eq!(flag(|p| p.is_org_developer = true), [Gate::Member, Gate::Developer], "nothing of the whole server");
        assert_eq!(flag(|p| p.can_manage_org = true), [Gate::Member, Gate::ManageOrg]);
    }

    fn installed(plugins: &[&str]) -> Vec<InstalledRow> {
        plugins
            .iter()
            .map(|name| InstalledRow {
                plugin_name: name.to_string(),
                version: "1".to_string(),
            })
            .collect()
    }

    #[test]
    fn contributions_become_tabs_of_the_first_notebook() {
        let mut tree = json!({
            "type": "page",
            "children": [{ "type": "view", "children": [{ "type": "notebook", "children": [
                { "type": "page", "title": "Personal" }
            ]}]}]
        });
        let mut docs = page("/hr/employees/{id}/_tab-documents", "hr_documents");
        docs.title = "Documents".into();
        docs.component_tree = json!({
            "type": "page", "extends": "/hr/employees/{id}", "params": "employee={id}",
            "children": [{ "type": "view" }]
        });
        merge_contributions(&mut tree, vec![docs]);
        let tabs = &tree["children"][0]["children"][0]["children"];
        assert_eq!(tabs[1]["title"], "Documents");
        assert_eq!(tabs[1]["plugin"], "hr_documents");
        assert_eq!(tabs[1]["params"], "employee={id}");
    }

    #[test]
    fn contributions_with_one_title_share_a_tab() {
        let mut tree = json!({ "type": "page", "children": [{ "type": "notebook", "children": [] }] });
        let tab = |plugin: &str, title: &str, section: &str, sort: &str| {
            let mut row = page(&format!("/x/_tab-{plugin}"), plugin);
            row.title = title.into();
            row.component_tree = json!({ "type": "page", "params": "employee={id}", "section": section, "sort": sort,
                "children": [{ "type": "view", "source": plugin }] });
            row
        };
        merge_contributions(&mut tree, vec![
            tab("hr_attendance", "Time", "Attendance", "50"),
            tab("hr_assets", "Assets", "", "45"),
            tab("hr_leave", "Time", "Leave", "40"),
        ]);
        let tabs = tree["children"][0]["children"].as_array().unwrap();
        assert_eq!(tabs.len(), 2);
        // The shared tab sits where its first member sorts, members in sort order, each in its own plugin.
        assert_eq!(tabs[0]["title"], "Time");
        assert!(tabs[0].get("plugin").is_none());
        let sections = tabs[0]["children"].as_array().unwrap();
        assert_eq!((sections[0]["type"].as_str(), sections[0]["plugin"].as_str(), sections[0]["title"].as_str()), (Some("scope"), Some("hr_leave"), Some("Leave")));
        assert_eq!((sections[1]["plugin"].as_str(), sections[1]["params"].as_str()), (Some("hr_attendance"), Some("employee={id}")));
        assert_eq!(sections[1]["children"][0]["source"], "hr_attendance");
        // A title of one plugin stays a tab of its own.
        assert_eq!((tabs[1]["title"].as_str(), tabs[1]["plugin"].as_str()), (Some("Assets"), Some("hr_assets")));
    }

    #[test]
    fn contributions_make_a_notebook_when_the_page_has_none() {
        let mut tree = json!({ "type": "page", "children": [{ "type": "view" }] });
        let mut tab = page("/x/_tab-a", "p");
        tab.title = "A".into();
        merge_contributions(&mut tree, vec![tab]);
        assert_eq!(tree["children"][0]["children"][0]["type"], "notebook");
    }

    #[test]
    fn only_a_sourceless_list_of_that_model_is_declared() {
        let page = json!({ "type": "page", "model": "lead", "children": [
            { "type": "view", "viewType": "list" },
            { "type": "view", "viewType": "list", "model": "deal", "source": "deals" },
            { "type": "view", "viewType": "form", "model": "team" }
        ] });
        assert!(declares_model_list(&page, "lead", None));
        assert!(!declares_model_list(&page, "deal", None));
        assert!(!declares_model_list(&page, "team", None));
        assert!(!declares_model_list(&page, "secret", None));
    }

    #[test]
    fn exact_routes_beat_patterns() {
        let found = pick_page(
            &installed(&["chat"]),
            vec![page("/chat/new", "chat")],
            vec![page("/chat/{channel}", "chat")],
            "/chat/new",
        );
        let found = found.map(|f| (f.page.route, f.params.len()));
        assert_eq!(found, Some(("/chat/new".to_string(), 0)));
    }

    #[test]
    fn the_most_specific_pattern_wins_and_params_are_captured() {
        let patterns = vec![
            page("/{section}/{id}", "chat"),
            page("/chat/{channel}", "chat"),
            page("/chat/{channel}/messages/{id}", "chat"),
        ];
        let found = pick_page(&installed(&["chat"]), vec![], patterns, "/chat/general");
        let found = found.map(|f| (f.page.route, f.params));
        assert_eq!(
            found.as_ref().map(|(route, _)| route.as_str()),
            Some("/chat/{channel}"),
            "two literal-or-param shapes match; the one with a literal wins"
        );
        assert_eq!(
            found.and_then(|(_, params)| params.get("channel").cloned()),
            Some("general".to_string())
        );
    }

    #[test]
    fn pages_of_plugins_not_installed_do_not_match() {
        let found = pick_page(
            &installed(&["other"]),
            vec![],
            vec![page("/chat/{channel}", "chat")],
            "/chat/general",
        );
        assert!(found.is_none());
    }

    #[test]
    fn non_matching_paths_find_nothing() {
        let found = pick_page(
            &installed(&["chat"]),
            vec![],
            vec![page("/chat/{channel}", "chat")],
            "/chat/general/extra",
        );
        assert!(found.is_none());
    }

    #[test]
    fn a_record_page_is_given_the_whole_id_of_its_record() {
        let models = vec![("order".to_string(), json!({ "model_id": "mdl_o1" }))];
        let page = json!({ "type": "page", "model": "order" });
        assert_eq!(record_id("/orders/{id}", &page, "abc", &models).as_deref(), Some("mdl_o1:abc"));
        assert_eq!(record_id("/orders/{id}/lines/new", &page, "abc", &models), None, "the model may be the line's");
        assert_eq!(record_id("/orders/{id}", &page, "user:abc", &models), None, "already whole");
        assert_eq!(record_id("/orders/{id}", &json!({ "type": "page" }), "abc", &models), None);
        assert_eq!(record_id("/orders/{id}", &json!({ "model": "other" }), "abc", &models), None);
    }
}
