//! Saved views of a list: a search (filter, free text, grouping), an order and the columns,
//! kept for one person or shared with a role or the whole organization
//! (docs/architecture/customization.md, "Saved views").
//!
//! | Route | Does |
//! |---|---|
//! | `GET /api/ui/views?model=…` | the views the caller may use for the model, and which one is their default |
//! | `POST /api/ui/views` | save a view |
//! | `PUT /api/ui/views/{id}` | change a view (any field of the create body) |
//! | `DELETE /api/ui/views/{id}` | delete a view |
//!
//! Views live in the organization's database (`ui_views`). A view stores only the query: the
//! list runs it as the viewer, so a shared view shows each person only what they may read.
//! Anyone may keep private views; sharing (`visibility` `org` or `role:<role>`), and changing
//! or deleting a shared view someone else made, needs `ui.customize`.
//!
//! The per-person saved searches the kernel kept before (core `search_favorites`, which had no
//! organization) are copied into the organization the first time the person lists views for that
//! model there. `/api/ui/search/favorites` still answers, on this store.

use std::net::SocketAddr;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{delete, get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use surrealdb::types::SurrealValue;

use aether_core::roles::permission::UI_CUSTOMIZE;
use aether_core::state::{AppState, Db};

use crate::ui_member::{Member, database_error, failure, holds, member, roles};

/// Most views one person may own in an organization.
pub const MAX_PER_USER: i64 = 200;
const MAX_LABEL: usize = 120;
const MAX_FILTER_BYTES: usize = 16 * 1024;
const MAX_Q: usize = 500;
const MAX_GROUP_BY: usize = 10;
const MAX_COLUMNS: usize = 200;
const MAX_NAME: usize = 64;
const MAX_MODEL: usize = 128;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/views", get(list).post(create))
        .route("/api/ui/views/{id}", put(update).delete(remove))
        // The older name, kept for clients that still use it.
        .route("/api/ui/search/favorites", get(list_favorites).post(create))
        .route("/api/ui/search/favorites/{id}", delete(remove))
}

// ---- the stored view -------------------------------------------------------------------------

/// One column of a view, in the order shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnChoice {
    pub field: String,
    #[serde(default = "shown")]
    pub visible: bool,
}

fn shown() -> bool {
    true
}

#[derive(Debug, Deserialize, SurrealValue)]
struct ViewRow {
    id: Option<String>,
    owner: String,
    model: String,
    label: String,
    filter: Option<Value>,
    q: Option<String>,
    group_by: Option<Vec<String>>,
    sort_order: Option<String>,
    columns: Option<Value>,
    visibility: Option<String>,
    is_default: Option<bool>,
    date_updated: Option<String>,
}

const SELECT_VIEW: &str = "SELECT <string> id AS id, owner, model, label, filter, q, group_by, \
     sort_order, columns, visibility, is_default, <string> date_updated AS date_updated FROM ui_views";

fn row_id(raw: Option<&str>) -> String {
    let raw = raw.unwrap_or_default();
    let key = raw.strip_prefix("ui_views:").unwrap_or(raw);
    key.trim_start_matches('⟨').trim_end_matches('⟩').to_string()
}

/// A view as the web app gets it: `mine` and `can_edit` are for the caller.
fn to_json(row: ViewRow, user_id: &str, can_customize: bool) -> Value {
    let visibility = row.visibility.unwrap_or_else(|| "private".into());
    let mine = row.owner == user_id;
    let can_edit = mine && visibility == "private" || mine && can_customize || can_customize && visibility != "private";
    json!({
        "id": row_id(row.id.as_deref()),
        "model": row.model,
        "label": row.label,
        "filter": match row.filter { Some(Value::Object(map)) => Value::Object(map), _ => json!({}) },
        "q": row.q,
        "group_by": row.group_by.unwrap_or_default(),
        "order": row.sort_order,
        "columns": row.columns.filter(Value::is_array),
        "visibility": visibility,
        "is_default": row.is_default.unwrap_or(false),
        "mine": mine,
        "can_edit": can_edit,
        "date_updated": row.date_updated,
    })
}

// ---- checking what a client sends ------------------------------------------------------------

