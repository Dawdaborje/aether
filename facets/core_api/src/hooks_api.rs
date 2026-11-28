//! Save hooks: an organization's scripts that run when its records are saved
//! (docs/architecture/customization.md, "Hooks"). The work is the kernel's
//! (`aether_core::kernel::host::hook_store`), shared with the `hook::*` commands.
//!
//! | Route | Does |
//! |---|---|
//! | `GET /api/ui/customize/hooks` | every hook of the organization, without its source |
//! | `POST /api/ui/customize/hooks` | a new hook, disabled (`{ label, model, event, language, source, capabilities? }`) |
//! | `POST /api/ui/customize/hooks/preview` | run a script on a record, saving nothing (`{ event, language, source, record, changes?, is_new?, roles? }`) |
//! | `GET /api/ui/customize/hooks/{id}` | one hook with its source, its last 50 versions and its last 50 runs |
//! | `PUT /api/ui/customize/hooks/{id}` | save a new version (`{ label?, source?, capabilities?, sort?, reason? }`) |
//! | `POST /api/ui/customize/hooks/{id}/enable`, `…/disable` | switch it on or off (`{ reason? }`) |
//!
//! All need the kernel permissions `ui.customize` and `hook.manage`. A refused hook answers 422
//! with `{ "errors": [{ "path", "message" }] }`.

use std::net::SocketAddr;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use surrealdb::types::ToSql;

use aether_core::access::identity::{IdentityError, identify, with_retry_after};
use aether_core::kernel::host::hook_store::{self, Changes, NewHook, Preview, Scope, StoreError};
use aether_core::org_admin::has_permission;
use aether_core::roles::permission::{HOOK_MANAGE, UI_CUSTOMIZE};
use aether_core::state::{AppState, Db};

use crate::ui_member::{database_error, failure};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/customize/hooks", get(list).post(create))
        .route("/api/ui/customize/hooks/preview", post(preview))
        .route("/api/ui/customize/hooks/{id}", get(read).put(update))
        .route("/api/ui/customize/hooks/{id}/enable", post(enable))
        .route("/api/ui/customize/hooks/{id}/disable", post(disable))
}

struct Admin {
    org_db: String,
    user_id: String,
    request_id: String,
    org: Db,
}

fn answer(what: &str, result: Result<Value, StoreError>) -> Response {
    match result {
        Ok(body) => Json(body).into_response(),
        Err(StoreError::Refused(problems)) => {
            let errors: Vec<Value> = problems
                .into_iter()
                .map(|(path, message)| json!({ "path": path, "message": message }))
                .collect();
            (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "errors": errors }))).into_response()
        }
        Err(StoreError::NotFound) => failure(StatusCode::NOT_FOUND, "no such hook"),
        Err(StoreError::Db(error)) => database_error(what, error),
    }
}

async fn admin(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    uri: &Uri,
) -> Result<Admin, Response> {
    let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
    let identity = match identify(state, headers, peer_ip, uri).await {
        Ok(identity) => identity,
        Err(error) => {
            if matches!(error, IdentityError::Database(_) | IdentityError::Audit(_)) {
                log::error!("hook editor identity: {error}");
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
    for permission in [UI_CUSTOMIZE, HOOK_MANAGE] {
        let allowed = has_permission(
            &state.fresh_session(),
            &state.namespace,
            &identity.org_db,
            &user_id,
            session.user.is_super_user,
            permission,
        )
        .await;
        match allowed {
            Ok(true) => {}
            Ok(false) => {
                return Err(failure(
                    StatusCode::FORBIDDEN,
                    "the ui.customize and hook.manage permissions are required",
                ));
            }
            Err(error) => return Err(database_error("hook permission check", error)),
        }
    }
    let org = state
        .org(&identity.org_db)
        .await
        .map_err(|error| database_error("hook organization", error))?;
    Ok(Admin {
        org_db: identity.org_db.clone(),
        user_id,
        request_id: identity.audit.request_id.clone(),
        org,
    })
}

impl Admin {
    fn scope<'a>(&'a self, state: &'a AppState) -> Scope<'a> {
        Scope { db: &self.org, cache: Some(&state.cache), org: &self.org_db, author: &self.user_id }
    }

    fn log(&self, did: &str) {
        log::info!("{} hooks in `{}`: {did} by {}", self.request_id, self.org_db, self.user_id);
    }
}

macro_rules! admin_or_return {
    ($state:expr, $headers:expr, $peer:expr, $uri:expr) => {
        match admin(&$state, &$headers, $peer, &$uri).await {
            Ok(admin) => admin,
            Err(response) => return response,
        }
    };
}

async fn list(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let admin = admin_or_return!(state, headers, peer, uri);
    answer("list hooks", hook_store::list(&admin.org).await)
}

async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<NewHook>,
) -> Response {
    let admin = admin_or_return!(state, headers, peer, uri);
    let summary = format!("made `{}` ({}) on `{}`, disabled", body.label.trim(), body.event, body.model);
    match hook_store::create(&admin.scope(&state), body).await {
        Ok(body) => {
            admin.log(&summary);
            (StatusCode::CREATED, Json(body)).into_response()
        }
        Err(error) => answer("create hook", Err(error)),
    }
}

async fn preview(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Json(body): Json<Preview>,
) -> Response {
    let admin = admin_or_return!(state, headers, peer, uri);
    answer("preview hook", hook_store::preview(admin.org.clone(), &admin.org_db, body).await)
}

async fn read(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
) -> Response {
    let admin = admin_or_return!(state, headers, peer, uri);
    answer("read hook", hook_store::read(&admin.org, &id).await)
}

async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    Json(body): Json<Changes>,
) -> Response {
    let admin = admin_or_return!(state, headers, peer, uri);
    let result = hook_store::update(&admin.scope(&state), &id, body).await;
    if let Ok(body) = &result {
        admin.log(&format!("saved `{id}` as version {}", body["version"]));
    }
    answer("save hook", result)
}

#[derive(Debug, Default, Deserialize)]
struct SwitchBody {
    #[serde(default)]
    reason: Option<String>,
}

async fn switch(
    state: AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    id: String,
    body: Option<Json<SwitchBody>>,
    on: bool,
) -> Response {
    let admin = admin_or_return!(state, headers, peer, uri);
    let reason = body.and_then(|Json(body)| body.reason);
    let result = hook_store::switch(&admin.scope(&state), &id, on, reason).await;
    if result.is_ok() {
        admin.log(&format!("{} `{id}`", if on { "enabled" } else { "disabled" }));
    }
    answer("switch hook", result)
}

async fn enable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    body: Option<Json<SwitchBody>>,
) -> Response {
    switch(state, peer, headers, uri, id, body, true).await
}

async fn disable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    body: Option<Json<SwitchBody>>,
) -> Response {
    switch(state, peer, headers, uri, id, body, false).await
}
