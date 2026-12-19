use aether_orm::find_session_by_token;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, Request, StatusCode},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};
use surrealdb::types::ToSql;

use crate::access::identity::SESSION_COOKIE;
use crate::access::organizations::membership_db_names;
use crate::application::settings::{
    SettingValue, SettingsError, clear_org_setting, count_overrides, get_effective_settings,
    get_org_effective_settings, get_org_setting, get_setting, list_catalog, list_org_catalog,
    set_setting,
};
use crate::org_admin::can_manage_admin_role;
use crate::state::{AppState, Databases};
use crate::tenancy::{OrgRef, resolve_org_slug};

/// Which settings a request is about. It is always the caller's choice (`?scope=`), never worked out
/// from the organization their session happens to be in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// What every organization uses until it sets its own value. For super users.
    Global,
    /// The current organization's own values. For its owner and administrators.
    #[default]
    Organization,
}

#[derive(Debug, Deserialize)]
pub struct LevelQuery {
    #[serde(default)]
    pub scope: Level,
}

#[derive(Debug, Deserialize)]
pub struct KeysQuery {
    /// Comma-separated keys: `?keys=auth.primary_method,auth.enabled_methods`
    pub keys: Option<String>,
    #[serde(default)]
    pub scope: Level,
}

#[derive(Debug, Deserialize)]
pub struct UpdateBody {
    pub value: JsonValue,
}

/// Session `org_database_id` is already a Surreal DB name (`hrms_org`), not a public slug.
fn org_ref_from_db(db_name: &str) -> OrgRef {
    OrgRef {
        slug: db_name.to_string(),
        db_name: db_name.to_string(),
    }
}

/// Only a super user: whoever is trusted with the whole server. Returns their user id.
pub async fn require_superuser(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<String, (StatusCode, Json<JsonValue>)> {
    match load_session(state.databases(), headers).await? {
        SessionActor {
            is_super_user: true, user_id, ..
        } => Ok(user_id),
        SessionActor {
            is_active: true, ..
        } => Err((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "super user access required" })),
        )),
        _ => Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid session" })),
        )),
    }
}

/// Any signed-in, active user (not only super users): for assets every member's UI shows,
/// such as plugin and workspace logos.
pub async fn require_active_user(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(), (StatusCode, Json<JsonValue>)> {
    match load_session(state.databases(), headers).await? {
        SessionActor {
            is_active: true, ..
        } => Ok(()),
        _ => Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid session" })),
        )),
    }
}

/// Which organizations' developer tools the caller may use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeveloperOf {
    /// A super user.
    Every,
    /// A developer of these organizations (never empty).
    Only(Vec<String>),
}

impl DeveloperOf {
    pub fn includes(&self, db_name: &str) -> bool {
        match self {
            Self::Every => true,
            Self::Only(names) => names.iter().any(|name| name == db_name),
        }
    }
}

/// The organizations the caller is a developer of, for a page that lists several; refused when there are none.
pub async fn require_developer(
    databases: &Databases,
    headers: &HeaderMap,
) -> Result<DeveloperOf, (StatusCode, Json<JsonValue>)> {
    let actor = load_session(databases, headers).await?;
    if !actor.is_active {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid session" })),
        ));
    }
    if actor.is_super_user {
        return Ok(DeveloperOf::Every);
    }
    match crate::org_admin::developer_organizations(databases, &actor.user_id).await {
        Ok(names) if names.is_empty() => Err((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "developer access required" })),
        )),
        Ok(names) => Ok(DeveloperOf::Only(names)),
        Err(err) => {
            log::error!("developer organizations of `{}`: {err}", actor.user_id);
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "database error" })),
            ))
        }
    }
}

/// A developer of the organization `db_name`: a member a super user made one (see
/// `org_admin::is_org_developer`), or a super user.
pub async fn require_org_developer(
    databases: &Databases,
    headers: &HeaderMap,
    db_name: &str,
) -> Result<(), (StatusCode, Json<JsonValue>)> {
    let actor = load_session(databases, headers).await?;
    if !actor.is_active {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid session" })),
        ));
    }
    match crate::org_admin::is_org_developer(
        databases,
        db_name,
        &actor.user_id,
        actor.is_super_user,
    )
    .await
    {
        Ok(true) => Ok(()),
        Ok(false) => Err((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "developer access to this organization required" })),
        )),
        Err(err) => {
            log::error!("org developer check `{db_name}`: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "database error" })),
            ))
        }
    }
}

