//! Overlays: an organization's changes to plugin pages, as checked operations
//! (docs/architecture/customization.md, "Overlays").
//!
//! | Route | Does |
//! |---|---|
//! | `GET /api/ui/customize/pages` | the pages an overlay can change, with how many overlays each has |
//! | `GET /api/ui/customize/pages/{route}` | editor metadata for one page and its overlays |
//! | `POST /api/ui/customize/overlays` | make an overlay (`{ page, label, roles? }`) with an empty draft |
//! | `GET /api/ui/customize/overlays/{id}` | one overlay, its draft, published document and history |
//! | `PUT /api/ui/customize/overlays/{id}` | change its label, roles, order or draft (`{ label?, roles?, sort?, document? }`) |
//! | `DELETE /api/ui/customize/overlays/{id}/draft` | throw the draft away |
//! | `POST /api/ui/customize/overlays/{id}/preview` | the page with the other published overlays and `document` applied, as `role` |
//! | `POST /api/ui/customize/overlays/{id}/publish` | publish the draft as a new version (`{ reason? }`) |
//! | `POST /api/ui/customize/overlays/{id}/revert` | publish an earlier version again (`{ version, reason? }`) |
//! | `POST /api/ui/customize/overlays/{id}/archive` | stop applying it; it stays in the history |
//! | `GET /api/ui/customize/export` | every active overlay as one JSON document |
//! | `POST /api/ui/customize/import` | check and publish an exported document's overlays |
//!
//! All need the kernel permission `ui.customize`. Documents are checked against the page as
//! the plugins build it and the page's model, on save, publish, revert and import; a refused
//! document answers 422 with `{ "errors": [{ "path", "message" }] }`.

use std::net::SocketAddr;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use surrealdb::types::{SurrealValue, ToSql};

use aether_core::access::audit::{Actor, AuditContext};
use aether_core::access::identity::{Identity, IdentityError, identify, with_retry_after};
use aether_core::org_admin::has_permission;
use aether_core::overlay_store;
use aether_core::pages_api::{
    EditorPage, customizable_pages, editor_page, editor_page_for_kernel, preview_overlays,
};
use aether_core::plugin_manager::overlays::{self, Problem, SCHEMA_VERSION};
use aether_core::roles::permission::UI_CUSTOMIZE;
use aether_core::state::{AppState, Db};

use crate::ui_member::{database_error, failure};

/// Versions listed with an overlay.
const HISTORY: usize = 50;
const MAX_REASON: usize = 500;
/// Most active overlays on one page (`customize.max_overlays_per_page`).
const MAX_PER_PAGE: usize = 20;
/// Most overlays in one import.
const MAX_IMPORT: usize = 500;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/customize/pages", get(list_pages))
        .route("/api/ui/customize/pages/{*route}", get(page_metadata))
        .route("/api/ui/customize/overlays", post(create))
        .route("/api/ui/customize/overlays/{id}", get(read).put(update))
        .route(
            "/api/ui/customize/overlays/{id}/draft",
            delete(discard_draft),
        )
        .route("/api/ui/customize/overlays/{id}/preview", post(preview))
        .route("/api/ui/customize/overlays/{id}/publish", post(publish))
        .route("/api/ui/customize/overlays/{id}/revert", post(revert))
        .route("/api/ui/customize/overlays/{id}/archive", post(archive))
        .route("/api/ui/customize/export", get(export))
        .route("/api/ui/customize/import", post(import))
}

/// Who is editing, with the identity the editor's page is built for.
struct Editor {
    identity: Identity,
    user_id: String,
    /// The kernel itself (`overlay::*` from a job or the command line): the page is built as the
    /// plugins make it, without anyone's access check.
    for_kernel: bool,
}

impl Editor {
    fn org_db(&self) -> &str {
        &self.identity.org_db
    }
}

fn refused(problems: Vec<Problem>) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({ "errors": problems })),
    )
        .into_response()
}

fn problem(path: &str, message: impl Into<String>) -> Response {
    refused(vec![Problem {
        path: path.into(),
        message: message.into(),
    }])
}

async fn editor(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    uri: &Uri,
) -> Result<Editor, Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = match identify(state, headers, peer_ip, uri).await {
        Ok(identity) => identity,
        Err(error) => {
            if matches!(error, IdentityError::Database(_) | IdentityError::Audit(_)) {
                log::error!("overlay editor identity: {error}");
            }
            let (status, message) = error.http();
            return Err(with_retry_after(failure(status, message)));
        }
    };
    let Some(session) = identity.session.as_ref().filter(|_| !identity.foreign_user) else {
        return Err(failure(StatusCode::UNAUTHORIZED, "not authenticated"));
    };
    let user_id = format!(
        "{}:{}",
        session.user.id.table.as_str(),
        session.user.id.key.to_sql()
    );
    let allowed = has_permission(
        &state.fresh_session(),
        &state.namespace,
        &identity.org_db,
        &user_id,
        session.user.is_super_user,
        UI_CUSTOMIZE,
    )
    .await;
    match allowed {
        Ok(true) => Ok(Editor {
            identity,
            user_id,
            for_kernel: false,
        }),
        Ok(false) => Err(failure(
            StatusCode::FORBIDDEN,
            "the ui.customize permission is required",
        )),
        Err(error) => Err(database_error("overlay permission check", error)),
    }
}

