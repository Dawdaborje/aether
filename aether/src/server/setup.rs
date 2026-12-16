//! First-run setup, the web counterpart of `aether --init`.
//!
//! `GET /api/setup/status` says whether the installation still needs its organization (and
//! administrator); `POST /api/setup` creates them. Both go quiet the moment the organization
//! exists, so the endpoint cannot be used to take over a running installation.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};

use aether_core::{app_dir::AppDir, config_manager::models::AetherConfig, state::AppState};
use axum::{
    Extension, Json, Router,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use surrealdb::{Surreal, engine::any::Any as Client, types::SurrealValue};

use crate::cli::{
    db::DbContext,
    initialization::initialize_system,
    runner::{load_plugins_into_catalog, provision_single_org, storage_target},
};

/// What the setup handlers need from the running server.
pub struct SetupContext {
    pub db: &'static Surreal<Client>,
    pub config: AetherConfig,
    pub config_path: Option<PathBuf>,
    /// Status reads go through its pooled core session, never the connection setup itself switches.
    state: AppState,
    /// Setup runs once at a time: a second request waits, then finds it already done.
    lock: tokio::sync::Mutex<()>,
    /// The installation is not set up yet: [`gate`] refuses everything but setup.
    pending: AtomicBool,
    /// Setup is executing right now: the status answers from memory, not the database.
    running: AtomicBool,
    /// When the gate last re-read the database (at most once a second while pending).
    checked: std::sync::Mutex<Option<std::time::Instant>>,
    /// Steps begun so far (see [`STAGES`]).
    stage: AtomicU8,
}

/// What the progress page lists, in order.
pub const STAGES: [&str; 5] = [
    "Preparing the database",
    "Creating your organization",
    "Installing plugins",
    "Connecting bridges",
    "Finishing up",
];

impl SetupContext {
    pub fn new(
        db: &'static Surreal<Client>,
        config: AetherConfig,
        config_path: Option<PathBuf>,
        state: AppState,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            config,
            config_path,
            state,
            lock: tokio::sync::Mutex::new(()),
            pending: AtomicBool::new(false),
            running: AtomicBool::new(false),
            checked: std::sync::Mutex::new(None),
            stage: AtomicU8::new(0),
        })
    }
}

impl SetupContext {
    /// Read the database once at startup: a fresh installation is closed until setup is done.
    pub async fn refresh(&self) {
        match current(self).await {
            Ok(status) => self.pending.store(status.needs_setup, Ordering::Relaxed),
            Err(error) => log::error!("Could not tell whether setup is needed: {error}"),
        }
    }

    /// While pending, follow the database (another process may have finished setup), at most
    /// once a second and never while this process is running it.
    async fn recheck(&self) {
        if self.running.load(Ordering::Relaxed) {
            return;
        }
        {
            let mut at = self.checked.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if at.is_some_and(|last| last.elapsed() < std::time::Duration::from_secs(1)) {
                return;
            }
            *at = Some(std::time::Instant::now());
        }
        self.refresh().await;
    }

    fn stage(&self, at: u8) {
        self.stage.store(at, Ordering::Relaxed);
    }
}

/// Marks setup as running for as long as it lives. Only one can exist at a time.
struct Running(Arc<SetupContext>);

impl Running {
    fn start(context: &Arc<SetupContext>) -> Option<Self> {
        context.running.compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed).ok()?;
        context.stage(0);
        Some(Self(context.clone()))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Relaxed);
    }
}

/// Until setup is done nothing but setup answers: API calls get `503 setup_required` (sign-in
/// included) and page loads are sent to the setup page.
pub async fn gate(State(context): State<Arc<SetupContext>>, request: Request, next: Next) -> Response {
    if context.pending.load(Ordering::Relaxed) {
        context.recheck().await;
    }
    if !context.pending.load(Ordering::Relaxed) {
        return next.run(request).await;
    }
    let path = request.uri().path().to_string();
    // `/api/auth/methods` hands the page its CSRF cookie, which the setup request needs.
    if path.starts_with("/api/setup") || path == "/api/auth/methods" {
        return next.run(request).await;
    }
    if path.starts_with("/api") {
        let mut response = failure(StatusCode::SERVICE_UNAVAILABLE, "setup_required");
        response.headers_mut().insert("x-aether-setup", HeaderValue::from_static("required"));
        return response;
    }
    let is_asset = path.starts_with("/web/_app/") || path.rsplit('/').next().is_some_and(|name| name.contains('.'));
    let is_page = path == "/" || (path.starts_with("/web") && !path.starts_with("/web/setup") && !is_asset);
    if request.method() == Method::GET && is_page {
        return Redirect::temporary("/web/setup").into_response();
    }
    next.run(request).await
}