fn is_name(value: &str, extra: &[char]) -> bool {
    !value.is_empty()
        && value.len() <= MAX_NAME
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || extra.contains(&c))
}

fn check_model(model: &str) -> Result<String, String> {
    let model = model.trim();
    if model.is_empty() || model.len() > MAX_MODEL || !model.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
        return Err("`model` must be a model name".into());
    }
    Ok(model.to_string())
}

fn check_label(label: &str) -> Result<String, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("`label` is required".into());
    }
    if label.chars().count() > MAX_LABEL {
        return Err(format!("`label` is longer than {MAX_LABEL} characters"));
    }
    Ok(label.to_string())
}

fn check_filter(filter: Map<String, Value>) -> Result<Value, String> {
    let filter = Value::Object(filter);
    let size = serde_json::to_string(&filter).map(|text| text.len()).unwrap_or(usize::MAX);
    if size > MAX_FILTER_BYTES {
        return Err(format!("`filter` is larger than {} KB", MAX_FILTER_BYTES / 1024));
    }
    Ok(filter)
}

fn check_q(q: Option<String>) -> Result<Option<String>, String> {
    let q = q.map(|q| q.trim().to_string()).filter(|q| !q.is_empty());
    if q.as_ref().is_some_and(|q| q.chars().count() > MAX_Q) {
        return Err(format!("`q` is longer than {MAX_Q} characters"));
    }
    Ok(q)
}

fn check_group_by(group_by: Vec<String>) -> Result<Vec<String>, String> {
    if group_by.len() > MAX_GROUP_BY {
        return Err(format!("`group_by` has more than {MAX_GROUP_BY} fields"));
    }
    if let Some(bad) = group_by.iter().find(|field| !is_name(field, &['.', ':'])) {
        return Err(format!("`group_by`: `{bad}` is not a field name"));
    }
    Ok(group_by)
}

/// `field` or `-field` (descending), as the list sends it to its source.
fn check_order(order: Option<String>) -> Result<Option<String>, String> {
    let order = order.map(|order| order.trim().to_string()).filter(|order| !order.is_empty());
    if let Some(order) = &order
        && !is_name(order.strip_prefix('-').unwrap_or(order), &['.'])
    {
        return Err("`order` must be a field name, with `-` in front for descending".into());
    }
    Ok(order)
}

fn check_columns(columns: Option<Vec<ColumnChoice>>) -> Result<Option<Value>, String> {
    let Some(columns) = columns else {
        return Ok(None);
    };
    if columns.len() > MAX_COLUMNS {
        return Err(format!("`columns` has more than {MAX_COLUMNS} entries"));
    }
    if let Some(bad) = columns.iter().find(|column| !is_name(&column.field, &['.'])) {
        return Err(format!("`columns`: `{}` is not a field name", bad.field));
    }
    Ok(Some(serde_json::to_value(columns).unwrap_or(Value::Null)))
}

/// `private`, `org` or `role:<role>`.
fn check_visibility(visibility: Option<String>) -> Result<String, String> {
    let visibility = visibility.unwrap_or_else(|| "private".into());
    let valid = match visibility.as_str() {
        "private" | "org" => true,
        other => other.strip_prefix("role:").is_some_and(|role| is_name(role, &['.', '-'])),
    };
    if !valid {
        return Err("`visibility` must be \"private\", \"org\" or \"role:<role>\"".into());
    }
    Ok(visibility)
}

fn invalid(message: String) -> Response {
    failure(StatusCode::BAD_REQUEST, &message)
}

// ---- reading -----------------------------------------------------------------------------------

async fn org(state: &AppState, member: &Member) -> Result<Db, Response> {
    state
        .org(&member.org_db)
        .await
        .map_err(|error| database_error("views: organization", error))
}

/// The visibilities `roles` give access to: `org` and `role:<each>`.
fn reachable(roles: &[String]) -> Vec<String> {
    std::iter::once("org".to_string())
        .chain(roles.iter().map(|role| format!("role:{role}")))
        .collect()
}