async fn org_db(state: &AppState, editor: &Editor) -> Result<Db, Response> {
    state
        .org(editor.org_db())
        .await
        .map_err(|error| database_error("overlay organization", error))
}

/// The page an overlay changes, as the plugins build it; refused when it shows no model.
async fn base_page(
    state: &AppState,
    editor: &mut Editor,
    route: &str,
) -> Result<EditorPage, Response> {
    let route = normalize_route(route).ok_or_else(|| problem("/page", "not a page route"))?;
    let page = if editor.for_kernel {
        editor_page_for_kernel(state, &mut editor.identity, &route).await
    } else {
        editor_page(state, &mut editor.identity, &route).await
    }
    .map_err(|(status, message)| failure(status, message))?;
    if page.route != route {
        // A literal path that matched a pattern: overlays belong to the declared route.
        return Err(problem(
            "/page",
            format!(
                "overlays are kept on the page's declared route `{}`",
                page.route
            ),
        ));
    }
    if page.model.is_none() {
        return Err(problem("/page", "this page shows no model of its plugin"));
    }
    Ok(page)
}

fn normalize_route(route: &str) -> Option<String> {
    let trimmed = route.trim().trim_matches('/');
    let route = if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("/{trimmed}")
    };
    (route.len() <= 200
        && route
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/-_{}.".contains(c)))
    .then_some(route)
}

fn check(page: &EditorPage, document: &Value) -> Result<(), Vec<Problem>> {
    let Some(model) = page.model.as_ref() else {
        return Err(vec![Problem {
            path: "/page".into(),
            message: "this page shows no model of its plugin".into(),
        }]);
    };
    overlays::check(document, &page.tree, model).map_err(|problems| {
        problems
            .into_iter()
            .map(|problem| Problem {
                path: format!("/document{}", problem.path),
                message: problem.message,
            })
            .collect()
    })
}

/// Check role names and that each is a role of the organization.
async fn known_roles(org: &Db, roles: &Value) -> Result<Vec<String>, Response> {
    let roles = overlays::check_roles(roles).map_err(refused)?;
    if roles.is_empty() {
        return Ok(roles);
    }
    let known = aether_core::roles::all_names(org)
        .await
        .map_err(|error| database_error("overlay roles", error))?;
    let unknown: Vec<Problem> = roles
        .iter()
        .enumerate()
        .filter(|(_, role)| !known.contains(role))
        .map(|(index, role)| Problem {
            path: format!("/roles/{index}"),
            message: format!("`{role}` is not a role of this organization"),
        })
        .collect();
    if unknown.is_empty() {
        Ok(roles)
    } else {
        Err(refused(unknown))
    }
}

fn clean_reason(reason: Option<String>) -> Option<String> {
    reason
        .map(|text| text.trim().chars().take(MAX_REASON).collect::<String>())
        .filter(|text| !text.is_empty())
}

fn clean_label(label: &str) -> Result<String, Response> {
    let label = label.trim();
    if label.is_empty() || label.chars().count() > overlays::MAX_LABEL {
        return Err(problem(
            "/label",
            format!("1 to {} characters", overlays::MAX_LABEL),
        ));
    }
    if label.contains('<') || label.contains('>') {
        return Err(problem("/label", "must be plain text"));
    }
    Ok(label.to_string())
}