pub fn routes(context: Arc<SetupContext>) -> Router<AppState> {
    Router::new()
        .route("/api/setup/status", get(status))
        .route("/api/setup/bridges", get(bridges))
        .route("/api/setup", post(run))
        .layer(Extension(context))
}

#[derive(Serialize)]
struct Status {
    needs_setup: bool,
    /// An administrator account exists already (a half-finished setup): only the organization is asked for.
    admin_exists: bool,
    /// Setup is executing now; the page shows its progress instead of the form.
    running: bool,
    /// Steps begun so far while `running` (see [`STAGES`]).
    stage: u8,
}

async fn current(context: &SetupContext) -> Result<Status, String> {
    let name = context.config.tenancy.single_org_db_name.clone();
    let core = context.state.core().await.map_err(|e| e.to_string())?;
    let found: Vec<String> = core
        .query("SELECT VALUE db_name FROM org_databases WHERE db_name = $name LIMIT 1;")
        .bind(("name", name))
        .await
        .and_then(|response| response.check())
        .and_then(|mut response| response.take(0))
        .map_err(|e| e.to_string())?;
    let admin = aether_orm::find_superuser(&core).await.map_err(|e| e.to_string())?;
    Ok(Status { needs_setup: found.is_empty(), admin_exists: admin.is_some(), running: false, stage: 0 })
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn status(Extension(context): Extension<Arc<SetupContext>>) -> Response {
    // While setup runs the database is half-built and busy: answer without touching it.
    if context.running.load(Ordering::Relaxed) {
        return Json(Status { needs_setup: true, admin_exists: false, running: true, stage: context.stage.load(Ordering::Relaxed) }).into_response();
    }
    match current(&context).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => {
            log::error!("Setup status failed: {error}");
            failure(StatusCode::SERVICE_UNAVAILABLE, "The database could not be read.")
        }
    }
}

#[derive(Deserialize)]
struct LogoBody {
    filename: String,
    /// A data URL or plain base64 (the same shape the desk's logo upload sends).
    data: String,
}

#[derive(Deserialize, Default)]
struct SetupBody {
    org_name: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    email: String,
    /// `feature_key`s of the bridges to switch on.
    #[serde(default)]
    bridges: Vec<String>,
    #[serde(default)]
    logo: Option<LogoBody>,
    /// ISO 3166-1 alpha-2 country and ISO 4217 currency of the organization.
    #[serde(default)]
    country: String,
    #[serde(default)]
    currency: String,
}

/// The values to create, or what is wrong with the form.
struct Checked {
    org_name: String,
    username: Option<String>,
    email: Option<String>,
    password: Option<String>,
    country: String,
    currency: String,
}

fn check(body: &SetupBody, admin_exists: bool) -> Result<Checked, &'static str> {
    let org_name = body.org_name.trim();
    if org_name.chars().count() < 2 || org_name.chars().count() > 100 || org_name.chars().any(char::is_control) {
        return Err("The organization name needs 2 to 100 characters.");
    }
    let country = body.country.trim().to_ascii_uppercase();
    if country.len() != 2 || !country.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err("Choose the organization's country.");
    }
    let currency = body.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err("Choose the organization's currency.");
    }
    if admin_exists {
        return Ok(Checked { org_name: org_name.into(), username: None, email: None, password: None, country, currency });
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
        country,
        currency,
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
    let Some(running) = Running::start(&context) else {
        return failure(StatusCode::CONFLICT, "Setup is already running.");
    };
    // Setup runs to the end even if this request is dropped (the page was reloaded): stopping
    // halfway would leave the installation half made.
    let task = tokio::spawn({
        let state = state.clone();
        let context = context.clone();
        async move {
            let _running = running;
            let outcome = create(&state, &context, &values).await.map_err(|error| error.to_string());
            if outcome.is_ok() {
                context.stage(3);
                apply_choices(&state, &context, &body, true).await;
                context.stage(4);
            }
            // Whatever happened, the gate follows the database: it opens once the organization exists.
            context.refresh().await;
            outcome
        }
    });
    match task.await {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(error)) => {
            log::error!("Setup failed: {error}");
            failure(StatusCode::INTERNAL_SERVER_ERROR, "Setup failed; the server log says why. You can try again.")
        }
        Err(error) => {
            log::error!("Setup ended abnormally: {error}");
            failure(StatusCode::INTERNAL_SERVER_ERROR, "Setup failed; the server log says why. You can try again.")
        }
    }
}