/// The default among `rows` for this person: their own, then one shared with a role they hold,
/// then one shared with the organization.
fn default_id(rows: &[Value]) -> Option<String> {
    let defaults = rows.iter().filter(|row| row["is_default"] == true);
    let rank = |row: &&Value| {
        if row["mine"] == true {
            0
        } else if row["visibility"].as_str().is_some_and(|v| v.starts_with("role:")) {
            1
        } else {
            2
        }
    };
    defaults.min_by_key(rank).and_then(|row| row["id"].as_str().map(str::to_string))
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    model: String,
}

async fn list_views(state: &AppState, member: &Member, model: &str) -> Result<(Vec<Value>, Option<String>), Response> {
    let model = check_model(model).map_err(invalid)?;
    let org_db = org(state, member).await?;
    import_legacy(state, &org_db, member, &model).await;
    let roles = roles(state, member).await?;
    let can_customize = holds(state, member, UI_CUSTOMIZE).await?;
    let mut response = org_db
        .query(format!(
            "{SELECT_VIEW} WHERE model = $model AND (owner = $user OR visibility IN $reachable) ORDER BY label;"
        ))
        .bind(("model", model))
        .bind(("user", member.user_id.clone()))
        .bind(("reachable", reachable(&roles)))
        .await
        .and_then(|response| response.check())
        .map_err(|error| database_error("views: list", error))?;
    let rows: Vec<ViewRow> = response.take(0).map_err(|error| database_error("views: list", error))?;
    let views: Vec<Value> = rows
        .into_iter()
        .map(|row| to_json(row, &member.user_id, can_customize))
        .collect();
    let default = default_id(&views);
    Ok((views, default))
}

async fn list(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Query(query): Query<ListQuery>,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    match list_views(&state, &member, &query.model).await {
        Ok((views, default)) => Json(json!({ "views": views, "default": default })).into_response(),
        Err(response) => response,
    }
}

/// The older answer shape, `{ favorites: [...] }`.
async fn list_favorites(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Query(query): Query<ListQuery>,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    match list_views(&state, &member, &query.model).await {
        Ok((views, _)) => Json(json!({ "favorites": views })).into_response(),
        Err(response) => response,
    }
}

/// Copy the person's saved searches for `model` from the core database, once per organization.
/// A failure is logged and the list goes on without them.
async fn import_legacy(state: &AppState, org_db: &Db, member: &Member, model: &str) {
    let marker = format!("views.imported.{model}");
    let done = org_db
        .query("SELECT VALUE <string> id FROM user_ui_prefs WHERE user_id = $user AND key = $key LIMIT 1;")
        .bind(("user", member.user_id.clone()))
        .bind(("key", marker.clone()))
        .await
        .and_then(|response| response.check())
        .and_then(|mut response| response.take::<Vec<String>>(0).map(|ids| ids.len()));
    match done {
        Ok(0) => {}
        Ok(_) => return,
        Err(error) => {
            log::warn!("views: legacy import check in `{}`: {error}", member.org_db);
            return;
        }
    }
    let legacy = match crate::search_favorites::list_for_user(state, &member.user_id, model).await {
        Ok(rows) => rows,
        Err(error) => {
            log::warn!("views: reading legacy favorites: {error}");
            return;
        }
    };
    let mut query = String::from("BEGIN TRANSACTION;");
    for index in 0..legacy.len() {
        query.push_str(&format!(
            " CREATE ui_views SET owner = $user, model = $model, label = $label{index}, filter = $filter{index}, \
              q = $q{index}, group_by = $group{index}, visibility = 'private', is_default = $default{index}, \
              legacy_id = $legacy{index};"
        ));
    }
    // The marker says the copy was made, so a view the person deletes later is not copied again.
    query.push_str(" CREATE user_ui_prefs SET user_id = $user, key = $key, value = true;");
    query.push_str(" COMMIT TRANSACTION;");
    let mut pending = org_db
        .query(query)
        .bind(("user", member.user_id.clone()))
        .bind(("model", model.to_string()))
        .bind(("key", marker));
    for (index, favorite) in legacy.into_iter().enumerate() {
        pending = pending
            .bind((format!("label{index}"), favorite.label))
            .bind((format!("filter{index}"), Value::Object(favorite.filter)))
            .bind((format!("q{index}"), favorite.q))
            .bind((format!("group{index}"), favorite.group_by))
            .bind((format!("default{index}"), favorite.is_default))
            .bind((format!("legacy{index}"), favorite.id));
    }
    if let Err(error) = pending.await.and_then(|response| response.check()) {
        log::warn!("views: legacy import in `{}`: {error}", member.org_db);
    }
}