struct SessionActor {
    user_id: String,
    is_super_user: bool,
    is_active: bool,
    org_database_id: Option<String>,
}

async fn load_session(
    databases: &Databases,
    headers: &HeaderMap,
) -> Result<SessionActor, (StatusCode, Json<JsonValue>)> {
    let cookie = headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let token = cookie.split(';').find_map(|part| {
        let part = part.trim();
        part.strip_prefix(&format!("{SESSION_COOKIE}="))
            .map(str::to_string)
            .filter(|s| !s.is_empty())
    });
    let Some(token) = token else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "not authenticated" })),
        ));
    };
    let core = databases.platform().await.map_err(|err| {
        log::error!("settings auth core database: {err}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "database error" })),
        )
    })?;
    match find_session_by_token(&core, &token).await {
        Ok(Some(session)) if session.user.is_active => Ok(SessionActor {
            user_id: format!(
                "{}:{}",
                session.user.id.table.as_str(),
                session.user.id.key.to_sql()
            ),
            is_super_user: session.user.is_super_user,
            is_active: true,
            org_database_id: session.org_database_id,
        }),
        Ok(Some(_)) => Ok(SessionActor {
            user_id: String::new(),
            is_super_user: false,
            is_active: false,
            org_database_id: None,
        }),
        Ok(None) => Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid session" })),
        )),
        Err(err) => {
            log::error!("settings auth: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "database error" })),
            ))
        }
    }
}

/// Tenancy from the request, else the session org, else the caller's sole membership.
async fn resolve_settings_org(
    state: &AppState,
    headers: &HeaderMap,
    path: &str,
    actor: &SessionActor,
) -> Option<OrgRef> {
    let session_org = actor
        .org_database_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .filter(|v| *v != aether_orm::LEFT_ORGANIZATION)
        .map(org_ref_from_db);

    let mut builder = axum::http::Request::builder().uri(path);
    for (k, v) in headers.iter() {
        builder = builder.header(k, v);
    }
    if let Ok(req) = builder.body(()) {
        if let Some(org) = resolve_org_slug(&req, &state.config.tenancy, session_org.as_ref()) {
            return Some(org);
        }
    } else if let Some(org) = session_org {
        return Some(org);
    }

    // session_only with an empty session org: same sole-membership rule as Apps /me.
    match membership_db_names(state, &actor.user_id).await {
        Ok(memberships) => match memberships.as_slice() {
            [only] => Some(org_ref_from_db(only)),
            _ => None,
        },
        Err(error) => {
            log::warn!("settings org memberships for `{}`: {error}", actor.user_id);
            None
        }
    }
}

/// The organization whose settings the request is about, or `None` for the global ones, once the
/// caller is known to manage that level. Global settings are for super users. An organization's are
/// for its owner and `org_admin`; being a super user grants nothing there.
async fn authorize(
    state: &AppState,
    headers: &HeaderMap,
    path: &str,
    level: Level,
) -> Result<Option<OrgRef>, (StatusCode, Json<JsonValue>)> {
    let actor = load_session(state.databases(), headers).await?;
    if !actor.is_active {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid session" })),
        ));
    }
    if level == Level::Global {
        return if actor.is_super_user {
            Ok(None)
        } else {
            Err((
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "super user access required" })),
            ))
        };
    }
    let Some(org) = resolve_settings_org(state, headers, path, &actor).await else {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "organization required" })),
        ));
    };
    match can_manage_admin_role(state.databases(), &org.db_name, &actor.user_id).await {
        Ok(true) => Ok(Some(org)),
        Ok(false) => Err((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "organization admin access required" })),
        )),
        Err(err) => {
            log::error!("settings auth can_manage_admin_role: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "database error" })),
            ))
        }
    }
}