/// An overlay key from the URL: the part after `ui_overlays:`.
fn overlay_key(id: &str) -> Option<String> {
    let key = id.strip_prefix("ui_overlays:").unwrap_or(id);
    let key = key.trim_matches(|c| c == '`' || c == '⟨' || c == '⟩');
    (!key.is_empty()
        && key.len() <= 64
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then(|| key.to_string())
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct OverlayRow {
    id: String,
    page: String,
    model: Option<String>,
    label: String,
    roles: Vec<String>,
    sort: i64,
    state: String,
    draft: Option<Value>,
    published: Option<Value>,
    version: i64,
    published_by: Option<String>,
    published_at: Option<String>,
}

const OVERLAY_FIELDS: &str = "<string> id AS id, page, model, label, roles, sort, state, draft, published, \
     version, published_by, (IF published_at != NONE THEN <string> published_at ELSE NONE END) AS published_at";

impl OverlayRow {
    fn json(&self) -> Value {
        json!({
            "id": self.id,
            "page": self.page,
            "model": self.model,
            "label": self.label,
            "roles": self.roles,
            "sort": self.sort,
            "state": self.state,
            "draft": self.draft,
            "published": self.published,
            "version": self.version,
            "published_by": self.published_by,
            "published_at": self.published_at,
        })
    }
}

async fn find(org: &Db, key: &str) -> Result<OverlayRow, Response> {
    let mut response = org
        .query(format!(
            "SELECT {OVERLAY_FIELDS} FROM type::record('ui_overlays', $key);"
        ))
        .bind(("key", key.to_string()))
        .await
        .and_then(|response| response.check())
        .map_err(|error| database_error("read overlay", error))?;
    let rows: Vec<OverlayRow> = response
        .take(0)
        .map_err(|error| database_error("read overlay", error))?;
    rows.into_iter()
        .next()
        .ok_or_else(|| failure(StatusCode::NOT_FOUND, "no such overlay"))
}

async fn of_page(org: &Db, page: &str) -> Result<Vec<OverlayRow>, Response> {
    let mut response = org
        .query(format!(
            "SELECT {OVERLAY_FIELDS} FROM ui_overlays WHERE page = $page \
             ORDER BY sort ASC, id ASC;"
        ))
        .bind(("page", page.to_string()))
        .await
        .and_then(|response| response.check())
        .map_err(|error| database_error("page overlays", error))?;
    response
        .take(0)
        .map_err(|error| database_error("page overlays", error))
}

// ---- pages -----------------------------------------------------------------------------------

async fn list_pages(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let pages = match customizable_pages(&state, editor.org_db()).await {
        Ok(pages) => pages,
        Err(error) => return database_error("customizable pages", error),
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    #[derive(Debug, Deserialize, SurrealValue)]
    struct Count {
        page: String,
        count: i64,
    }
    let counts: Vec<Count> = match org
        .query(
            "SELECT page, count() AS count FROM ui_overlays WHERE state = 'active' GROUP BY page;",
        )
        .await
        .and_then(|response| response.check())
    {
        Ok(mut response) => response.take(0).unwrap_or_default(),
        Err(error) => return database_error("overlay counts", error),
    };
    let pages: Vec<Value> = pages
        .into_iter()
        .map(|page| {
            let count = counts
                .iter()
                .find(|row| row.page == page.route)
                .map_or(0, |row| row.count);
            json!({
                "route": page.route,
                "title": page.title,
                "plugin": page.plugin,
                "model": page.model,
                "overlays": count,
            })
        })
        .collect();
    Json(json!({ "pages": pages })).into_response()
}

async fn page_metadata(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(route): Path<String>,
) -> Response {
    let mut editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let page = match base_page(&state, &mut editor, &route).await {
        Ok(page) => page,
        Err(response) => return response,
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let rows = match of_page(&org, &page.route).await {
        Ok(rows) => rows,
        Err(response) => return response,
    };
    let roles = match aether_core::roles::all_names(&org).await {
        Ok(roles) => roles,
        Err(error) => return database_error("roles", error),
    };
    let model = page.model.as_ref().expect("checked by base_page");
    let mut metadata = overlays::editor_metadata(&page.tree, model);
    if let Some(object) = metadata.as_object_mut() {
        object.insert("route".into(), json!(page.route));
        object.insert("title".into(), json!(page.title));
        object.insert("plugin".into(), json!(page.plugin));
        object.insert("plugin_version".into(), json!(page.version));
        object.insert("roles".into(), json!(roles));
        object.insert(
            "overlays".into(),
            Value::Array(rows.iter().map(OverlayRow::json).collect()),
        );
    }
    Json(metadata).into_response()
}

// ---- one overlay -----------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CreateBody {
    page: String,
    label: String,
    #[serde(default)]
    roles: Value,
}

async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<CreateBody>,
) -> Response {
    let mut editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let label = match clean_label(&body.label) {
        Ok(label) => label,
        Err(response) => return response,
    };
    let page = match base_page(&state, &mut editor, &body.page).await {
        Ok(page) => page,
        Err(response) => return response,
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let roles = match known_roles(&org, &body.roles).await {
        Ok(roles) => roles,
        Err(response) => return response,
    };
    let existing = match of_page(&org, &page.route).await {
        Ok(rows) => rows,
        Err(response) => return response,
    };
    let active = existing.iter().filter(|row| row.state == "active").count();
    if active >= MAX_PER_PAGE {
        return problem(
            "/page",
            format!("a page has at most {MAX_PER_PAGE} overlays"),
        );
    }
    let sort = existing.iter().map(|row| row.sort).max().unwrap_or(0) + 10;
    let model = page.model.as_ref().map(|model| model.name.clone());
    let created = org
        .query(
            "CREATE ui_overlays SET page = $page, model = $model, label = $label, roles = $roles, \
                 sort = $sort, state = 'active', schema_version = $schema, version = 0, \
                 draft = { schema_version: $schema, ops: [] }, created_by = $user, draft_by = $user \
             RETURN <string> id AS id;",
        )
        .bind(("page", page.route.clone()))
        .bind(("model", model))
        .bind(("label", label))
        .bind(("roles", roles))
        .bind(("sort", sort))
        .bind(("schema", SCHEMA_VERSION))
        .bind(("user", editor.user_id.clone()))
        .await
        .and_then(|response| response.check());
    #[derive(Debug, Deserialize, SurrealValue)]
    struct Created {
        id: String,
    }
    match created {
        Ok(mut response) => {
            let rows: Vec<Created> = response.take(0).unwrap_or_default();
            match rows.into_iter().next() {
                Some(row) => (StatusCode::CREATED, Json(json!({ "id": row.id }))).into_response(),
                None => failure(StatusCode::INTERNAL_SERVER_ERROR, "overlay not created"),
            }
        }
        Err(error) => database_error("create overlay", error),
    }
}

async fn read(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let Some(key) = overlay_key(&id) else {
        return failure(StatusCode::NOT_FOUND, "no such overlay");
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let row = match find(&org, &key).await {
        Ok(row) => row,
        Err(response) => return response,
    };
    #[derive(Debug, Deserialize, SurrealValue)]
    struct VersionRow {
        version: i64,
        action: String,
        author: String,
        reason: Option<String>,
        roles: Vec<String>,
        date: Option<String>,
    }
    let versions: Vec<VersionRow> = match org
        .query(
            "SELECT version, action, author, reason, roles, <string> date_created AS date \
             FROM ui_overlay_versions WHERE overlay = type::record('ui_overlays', $key) \
             ORDER BY version DESC LIMIT $limit;",
        )
        .bind(("key", key))
        .bind(("limit", HISTORY as i64))
        .await
        .and_then(|response| response.check())
    {
        Ok(mut response) => response.take(0).unwrap_or_default(),
        Err(error) => return database_error("overlay history", error),
    };
    let mut body = row.json();
    body["versions"] = Value::Array(
        versions
            .into_iter()
            .map(|row| {
                json!({ "version": row.version, "action": row.action, "author": row.author,
                        "reason": row.reason, "roles": row.roles, "date": row.date })
            })
            .collect(),
    );
    Json(body).into_response()
}

#[derive(Debug, Deserialize)]
struct UpdateBody {
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    roles: Option<Value>,
    #[serde(default)]
    sort: Option<i64>,
    #[serde(default)]
    document: Option<Value>,
}

async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    Json(body): Json<UpdateBody>,
) -> Response {
    let mut editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let Some(key) = overlay_key(&id) else {
        return failure(StatusCode::NOT_FOUND, "no such overlay");
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let row = match find(&org, &key).await {
        Ok(row) => row,
        Err(response) => return response,
    };
    if row.state != "active" {
        return failure(StatusCode::CONFLICT, "the overlay is archived");
    }
    let label = match body.label.as_deref().map(clean_label).transpose() {
        Ok(label) => label.unwrap_or(row.label.clone()),
        Err(response) => return response,
    };
    let roles = match body.roles.as_ref() {
        Some(roles) => match known_roles(&org, roles).await {
            Ok(roles) => roles,
            Err(response) => return response,
        },
        None => row.roles.clone(),
    };
    let sort = body.sort.unwrap_or(row.sort).clamp(-1_000_000, 1_000_000);
    if let Some(document) = body.document.as_ref() {
        let page = match base_page(&state, &mut editor, &row.page).await {
            Ok(page) => page,
            Err(response) => return response,
        };
        if let Err(problems) = check(&page, document) {
            return refused(problems);
        }
    }
    let draft_clause = if body.document.is_some() {
        ", draft = $draft, draft_by = $user"
    } else {
        ""
    };
    let saved = org
        .query(format!(
            "UPDATE type::record('ui_overlays', $key) SET label = $label, roles = $roles, \
             sort = $sort{draft_clause};"
        ))
        .bind(("key", key))
        .bind(("label", label))
        .bind(("roles", roles.clone()))
        .bind(("sort", sort))
        .bind(("draft", body.document))
        .bind(("user", editor.user_id.clone()))
        .await
        .and_then(|response| response.check());
    if let Err(error) = saved {
        return database_error("save overlay", error);
    }
    // Roles and order apply to the published version at once.
    if roles != row.roles || sort != row.sort {
        page_changed(&state, editor.org_db(), &row.page);
    }
    Json(json!({ "ok": true })).into_response()
}

async fn discard_draft(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let Some(key) = overlay_key(&id) else {
        return failure(StatusCode::NOT_FOUND, "no such overlay");
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    match org
        .query("UPDATE type::record('ui_overlays', $key) SET draft = NONE, draft_by = NONE;")
        .bind(("key", key))
        .await
        .and_then(|response| response.check())
    {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(error) => database_error("discard overlay draft", error),
    }
}

#[derive(Debug, Default, Deserialize)]
struct PreviewBody {
    #[serde(default)]
    document: Option<Value>,
    /// Preview as someone who holds only this role (none: as someone with no role).
    #[serde(default)]
    role: Option<String>,
}

async fn preview(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    body: Option<Json<PreviewBody>>,
) -> Response {
    let mut editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let body = body.map(|Json(body)| body).unwrap_or_default();
    let Some(key) = overlay_key(&id) else {
        return failure(StatusCode::NOT_FOUND, "no such overlay");
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let row = match find(&org, &key).await {
        Ok(row) => row,
        Err(response) => return response,
    };
    let mut page = match base_page(&state, &mut editor, &row.page).await {
        Ok(page) => page,
        Err(response) => return response,
    };
    let document = body
        .document
        .or(row.draft.clone())
        .or(row.published.clone())
        .unwrap_or_else(|| json!({ "ops": [] }));
    if let Err(problems) = check(&page, &document) {
        return refused(problems);
    }
    let role = body.role.filter(|role| !role.is_empty());
    let roles: Vec<String> = role.iter().cloned().collect();
    // The page's other published overlays, in order, with this one's document in its place.
    let siblings = match of_page(&org, &row.page).await {
        Ok(rows) => rows,
        Err(response) => return response,
    };
    let mut ordered: Vec<(bool, Value)> = Vec::new();
    for sibling in siblings.iter().filter(|s| s.state == "active") {
        let document = if sibling.id == row.id {
            Some(document.clone())
        } else {
            sibling.published.clone()
        };
        let applies = sibling.roles.is_empty() || sibling.roles.iter().any(|r| roles.contains(r));
        if let Some(document) = document
            && (applies || sibling.id == row.id)
        {
            ordered.push((!sibling.roles.is_empty(), document));
        }
    }
    ordered.sort_by_key(|(has_roles, _)| *has_roles);
    let documents: Vec<&Value> = ordered.iter().map(|(_, document)| document).collect();
    let skipped = preview_overlays(&mut page, &documents, roles);
    Json(json!({ "page": page.tree, "skipped": skipped })).into_response()
}

// ---- publishing ------------------------------------------------------------------------------

fn page_changed(state: &AppState, org_db: &str, page: &str) {
    overlay_store::invalidate(state, org_db, page);
    crate::plugins_changed(state, org_db);
}

struct Publication {
    document: Value,
    action: &'static str,
    reason: Option<String>,
    clear_draft: bool,
}

async fn publish_document(
    state: &AppState,
    org: &Db,
    editor: &Editor,
    row: &OverlayRow,
    key: &str,
    publication: Publication,
) -> Response {
    let Publication {
        document,
        action,
        reason,
        clear_draft,
    } = publication;
    let version = row.version + 1;
    let draft_clause = if clear_draft {
        ", draft = NONE, draft_by = NONE"
    } else {
        ""
    };
    let written = org
        .query(format!(
            "BEGIN TRANSACTION; \
             UPDATE type::record('ui_overlays', $key) SET published = $document, version = $version, \
                 schema_version = $schema, published_by = $user, published_at = time::now(){draft_clause}; \
             CREATE ui_overlay_versions SET overlay = type::record('ui_overlays', $key), version = $version, \
                 document = $document, roles = $roles, action = $action, author = $user, reason = $reason; \
             COMMIT TRANSACTION;"
        ))
        .bind(("key", key.to_string()))
        .bind(("document", document))
        .bind(("version", version))
        .bind(("schema", SCHEMA_VERSION))
        .bind(("roles", row.roles.clone()))
        .bind(("user", editor.user_id.clone()))
        .bind(("action", action.to_string()))
        .bind(("reason", reason.clone()))
        .await
        .and_then(|response| response.check());
    if let Err(error) = written {
        return database_error(action, error);
    }
    page_changed(state, editor.org_db(), &row.page);
    log::info!(
        "{} overlay `{}` on `{}` in `{}`: {action} as version {version} by {}{}",
        editor.identity.audit.request_id,
        row.label,
        row.page,
        editor.org_db(),
        editor.user_id,
        reason
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default()
    );
    Json(json!({ "ok": true, "version": version })).into_response()
}

#[derive(Debug, Default, Deserialize)]
struct PublishBody {
    #[serde(default)]
    reason: Option<String>,
}

async fn publish(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    body: Option<Json<PublishBody>>,
) -> Response {
    let mut editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let body = body.map(|Json(body)| body).unwrap_or_default();
    publish_overlay(&state, &mut editor, &id, None, body.reason).await
}

/// Publish `document`, or the overlay's draft when it is `None`, as a new version.
async fn publish_overlay(
    state: &AppState,
    editor: &mut Editor,
    id: &str,
    document: Option<Value>,
    reason: Option<String>,
) -> Response {
    let Some(key) = overlay_key(id) else {
        return failure(StatusCode::NOT_FOUND, "no such overlay");
    };
    let org = match org_db(state, editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let row = match find(&org, &key).await {
        Ok(row) => row,
        Err(response) => return response,
    };
    if row.state != "active" {
        return failure(StatusCode::CONFLICT, "the overlay is archived");
    }
    let from_draft = document.is_none();
    let Some(document) = document.or_else(|| row.draft.clone()) else {
        return failure(StatusCode::CONFLICT, "there is no draft to publish");
    };
    // Checked again: a plugin may have changed the page since the draft was saved.
    let page = match base_page(state, editor, &row.page).await {
        Ok(page) => page,
        Err(response) => return response,
    };
    if let Err(problems) = check(&page, &document) {
        return refused(problems);
    }
    let publication = Publication {
        document,
        action: "publish",
        reason: clean_reason(reason),
        clear_draft: from_draft,
    };
    publish_document(state, &org, editor, &row, &key, publication).await
}

#[derive(Debug, Deserialize)]
struct RevertBody {
    version: i64,
    #[serde(default)]
    reason: Option<String>,
}

async fn revert(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    Json(body): Json<RevertBody>,
) -> Response {
    let mut editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    revert_overlay(&state, &mut editor, &id, body.version, body.reason).await
}

/// Publish version `version` of the overlay again (0: no changes); an archived overlay comes back.
async fn revert_overlay(
    state: &AppState,
    editor: &mut Editor,
    id: &str,
    version: i64,
    reason: Option<String>,
) -> Response {
    let body = RevertBody { version, reason };
    let Some(key) = overlay_key(id) else {
        return failure(StatusCode::NOT_FOUND, "no such overlay");
    };
    let org = match org_db(state, editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let row = match find(&org, &key).await {
        Ok(row) => row,
        Err(response) => return response,
    };
    let document = if body.version == 0 {
        json!({ "schema_version": SCHEMA_VERSION, "ops": [] })
    } else {
        let found = org
            .query(
                "SELECT VALUE document FROM ui_overlay_versions \
                 WHERE overlay = type::record('ui_overlays', $key) AND version = $version LIMIT 1;",
            )
            .bind(("key", key.clone()))
            .bind(("version", body.version))
            .await
            .and_then(|response| response.check());
        let documents: Vec<Value> = match found {
            Ok(mut response) => response.take(0).unwrap_or_default(),
            Err(error) => return database_error("find overlay version", error),
        };
        let Some(document) = documents.into_iter().next() else {
            return failure(StatusCode::NOT_FOUND, "no such version");
        };
        document
    };
    let page = match base_page(state, editor, &row.page).await {
        Ok(page) => page,
        Err(response) => return response,
    };
    if let Err(problems) = check(&page, &document) {
        return refused(problems);
    }
    let reason =
        clean_reason(body.reason).or_else(|| Some(format!("back to version {}", body.version)));
    let publication = Publication {
        document,
        action: "revert",
        reason,
        clear_draft: false,
    };
    // Reverting an archived overlay brings it back.
    if row.state != "active"
        && let Err(error) = org
            .query("UPDATE type::record('ui_overlays', $key) SET state = 'active';")
            .bind(("key", key.clone()))
            .await
            .and_then(|response| response.check())
    {
        return database_error("restore overlay", error);
    }
    publish_document(state, &org, editor, &row, &key, publication).await
}

async fn archive(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    body: Option<Json<PublishBody>>,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let body = body.map(|Json(body)| body).unwrap_or_default();
    let Some(key) = overlay_key(&id) else {
        return failure(StatusCode::NOT_FOUND, "no such overlay");
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let row = match find(&org, &key).await {
        Ok(row) => row,
        Err(response) => return response,
    };
    let version = row.version + 1;
    let written = org
        .query(
            "BEGIN TRANSACTION; \
             UPDATE type::record('ui_overlays', $key) SET state = 'archived', version = $version; \
             CREATE ui_overlay_versions SET overlay = type::record('ui_overlays', $key), version = $version, \
                 document = $document, roles = $roles, action = 'archive', author = $user, reason = $reason; \
             COMMIT TRANSACTION;",
        )
        .bind(("key", key))
        .bind(("version", version))
        .bind(("document", row.published.clone().unwrap_or_else(|| json!({ "ops": [] }))))
        .bind(("roles", row.roles.clone()))
        .bind(("user", editor.user_id.clone()))
        .bind(("reason", clean_reason(body.reason)))
        .await
        .and_then(|response| response.check());
    if let Err(error) = written {
        return database_error("archive overlay", error);
    }
    page_changed(&state, editor.org_db(), &row.page);
    log::info!(
        "{} overlay `{}` on `{}` in `{}` archived by {}",
        editor.identity.audit.request_id,
        row.label,
        row.page,
        editor.org_db(),
        editor.user_id
    );
    Json(json!({ "ok": true })).into_response()
}

// ---- export and import -----------------------------------------------------------------------

async fn export(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    let rows: Vec<OverlayRow> = match org
        .query(format!(
            "SELECT {OVERLAY_FIELDS} FROM ui_overlays \
             WHERE state = 'active' AND published != NONE ORDER BY page ASC, sort ASC, id ASC;"
        ))
        .await
        .and_then(|response| response.check())
    {
        Ok(mut response) => response.take(0).unwrap_or_default(),
        Err(error) => return database_error("export overlays", error),
    };
    let overlays: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "page": row.page,
                "model": row.model,
                "label": row.label,
                "roles": row.roles,
                "sort": row.sort,
                "document": row.published,
            })
        })
        .collect();
    Json(json!({
        "kind": "aether.overlays",
        "schema_version": SCHEMA_VERSION,
        "overlays": overlays,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct ImportItem {
    page: String,
    label: String,
    #[serde(default)]
    roles: Value,
    #[serde(default)]
    sort: Option<i64>,
    document: Value,
}

#[derive(Debug, Deserialize)]
struct ImportBody {
    #[serde(default)]
    kind: Option<String>,
    overlays: Vec<ImportItem>,
    #[serde(default)]
    reason: Option<String>,
}

/// Check every overlay of an export against this organization's pages, and publish them all
/// only when every one passes. An imported overlay with the same page and label as an active
/// one becomes a new version of it; others are added.
async fn import(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<ImportBody>,
) -> Response {
    let mut editor = match editor(&state, &headers, peer, &uri).await {
        Ok(editor) => editor,
        Err(response) => return response,
    };
    if body
        .kind
        .as_deref()
        .is_some_and(|kind| kind != "aether.overlays")
    {
        return problem("/kind", "not an overlay export");
    }
    if body.overlays.len() > MAX_IMPORT {
        return problem("/overlays", format!("at most {MAX_IMPORT} overlays"));
    }
    let org = match org_db(&state, &editor).await {
        Ok(org) => org,
        Err(response) => return response,
    };
    // Check everything first.
    let mut problems = Vec::new();
    let mut checked: Vec<(String, Option<String>, String, Vec<String>, i64, Value)> = Vec::new();
    for (index, item) in body.overlays.into_iter().enumerate() {
        let at = format!("/overlays/{index}");
        let label = match clean_label(&item.label) {
            Ok(label) => label,
            Err(_) => {
                problems.push(Problem {
                    path: format!("{at}/label"),
                    message: "1 to 80 characters of plain text".into(),
                });
                continue;
            }
        };
        let page = match base_page(&state, &mut editor, &item.page).await {
            Ok(page) => page,
            Err(_) => {
                problems.push(Problem {
                    path: format!("{at}/page"),
                    message: format!(
                        "`{}` is not a page of this organization's plugins that shows a model",
                        item.page
                    ),
                });
                continue;
            }
        };
        if let Err(found) = check(&page, &item.document) {
            problems.extend(found.into_iter().map(|problem| Problem {
                path: format!("{at}{}", problem.path),
                message: problem.message,
            }));
            continue;
        }
        let roles = match known_roles(&org, &item.roles).await {
            Ok(roles) => roles,
            Err(_) => {
                problems.push(Problem {
                    path: format!("{at}/roles"),
                    message: "names a role this organization does not have".into(),
                });
                continue;
            }
        };
        let model = page.model.as_ref().map(|model| model.name.clone());
        checked.push((
            page.route,
            model,
            label,
            roles,
            item.sort.unwrap_or(0),
            item.document,
        ));
    }
    if !problems.is_empty() {
        return refused(problems);
    }
    let reason = clean_reason(body.reason).or_else(|| Some("imported".into()));
    let mut pages = std::collections::BTreeSet::new();
    let mut imported = 0usize;
    for (page, model, label, roles, sort, document) in checked {
        let existing = match of_page(&org, &page).await {
            Ok(rows) => rows
                .into_iter()
                .find(|row| row.state == "active" && row.label == label),
            Err(response) => return response,
        };
        let version = existing.as_ref().map_or(0, |row| row.version) + 1;
        let query = if existing.is_some() {
            "BEGIN TRANSACTION; \
             LET $overlay = type::record('ui_overlays', $key); \
             UPDATE $overlay SET roles = $roles, sort = $sort, published = $document, version = $version, \
                 published_by = $user, published_at = time::now(); \
             CREATE ui_overlay_versions SET overlay = $overlay, version = $version, document = $document, \
                 roles = $roles, action = 'import', author = $user, reason = $reason; \
             COMMIT TRANSACTION;"
        } else {
            "BEGIN TRANSACTION; \
             LET $overlay = (CREATE ui_overlays SET page = $page, model = $model, label = $label, roles = $roles, \
                 sort = $sort, state = 'active', schema_version = $schema, published = $document, version = $version, \
                 created_by = $user, published_by = $user, published_at = time::now() RETURN VALUE id)[0]; \
             CREATE ui_overlay_versions SET overlay = $overlay, version = $version, document = $document, \
                 roles = $roles, action = 'import', author = $user, reason = $reason; \
             COMMIT TRANSACTION;"
        };
        let key = existing
            .as_ref()
            .and_then(|row| overlay_key(&row.id))
            .unwrap_or_default();
        let written = org
            .query(query)
            .bind(("key", key))
            .bind(("page", page.clone()))
            .bind(("model", model))
            .bind(("label", label))
            .bind(("roles", roles))
            .bind(("sort", sort))
            .bind(("schema", SCHEMA_VERSION))
            .bind(("document", document))
            .bind(("version", version))
            .bind(("user", editor.user_id.clone()))
            .bind(("reason", reason.clone()))
            .await
            .and_then(|response| response.check());
        if let Err(error) = written {
            return database_error("import overlay", error);
        }
        imported += 1;
        pages.insert(page);
    }
    for page in &pages {
        overlay_store::invalidate(&state, editor.org_db(), page);
    }
    crate::plugins_changed(&state, editor.org_db());
    log::info!(
        "{} imported {imported} overlays into `{}` by {}",
        editor.identity.audit.request_id,
        editor.org_db(),
        editor.user_id
    );
    Json(json!({ "ok": true, "imported": imported })).into_response()
}

/// Let plugins use `overlay::*` in this process: they publish through the editor's own code.
pub fn install(state: &AppState) {
    let _ = state
        .overlays
        .set(std::sync::Arc::new(PluginOverlays { state: state.clone() }));
}

/// `overlay::*` for plugins: the editor's publish and revert, for the person the call acts for
/// (who needs `ui.customize`) or for the kernel itself (a job, the command line).
struct PluginOverlays {
    state: AppState,
}

impl PluginOverlays {
    /// Whether `user` (`users:…`) is an active developer, from the core user record.
    async fn is_developer(&self, user: &str) -> Result<bool, String> {
        let failed = |error: surrealdb::Error| {
            log::error!("overlay command developer check: {error}");
            "database error".to_string()
        };
        let core = self.state.core().await.map_err(failed)?;
        let mut response = core
            .query("SELECT VALUE is_active = true AND is_super_user = true FROM type::record($user);")
            .bind(("user", user.to_string()))
            .await
            .and_then(|response| response.check())
            .map_err(failed)?;
        let flags: Vec<bool> = response.take(0).map_err(failed)?;
        Ok(flags.first().copied().unwrap_or(false))
    }

    async fn editor(&self, org: &str, actor: &Actor, request_id: &str) -> Result<Editor, String> {
        let (user_id, for_kernel) = match actor {
            Actor::User(id) => {
                // A developer may customize, as in the editor (their session says so there).
                let is_developer = self.is_developer(id).await?;
                let allowed = has_permission(
                    &self.state.fresh_session(),
                    &self.state.namespace,
                    org,
                    id,
                    is_developer,
                    UI_CUSTOMIZE,
                )
                .await
                .map_err(|error| {
                    log::error!("overlay command permission check: {error}");
                    "database error".to_string()
                })?;
                if !allowed {
                    return Err("the person this call acts for needs the ui.customize permission".into());
                }
                (id.clone(), false)
            }
            Actor::System(name) => (name.clone(), true),
            Actor::Visitor(_) | Actor::Anonymous => {
                return Err("overlays are published by a member with ui.customize or by the kernel".into());
            }
        };
        Ok(Editor {
            identity: Identity {
                org_db: org.to_string(),
                session: None,
                actor: actor.clone(),
                foreign_user: false,
                client_ip: None,
                audit: AuditContext {
                    actor: actor.clone(),
                    request_id: request_id.to_string(),
                    ip: None,
                    user_agent: Some("plugin: overlay command".into()),
                },
                new_visitor_token: None,
                rule_cache: Default::default(),
                token: None,
            },
            user_id,
            for_kernel,
        })
    }
}

/// The JSON of a successful answer, or what went wrong in one line.
async fn answer(response: Response) -> Result<Value, String> {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .map_err(|error| error.to_string())?;
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(body);
    }
    if let Some(errors) = body.get("errors").and_then(Value::as_array) {
        let lines: Vec<String> = errors
            .iter()
            .map(|error| {
                format!(
                    "{}: {}",
                    error.get("path").and_then(Value::as_str).unwrap_or(""),
                    error.get("message").and_then(Value::as_str).unwrap_or("")
                )
            })
            .collect();
        return Err(lines.join("; "));
    }
    Err(body
        .get("error")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| status.to_string()))
}

#[async_trait::async_trait]
impl aether_core::kernel::OverlayHandle for PluginOverlays {
    async fn get(&self, org: &str, page: &str) -> Result<Value, String> {
        let route = normalize_route(page).ok_or("not a page route")?;
        let overlays = overlay_store::published_for_page(&self.state, org, &route)
            .await
            .map_err(|error| {
                log::error!("overlay::get: {error}");
                "database error".to_string()
            })?;
        Ok(json!({ "page": route, "overlays": overlays }))
    }

    async fn apply(
        &self,
        org: &str,
        actor: &Actor,
        request_id: &str,
        overlay: &str,
        document: Option<Value>,
        reason: Option<String>,
    ) -> Result<Value, String> {
        let mut editor = self.editor(org, actor, request_id).await?;
        answer(publish_overlay(&self.state, &mut editor, overlay, document, reason).await).await
    }

    async fn revert(
        &self,
        org: &str,
        actor: &Actor,
        request_id: &str,
        overlay: &str,
        version: i64,
        reason: Option<String>,
    ) -> Result<Value, String> {
        let mut editor = self.editor(org, actor, request_id).await?;
        answer(revert_overlay(&self.state, &mut editor, overlay, version, reason).await).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_routes() {
        assert_eq!(normalize_route("crm/deals").as_deref(), Some("/crm/deals"));
        assert_eq!(
            normalize_route("/crm/deals/{id}/").as_deref(),
            Some("/crm/deals/{id}")
        );
        assert_eq!(normalize_route("").as_deref(), Some("/"));
        assert!(normalize_route("/a?b").is_none());
        assert!(normalize_route("/a b").is_none());
    }

    #[test]
    fn reads_overlay_keys() {
        assert_eq!(overlay_key("ui_overlays:abc123").as_deref(), Some("abc123"));
        assert_eq!(overlay_key("abc_1").as_deref(), Some("abc_1"));
        assert!(overlay_key("ui_overlays:a;b").is_none());
        assert!(overlay_key("").is_none());
    }
}