// ---- writing -----------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CreateBody {
    model: String,
    label: String,
    #[serde(default)]
    filter: Map<String, Value>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    group_by: Vec<String>,
    #[serde(default)]
    order: Option<String>,
    #[serde(default)]
    columns: Option<Vec<ColumnChoice>>,
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    is_default: bool,
}

/// A view's fields once checked.
struct Checked {
    model: String,
    label: String,
    filter: Value,
    q: Option<String>,
    group_by: Vec<String>,
    order: Option<String>,
    columns: Option<Value>,
    visibility: String,
    is_default: bool,
}

fn check(body: CreateBody) -> Result<Checked, String> {
    Ok(Checked {
        model: check_model(&body.model)?,
        label: check_label(&body.label)?,
        filter: check_filter(body.filter)?,
        q: check_q(body.q)?,
        group_by: check_group_by(body.group_by)?,
        order: check_order(body.order)?,
        columns: check_columns(body.columns)?,
        visibility: check_visibility(body.visibility)?,
        is_default: body.is_default,
    })
}

/// Clear the other defaults this one replaces: the owner's private ones, or the shared ones for
/// the same audience.
const CLEAR_DEFAULTS: &str = "IF $is_default { \
     IF $visibility = 'private' { \
         UPDATE ui_views SET is_default = false WHERE model = $model AND owner = $user AND visibility = 'private' AND id != $id; \
     } ELSE { \
         UPDATE ui_views SET is_default = false WHERE model = $model AND visibility = $visibility AND id != $id; \
     }; \
 };";

async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<CreateBody>,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    let view = match check(body) {
        Ok(view) => view,
        Err(message) => return invalid(message),
    };
    let can_customize = match holds(&state, &member, UI_CUSTOMIZE).await {
        Ok(can) => can,
        Err(response) => return response,
    };
    if view.visibility != "private" && !can_customize {
        return failure(StatusCode::FORBIDDEN, "sharing a view needs the ui.customize permission");
    }
    let org_db = match org(&state, &member).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let count = org_db
        .query("SELECT VALUE count() FROM ui_views WHERE owner = $user GROUP ALL;")
        .bind(("user", member.user_id.clone()))
        .await
        .and_then(|response| response.check())
        .map(|mut response| response.take::<Vec<i64>>(0).unwrap_or_default().first().copied().unwrap_or(0));
    match count {
        Ok(count) if count >= MAX_PER_USER => {
            return failure(StatusCode::CONFLICT, &format!("you already have {MAX_PER_USER} saved views"));
        }
        Ok(_) => {}
        Err(error) => return database_error("views: count", error),
    }
    let created = org_db
        .query(format!(
            "BEGIN TRANSACTION; \
             LET $made = (CREATE ui_views SET owner = $user, model = $model, label = $label, filter = $filter, \
                 q = $q, group_by = $group_by, sort_order = $order, columns = $columns, visibility = $visibility, \
                 is_default = $is_default RETURN id)[0].id; \
             LET $id = $made; \
             {CLEAR_DEFAULTS} \
             COMMIT TRANSACTION; \
             {SELECT_VIEW} WHERE id = $made;"
        ))
        .bind(("user", member.user_id.clone()))
        .bind(("model", view.model))
        .bind(("label", view.label))
        .bind(("filter", view.filter))
        .bind(("q", view.q))
        .bind(("group_by", view.group_by))
        .bind(("order", view.order))
        .bind(("columns", view.columns))
        .bind(("visibility", view.visibility))
        .bind(("is_default", view.is_default))
        .await
        .and_then(|response| response.check());
    let mut response = match created {
        Ok(response) => response,
        Err(error) => return database_error("views: create", error),
    };
    let last = response.num_statements().saturating_sub(1);
    let rows: Vec<ViewRow> = response.take(last).unwrap_or_default();
    match rows.into_iter().next() {
        Some(row) => {
            let view = to_json(row, &member.user_id, can_customize);
            // Both names, so the older client (`favorite`) keeps working.
            Json(json!({ "view": view, "favorite": view })).into_response()
        }
        None => failure(StatusCode::INTERNAL_SERVER_ERROR, "the view was not saved"),
    }
}