async fn catalog(
    State(state): State<AppState>,
    Query(query): Query<LevelQuery>,
    headers: HeaderMap,
) -> Result<Json<JsonValue>, (StatusCode, Json<JsonValue>)> {
    let org = authorize(&state, &headers, "/api/settings/catalog", query.scope).await?;
    let groups = match &org {
        Some(org) => list_org_catalog(&state, org).await,
        None => list_catalog(&state).await,
    };
    match groups {
        Ok(groups) => Ok(Json(json!({
            "groups": groups,
            "org": org.map(|o| o.slug),
        }))),
        Err(err) => {
            log::error!("settings catalog failed: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "failed to load settings catalog" })),
            ))
        }
    }
}

async fn get_one(
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(query): Query<LevelQuery>,
    headers: HeaderMap,
) -> Result<Json<SettingValue>, (StatusCode, Json<JsonValue>)> {
    let org = authorize(&state, &headers, &format!("/api/settings/{key}"), query.scope).await?;
    let value = match &org {
        Some(org) => get_org_setting(&state, org, &key).await,
        None => get_setting(&state, &key).await,
    };
    match value {
        Ok(Some(value)) => Ok(Json(value)),
        Ok(None) => Err((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("setting `{key}` not found") })),
        )),
        Err(err) => {
            log::error!("settings get failed: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "failed to read setting" })),
            ))
        }
    }
}

async fn get_many(
    State(state): State<AppState>,
    Query(query): Query<KeysQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<SettingValue>>, (StatusCode, Json<JsonValue>)> {
    let org = authorize(&state, &headers, "/api/settings", query.scope).await?;
    let Some(keys_raw) = query.keys.filter(|s| !s.is_empty()) else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "query param `keys` is required" })),
        ));
    };
    let keys: Vec<&str> = keys_raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let values = match &org {
        Some(org) => get_org_effective_settings(&state, org, &keys).await,
        None => get_effective_settings(&state, &keys).await,
    };
    match values {
        Ok(values) => Ok(Json(values)),
        Err(err) => {
            log::error!("settings batch get failed: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "failed to read settings" })),
            ))
        }
    }
}

async fn put_one(
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(query): Query<LevelQuery>,
    headers: HeaderMap,
    Json(body): Json<UpdateBody>,
) -> Result<Json<SettingValue>, (StatusCode, Json<JsonValue>)> {
    let org = authorize(&state, &headers, &format!("/api/settings/{key}"), query.scope).await?;
    saved(set_setting(&state, &key, body.value, org.as_ref()).await)
}

/// Remove the organization's own value, so the global one applies again.
async fn delete_one(
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(query): Query<LevelQuery>,
    headers: HeaderMap,
) -> Result<Json<SettingValue>, (StatusCode, Json<JsonValue>)> {
    match authorize(&state, &headers, &format!("/api/settings/{key}"), query.scope).await? {
        Some(org) => saved(clear_org_setting(&state, &key, &org).await),
        None => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "a global setting cannot be removed, only changed" })),
        )),
    }
}

/// How many organizations have their own value for each setting: `{ "<key>": 2 }`. Settings nobody
/// changed are left out.
async fn overrides(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<JsonValue>, (StatusCode, Json<JsonValue>)> {
    authorize(&state, &headers, "/api/settings/overrides", Level::Global).await?;
    match count_overrides(&state).await {
        Ok(counts) => Ok(Json(json!(counts))),
        Err(err) => {
            log::error!("settings overrides failed: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "failed to count the organizations' own settings" })),
            ))
        }
    }
}

/// The answer to a change of one setting.
fn saved(
    result: Result<SettingValue, SettingsError>,
) -> Result<Json<SettingValue>, (StatusCode, Json<JsonValue>)> {
    match result {
        Ok(value) => Ok(Json(value)),
        Err(SettingsError::NotFound(k)) => Err((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("setting `{k}` not found") })),
        )),
        Err(SettingsError::Invalid(message)) => {
            Err((StatusCode::BAD_REQUEST, Json(json!({ "error": message }))))
        }
        Err(SettingsError::Secrets(err)) => {
            log::error!("settings put: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(
                    json!({ "error": "secret settings cannot be saved: the encryption key is unavailable" }),
                ),
            ))
        }
        Err(err) => {
            log::error!("settings put failed: {err}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "failed to update setting" })),
            ))
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(get_many))
        .route("/catalog", get(catalog))
        .route("/overrides", get(overrides))
        .route("/{*key}", get(get_one).put(put_one).delete(delete_one))
}
