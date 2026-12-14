//! Step-up: some actions ask a signed-in person for their second factor again. "Recent" is a factor given on this
//! session within [`RECENT_MFA_SECS`]; `POST /api/auth/mfa/step-up` gives one. See `docs/architecture/auth_hardening.md`.

use axum::Json;
use axum::extract::FromRequestParts;
use axum::http::{HeaderMap, StatusCode, request::Parts};
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;
use serde_json::json;

use super::identity::SESSION_COOKIE;
use super::mfa;
use super::nexus_store::unix_now;
use super::visitor::record_id_string;
use crate::state::AppState;

pub use super::mfa::{RECENT_MFA_SECS, is_recent};

/// What a refusal for want of a recent factor says. The web app reads `error.mfa`.
pub fn step_up_body(enrolled: bool) -> serde_json::Value {
    let (message, mfa) = if enrolled {
        ("confirm it is you: enter a code from your authenticator app", "step_up")
    } else {
        ("set up a second factor first", "enroll")
    };
    json!({ "error": { "code": "step_up", "message": message, "mfa": mfa } })
}

/// Refuse a browser session that needs to give its factor again. A request with no session passes: it is for the
/// endpoint to say who may call it, and an API token cannot step up. With `always`, someone without a factor is
/// refused too; without it they pass, as there is nothing to ask them for.
pub async fn check(state: &AppState, headers: &HeaderMap, always: bool) -> Result<(), Response> {
    let jar = CookieJar::from_headers(headers);
    let Some(token) = jar.get(SESSION_COOKIE).map(|c| c.value()).filter(|v| !v.is_empty()) else { return Ok(()) };
    let unreadable = |error: String| {
        log::error!("step-up check: {error}");
        (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "database error" }))).into_response()
    };
    let core = state.core().await.map_err(|e| unreadable(e.to_string()))?;
    let session = crate::session_cache::session_from_token(&state.cache, &core, token)
        .await
        .map_err(|e| unreadable(e.to_string()))?;
    let Some(session) = session else { return Ok(()) };
    if is_recent(session.mfa_at_unix, RECENT_MFA_SECS, unix_now() as i64) {
        return Ok(());
    }
    let user = record_id_string(&session.user.id);
    let enrolled =
        mfa::has_confirmed_factor(&state.cache, &core, &user).await.map_err(|e| unreadable(e.to_string()))?;
    if !enrolled && !always {
        return Ok(());
    }
    Err((StatusCode::FORBIDDEN, Json(step_up_body(enrolled))).into_response())
}

/// Add as a handler argument to ask for a recent factor from anyone who has one.
pub struct RecentFactor;

impl FromRequestParts<AppState> for RecentFactor {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        check(state, &parts.headers, false).await.map(|()| Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_factor_given_within_the_window_is_recent() {
        assert!(is_recent(Some(1_000), RECENT_MFA_SECS, 1_300));
        assert!(!is_recent(Some(1_000), RECENT_MFA_SECS, 1_301));
        assert!(!is_recent(None, RECENT_MFA_SECS, 1_000));
    }
}