/// The view `id` and whether `member` may change it.
async fn editable(
    state: &AppState,
    org_db: &Db,
    member: &Member,
    id: &str,
) -> Result<(ViewRow, bool), Response> {
    if !is_name(id, &['-']) {
        return Err(failure(StatusCode::NOT_FOUND, "view not found"));
    }
    let mut response = org_db
        .query(format!("{SELECT_VIEW} WHERE id = type::record('ui_views', $id);"))
        .bind(("id", id.to_string()))
        .await
        .and_then(|response| response.check())
        .map_err(|error| database_error("views: read", error))?;
    let rows: Vec<ViewRow> = response.take(0).map_err(|error| database_error("views: read", error))?;
    let Some(row) = rows.into_iter().next() else {
        return Err(failure(StatusCode::NOT_FOUND, "view not found"));
    };
    let mine = row.owner == member.user_id;
    let shared = row.visibility.as_deref().unwrap_or("private") != "private";
    let can_customize = holds(state, member, UI_CUSTOMIZE).await?;
    let visible = mine || shared;
    if !visible {
        return Err(failure(StatusCode::NOT_FOUND, "view not found"));
    }
    let allowed = if shared { can_customize } else { mine };
    if !allowed {
        return Err(failure(StatusCode::FORBIDDEN, "changing a shared view needs the ui.customize permission"));
    }
    Ok((row, can_customize))
}

#[derive(Debug, Deserialize)]
struct UpdateBody {
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    filter: Option<Map<String, Value>>,
    #[serde(default)]
    q: Option<Option<String>>,
    #[serde(default)]
    group_by: Option<Vec<String>>,
    #[serde(default)]
    order: Option<Option<String>>,
    #[serde(default)]
    columns: Option<Option<Vec<ColumnChoice>>>,
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    is_default: Option<bool>,
}

async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    Json(body): Json<UpdateBody>,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    let org_db = match org(&state, &member).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    let (row, can_customize) = match editable(&state, &org_db, &member, &id).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    // The whole view after the change, checked as on create.
    let merged = CreateBody {
        model: row.model.clone(),
        label: body.label.unwrap_or(row.label),
        filter: body.filter.unwrap_or_else(|| match row.filter {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        }),
        q: body.q.unwrap_or(row.q),
        group_by: body.group_by.unwrap_or(row.group_by.unwrap_or_default()),
        order: body.order.unwrap_or(row.sort_order),
        columns: body
            .columns
            .unwrap_or_else(|| row.columns.and_then(|columns| serde_json::from_value(columns).ok())),
        visibility: Some(body.visibility.unwrap_or(row.visibility.unwrap_or_else(|| "private".into()))),
        is_default: body.is_default.unwrap_or(row.is_default.unwrap_or(false)),
    };
    let view = match check(merged) {
        Ok(view) => view,
        Err(message) => return invalid(message),
    };
    if view.visibility != "private" && !can_customize {
        return failure(StatusCode::FORBIDDEN, "sharing a view needs the ui.customize permission");
    }
    let changed = org_db
        .query(format!(
            "BEGIN TRANSACTION; \
             LET $id = type::record('ui_views', $key); \
             UPDATE $id SET label = $label, filter = $filter, q = $q, group_by = $group_by, sort_order = $order, \
                 columns = $columns, visibility = $visibility, is_default = $is_default, date_updated = time::now(); \
             {CLEAR_DEFAULTS} \
             COMMIT TRANSACTION; \
             {SELECT_VIEW} WHERE id = type::record('ui_views', $key);"
        ))
        .bind(("key", id))
        .bind(("user", row.owner))
        .bind(("model", view.model))
        .bind(("label", view.label))
        .bind(("filter", view.filter))
        .bind(("q", view.q))
        .bind(("group_by", view.group_by))
        .bind(("order", view.order))
        .bind(("columns", view.columns))
        .bind(("visibility", view.visibility))
        .bind(("is_default", view.is_default))
        .await
        .and_then(|response| response.check());
    let mut response = match changed {
        Ok(response) => response,
        Err(error) => return database_error("views: update", error),
    };
    let last = response.num_statements().saturating_sub(1);
    let rows: Vec<ViewRow> = response.take(last).unwrap_or_default();
    match rows.into_iter().next() {
        Some(row) => Json(json!({ "view": to_json(row, &member.user_id, can_customize) })).into_response(),
        None => failure(StatusCode::NOT_FOUND, "view not found"),
    }
}