#[derive(Serialize, Deserialize, SurrealValue)]
struct BridgeRow {
    feature_key: String,
    label: String,
    description: Option<String>,
    category: String,
    enabled_globally: bool,
}

/// The catalog the setup page offers, only while setup is open (it needs no sign-in).
async fn bridges(State(state): State<AppState>, Extension(context): Extension<Arc<SetupContext>>) -> Response {
    let rows = async {
        if context.running.load(Ordering::Relaxed) {
            return Ok(None);
        }
        if !current(&context).await.map_err(|e| e.to_string())?.needs_setup {
            return Ok(None);
        }
        let core = state.core().await.map_err(|e| e.to_string())?;
        let mut response = core
            .query("SELECT feature_key, label, description, category, enabled_globally FROM bridges ORDER BY category, label;")
            .await
            .and_then(|response| response.check())
            .map_err(|e| e.to_string())?;
        response.take::<Vec<BridgeRow>>(0).map(Some).map_err(|e| e.to_string())
    }
    .await;
    match rows {
        Ok(Some(bridges)) => Json(json!({ "bridges": bridges })).into_response(),
        Ok(None) => failure(StatusCode::CONFLICT, "This installation is already set up."),
        Err(error) => {
            log::error!("Setup bridge list failed: {error}");
            failure(StatusCode::SERVICE_UNAVAILABLE, "The database could not be read.")
        }
    }
}

/// The optional extras of the form. The workspace exists by now, so a failure here is logged and
/// the owner can redo it in the desk; it never undoes setup.
async fn apply_choices(state: &AppState, context: &SetupContext, body: &SetupBody, with_org: bool) {
    if let (true, Some(logo)) = (with_org, &body.logo) {
        let result = aether_core::org_admin::set_logo(
            context.state.databases(),
            &AppDir::new(&state.config.app_dir),
            &context.config.tenancy.single_org_db_name,
            logo.filename.trim(),
            &logo.data,
        )
        .await;
        if let Err(error) = result {
            log::warn!("Setup could not save the organization logo: {error}");
        }
    }
    if body.bridges.is_empty() {
        return;
    }
    // shortcut: unknown keys match no row and are ignored; 200 is far above the catalog size.
    let keys: Vec<String> = body.bridges.iter().take(200).map(|key| key.trim().to_string()).collect();
    let result: Result<(), Box<dyn std::error::Error + Send + Sync>> = async {
        let core = state.core().await?;
        core.query("UPDATE bridges SET enabled_globally = true, date_updated = time::now() WHERE feature_key IN $keys;")
            .bind(("keys", keys.clone()))
            .await?
            .check()?;
        for key in &keys {
            aether_core::application::bridge_settings::ensure_bridge_settings(&core, key).await?;
        }
        aether_core::application::bridge_settings::invalidate_settings_catalog(state).await;
        Ok(())
    }
    .await;
    if let Err(error) = result {
        log::warn!("Setup could not enable the chosen bridges: {error}");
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
        context.state.databases(),
        values.username.as_deref(),
        values.email.as_deref(),
        values.password.as_deref(),
    )
    .await?;
    context.stage(1);
    let storage = storage_target(&context.config).await?;
    provision_single_org(context.state.databases(), &context.config, &storage, &values.org_name).await?;
    aether_core::org_admin::set_region(
        context.state.databases(),
        &context.config.tenancy.single_org_db_name,
        &values.country,
        &values.currency,
    )
    .await?;

    context.stage(2);
    let paths = &context.config.plugin_paths;
    if !paths.is_empty() {
        let ctx = DbContext {
            config: context.config.clone(),
            config_path: context.config_path.clone(),
            db: context.db,
            databases: context.state.databases().clone(),
        };
        let roots = aether_core_api::catalog_api::search_roots_for(state);
        load_plugins_into_catalog(&ctx, paths, &roots).await?;
    }
    let base = super::bundle::base_plugins()?;
    if !base.is_empty() {
        crate::cli::plugin_manager::install_plugins(
            context.state.databases(),
            &context.config.tenancy.single_org_db_name,
            &base,
        )
        .await?;
    }
    let core = state.core().await?;
    state.plugin_runtime.load_catalog(&core).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(org: &str, user: &str, password: &str, email: &str) -> SetupBody {
        SetupBody { org_name: org.into(), username: user.into(), password: password.into(), email: email.into(), country: "GM".into(), currency: "GMD".into(), ..Default::default() }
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
