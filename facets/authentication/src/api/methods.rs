use aether_core::application::settings::{get_org_setting, get_setting};
use aether_core::state::AppState;
use aether_core::tenancy::OrgRef;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use serde_json::{Value as JsonValue, json};

use super::login::{methods_as_strings, org_from_headers};
use crate::authz::OptionalAuthSession;

pub async fn methods(
    State(state): State<AppState>,
    headers: HeaderMap,
    OptionalAuthSession(session): OptionalAuthSession,
) -> Result<Json<JsonValue>, (StatusCode, Json<JsonValue>)> {
    let session_org = session
        .as_ref()
        .and_then(|s| s.org_database_id.as_ref())
        // Empty means a developer who left their organization: none.
        .filter(|db| !db.is_empty())
        .map(|db| OrgRef {
            slug: db.trim_start_matches("org_").to_string(),
            db_name: db.clone(),
        });
    let org = org_from_headers(&state.config, &headers, session_org.as_ref());
    let read = |key: &'static str| {
        let (state, org) = (&state, org.as_ref());
        async move {
            match org {
                Some(org) => get_org_setting(state, org, key).await,
                None => get_setting(state, key).await,
            }
        }
    };

    let primary = read("auth.primary_method")
        .await
        .ok()
        .flatten()
        .map(|s| s.value)
        .unwrap_or(json!("local"));

    let enabled = read("auth.enabled_methods")
        .await
        .ok()
        .flatten()
        .map(|s| methods_as_strings(&s.value))
        .unwrap_or_else(|| vec!["local".into()]);

    // Single sign-on is switched on per organization, which an anonymous request may not name.
    let mut enabled = enabled;
    if !enabled.iter().any(|m| m == "oidc")
        && let Some(org) = crate::sso::sign_in_org(&state, &headers)
        && get_org_setting(&state, &org, "auth.enabled_methods")
            .await
            .ok()
            .flatten()
            .is_some_and(|s| methods_as_strings(&s.value).iter().any(|m| m == "oidc"))
    {
        enabled.push("oidc".into());
    }

    let allow_registration = read("auth.allow_registration")
        .await
        .ok()
        .flatten()
        .and_then(|s| s.value.as_bool())
        .unwrap_or(false);

    Ok(Json(json!({
        "primary_method": primary,
        "enabled_methods": enabled,
        "allow_registration": allow_registration,
        "org": org.map(|o| o.slug),
    })))
}
