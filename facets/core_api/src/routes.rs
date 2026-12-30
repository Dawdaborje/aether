use aether_web::routes::router as web_router;

use axum::{
    Router,
    http::Uri,
    response::Redirect,
    routing::{get, post},
};

use aether_core::application::settings_api;
use aether_core::state::AppState;

/// Emails sent by 0.6.0 and earlier link to these pages without `/web`.
fn old_addresses<S: Clone + Send + Sync + 'static>() -> Router<S> {
    async fn to_web(uri: Uri) -> Redirect {
        Redirect::temporary(&format!("/web{}", uri.path_and_query().map_or("", |address| address.as_str())))
    }
    Router::new().route("/login", get(to_web)).route("/login/{*rest}", get(to_web)).route("/approvals", get(to_web))
}

/// Aggregate facet routers (web UI + settings). Auth is nested by the binary
/// to avoid a core ↔ authentication crate cycle.
pub fn routes() -> Router<AppState> {
    // `/web` serves the built app, or says clearly that it has not been built.
    let web = if aether_web::routes::is_built() {
        web_router()
    } else {
        log::warn!(
            "The web app has not been built (looked in {}); /web will explain how to build it",
            aether_web::routes::build_dir().display()
        );
        Router::new()
            .route("/web", get(aether_core::error_pages::web_app_missing))
            .route("/web/", get(aether_core::error_pages::web_app_missing))
            .route(
                "/web/{*rest}",
                get(aether_core::error_pages::web_app_missing),
            )
    };

    Router::new()
        .merge(web)
        .merge(old_addresses())
        .merge(crate::theme_api::routes())
        .merge(crate::theme_customize_api::routes())
        .merge(crate::overlays_api::routes())
        .merge(crate::hooks_api::routes())
        .merge(crate::apps_api::routes())
        .merge(crate::bridges_api::routes())
        .merge(crate::catalog_api::routes())
        .merge(crate::record_titles_api::routes())
        .merge(crate::plugin_assets::routes())
        .merge(aether_core::media_api::routes())
        .merge(crate::org_admin_api::routes())
        .merge(crate::super_users_api::routes())
        .merge(crate::scheduler_api::routes())
        .merge(crate::mantle_api::routes())
        .merge(crate::health_api::routes())
        .merge(crate::requests_api::routes())
        .merge(crate::audit_api::routes())
        .merge(crate::views_api::routes())
        .merge(crate::map_api::routes())
        .merge(crate::me_prefs_api::routes())
        .merge(crate::record_favorites_api::routes())
        .merge(crate::exports_api::routes())
        .merge(crate::viewers_api::routes())
        .merge(crate::packs_api::routes())
        .merge(aether_core::realtime::ws::routes())
        .merge(aether_core::sfu::routes())
        .merge(crate::api_tokens_api::routes())
        .merge(crate::mfa_api::routes())
        .merge(crate::nexus_api::routes())
        .merge(aether_core::webhooks_api::routes())
        .merge(aether_core::inbound::routes())
        .merge(aether_core::edge::routes())
        .merge(crate::plugin_record_api::routes())
        .merge(crate::ai_chat::routes())
        .merge(crate::ui_prefs_api::routes())
        .merge(crate::company_api::routes())
        .merge(crate::models_api::routes())
        .merge(crate::demo_api::routes())
        .merge(aether_core::notifications::api::routes())
        .merge(aether_core::approvals::api::routes())
        .merge(aether_core::chatter::api::routes())
        .merge(aether_core::mail::api::routes())
        .merge(crate::wopi::routes())
        .merge(aether_core::bridge_credentials::routes())
        .route(
            "/api/plugins/{plugin}/{function}",
            post(aether_core::plugin_manager::api::invoke_plugin),
        )
        .merge(aether_core::pages_api::routes())
        .merge(aether_core::manuals_api::routes())
        .nest("/api/settings", settings_api::routes())
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_link_from_an_old_email_keeps_its_token() {
        // Two routes for one address would stop the server from starting.
        let _ = super::routes();
        for address in ["/login/magic?token=abc", "/login", "/approvals"] {
            let request = Request::get(address).body(Body::empty()).expect("request");
            let response = super::old_addresses::<()>().oneshot(request).await.expect("answer");
            assert!(response.status().is_redirection());
            assert_eq!(response.headers()["location"], format!("/web{address}"));
        }
    }
}
