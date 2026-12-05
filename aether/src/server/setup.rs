//! First-run setup, the web counterpart of `aether --init`.
//!
//! `GET /api/setup/status` says whether the installation still needs its organization (and
//! administrator); `POST /api/setup` creates them. Both go quiet the moment the organization
//! exists, so the endpoint cannot be used to take over a running installation.

use std::{path::PathBuf, sync::Arc};

use aether_core::{config_manager::models::AetherConfig, state::AppState};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use surrealdb::{Surreal, engine::remote::ws::Client};

use crate::cli::{
    db::DbContext,
    initialization::initialize_system,
    runner::{load_plugins_into_catalog, provision_single_org, storage_target},
};

/// What the setup handlers need from the running server.
pub struct SetupContext {
    pub db: &'static Surreal<Client>,
    pub namespace: String,
    pub database: String,
    pub config: AetherConfig,
    pub config_path: Option<PathBuf>,
    /// Setup runs once at a time: a second request waits, then finds it already done.
    lock: tokio::sync::Mutex<()>,
}

impl SetupContext {
    pub fn new(
        db: &'static Surreal<Client>,
        namespace: String,
        database: String,
        config: AetherConfig,
        config_path: Option<PathBuf>,
    ) -> Arc<Self> {
        Arc::new(Self { db, namespace, database, config, config_path, lock: tokio::sync::Mutex::new(()) })
    }
}

pub fn routes(context: Arc<SetupContext>) -> Router<AppState> {
    Router::new()
        .route("/api/setup/status", get(status))
        .route("/api/setup", post(run))
        .layer(Extension(context))
}

#[derive(Serialize)]
struct Status {
    needs_setup: bool,
    /// An administrator account exists already (a half-finished setup): only the organization is asked for.
    admin_exists: bool,
}

async fn current(context: &SetupContext) -> Result<Status, String> {
    let name = context.config.tenancy.single_org_db_name.clone();
    context.db.use_ns(&context.namespace).use_db("core").await.map_err(|e| e.to_string())?;
    let found: Vec<String> = context
        .db
        .query("SELECT VALUE db_name FROM org_databases WHERE db_name = $name LIMIT 1;")
        .bind(("name", name))
        .await
        .and_then(|response| response.check())
        .and_then(|mut response| response.take(0))
        .map_err(|e| e.to_string())?;
    let admin = aether_orm::find_superuser(context.db).await.map_err(|e| e.to_string())?;
    Ok(Status { needs_setup: found.is_empty(), admin_exists: admin.is_some() })
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn status(Extension(context): Extension<Arc<SetupContext>>) -> Response {
    match current(&context).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => {
            log::error!("Setup status failed: {error}");
            failure(StatusCode::SERVICE_UNAVAILABLE, "The database could not be read.")
        }
    }
}

#[derive(Deserialize)]
struct SetupBody {
    org_name: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    email: String,
}

/// The values to create, or what is wrong with the form.
struct Checked {
    org_name: String,
    username: Option<String>,
    email: Option<String>,
    password: Option<String>,
}

fn check(body: &SetupBody, admin_exists: bool) -> Result<Checked, &'static str> {
    let org_name = body.org_name.trim();
    if org_name.chars().count() < 2 || org_name.chars().count() > 100 || org_name.chars().any(char::is_control) {
        return Err("The organization name needs 2 to 100 characters.");
    }
    if admin_exists {
        return Ok(Checked { org_name: org_name.into(), username: None, email: None, password: None });
    }
    let username = body.username.trim();
    let name_ok = (3..=32).contains(&username.len())
        && username.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !name_ok {
        return Err("The username needs 3 to 32 letters, digits, `.`, `_` or `-`.");
    }
    let password = body.password.as_str();
    if !(8..=128).contains(&password.chars().count()) {
        return Err("The password needs 8 to 128 characters.");
    }
    if password.eq_ignore_ascii_case(username) {
        return Err("The password cannot be the username.");
    }
    let email = body.email.trim();
    if !email.is_empty() && !aether_core::org_admin::is_valid_email(email) {
        return Err("That email address does not look right.");
    }
    Ok(Checked {
        org_name: org_name.into(),
        username: Some(username.into()),
        email: (!email.is_empty()).then(|| email.to_string()),
        password: Some(password.into()),
    })
}

async fn run(
    State(state): State<AppState>,
    Extension(context): Extension<Arc<SetupContext>>,
    Json(body): Json<SetupBody>,
) -> Response {
    let _one_at_a_time = context.lock.lock().await;
    let current = match current(&context).await {
        Ok(current) => current,
        Err(error) => {
            log::error!("Setup could not read the database: {error}");
            return failure(StatusCode::SERVICE_UNAVAILABLE, "The database could not be read.");
        }
    };
    if !current.needs_setup {
        return failure(StatusCode::CONFLICT, "This installation is already set up.");
    }
    let values = match check(&body, current.admin_exists) {
        Ok(values) => values,
        Err(message) => return failure(StatusCode::UNPROCESSABLE_ENTITY, message),
    };
    match create(&state, &context, &values).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => {
            log::error!("Setup failed: {error}");
            failure(StatusCode::INTERNAL_SERVER_ERROR, "Setup failed; the server log says why. You can try again.")
        }
    }
}

/// The same steps as `aether --init`.
async fn create(
    state: &AppState,
    context: &SetupContext,
    values: &Checked,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    initialize_system(
        context.db,
        &context.namespace,
        &context.database,
        values.username.as_deref(),
        values.email.as_deref(),
        values.password.as_deref(),
    )
    .await?;
    let storage = storage_target(&context.config).await?;
    provision_single_org(context.db, &context.namespace, &context.config, &storage, &values.org_name).await?;

    let paths = &context.config.plugin_paths;
    if !paths.is_empty() {
        let ctx = DbContext {
            config: context.config.clone(),
            config_path: context.config_path.clone(),
            db: context.db,
            namespace: context.namespace.clone(),
            database: context.database.clone(),
        };
        let roots = aether_core_api::catalog_api::search_roots_for(state);
        load_plugins_into_catalog(&ctx, paths, &roots).await?;
    }
    let core = state.core().await?;
    state.plugin_runtime.load_catalog(&core).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(org: &str, user: &str, password: &str, email: &str) -> SetupBody {
        SetupBody { org_name: org.into(), username: user.into(), password: password.into(), email: email.into() }
    }

    #[test]
    fn a_good_form_is_accepted_and_trimmed() {
        let ok = check(&body("  Niro Company Ltd ", " ada.l ", "correct horse", ""), false).unwrap();
        assert_eq!(ok.org_name, "Niro Company Ltd");
        assert_eq!(ok.username.as_deref(), Some("ada.l"));
        assert!(ok.email.is_none());
    }

    #[test]
    fn bad_values_are_named() {
        assert!(check(&body("N", "ada", "correct horse", ""), false).is_err());
        assert!(check(&body("Niro", "a d", "correct horse", ""), false).is_err());
        assert!(check(&body("Niro", "ada", "short", ""), false).is_err());
        assert!(check(&body("Niro", "ada", "correct horse", "nope"), false).is_err());
    }

    #[test]
    fn an_existing_admin_needs_only_the_organization() {
        let ok = check(&body("Niro", "", "", ""), true).unwrap();
        assert!(ok.username.is_none() && ok.password.is_none());
    }
}