async fn remove(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    let org_db = match org(&state, &member).await {
        Ok(db) => db,
        Err(response) => return response,
    };
    if let Err(response) = editable(&state, &org_db, &member, &id).await {
        return response;
    }
    match org_db
        .query("DELETE type::record('ui_views', $id);")
        .bind(("id", id))
        .await
        .and_then(|response| response.check())
    {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(error) => database_error("views: delete", error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_is_private_org_or_a_role() {
        assert_eq!(check_visibility(None).unwrap(), "private");
        assert_eq!(check_visibility(Some("org".into())).unwrap(), "org");
        assert_eq!(check_visibility(Some("role:sales.manager".into())).unwrap(), "role:sales.manager");
        for bad in ["public", "role:", "role:a b", "role:x;y"] {
            assert!(check_visibility(Some(bad.into())).is_err(), "{bad}");
        }
    }

    #[test]
    fn order_is_a_field_with_an_optional_minus() {
        assert_eq!(check_order(Some("-amount".into())).unwrap().as_deref(), Some("-amount"));
        assert_eq!(check_order(Some("  ".into())).unwrap(), None);
        assert!(check_order(Some("amount desc".into())).is_err());
        assert!(check_order(Some("--amount".into())).is_err());
    }

    #[test]
    fn columns_and_group_by_are_field_names_within_limits() {
        let ok = vec![ColumnChoice { field: "title".into(), visible: true }];
        assert!(check_columns(Some(ok)).unwrap().is_some());
        let bad = vec![ColumnChoice { field: "x\"}".into(), visible: true }];
        assert!(check_columns(Some(bad)).is_err());
        assert!(check_group_by(vec!["stage".into(); MAX_GROUP_BY + 1]).is_err());
        assert!(check_group_by(vec!["expected_close:month".into()]).is_ok());
    }

    #[test]
    fn labels_and_filters_are_bounded() {
        assert!(check_label("  ").is_err());
        assert!(check_label(&"x".repeat(MAX_LABEL + 1)).is_err());
        let mut big = Map::new();
        big.insert("q".into(), Value::String("x".repeat(MAX_FILTER_BYTES)));
        assert!(check_filter(big).is_err());
    }

    #[test]
    fn the_own_default_wins_then_a_role_then_the_organization() {
        let view = |id: &str, mine: bool, visibility: &str| {
            json!({ "id": id, "mine": mine, "visibility": visibility, "is_default": true })
        };
        let all = vec![view("org", false, "org"), view("role", false, "role:sales"), view("own", true, "private")];
        assert_eq!(default_id(&all).as_deref(), Some("own"));
        assert_eq!(default_id(&all[..2]).as_deref(), Some("role"));
        assert_eq!(default_id(&all[..1]).as_deref(), Some("org"));
        let none = vec![json!({ "id": "a", "mine": true, "visibility": "private", "is_default": false })];
        assert_eq!(default_id(&none), None);
    }

    #[test]
    fn who_may_edit() {
        let row = |owner: &str, visibility: &str| ViewRow {
            id: Some("ui_views:a".into()),
            owner: owner.into(),
            model: "m".into(),
            label: "l".into(),
            filter: None,
            q: None,
            group_by: None,
            sort_order: None,
            columns: None,
            visibility: Some(visibility.into()),
            is_default: None,
            date_updated: None,
        };
        assert_eq!(to_json(row("user:a", "private"), "user:a", false)["can_edit"], true);
        assert_eq!(to_json(row("user:a", "org"), "user:a", false)["can_edit"], false);
        assert_eq!(to_json(row("user:b", "org"), "user:a", true)["can_edit"], true);
        assert_eq!(to_json(row("user:b", "role:x"), "user:a", false)["can_edit"], false);
        assert_eq!(to_json(row("user:a", "private"), "user:a", false)["id"], "a");
    }
}
