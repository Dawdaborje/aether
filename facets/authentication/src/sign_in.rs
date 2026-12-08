//! The one place a sign-in turns into a session: password, magic link and identity provider all end here,
//! and when the organization's policy asks for a second factor they get a short-lived challenge instead.

use aether_core::access::audit::{Actor, AuditContext, clip_user_agent, new_request_id, record_plugin_call};
use aether_core::access::ip::client_ip;
use aether_core::access::mfa::{self, Need};
use aether_core::access::mfa_policy::{mfa_policy, trusts_provider_mfa};
use aether_core::access::visitor::record_id_string;
use aether_core::application::settings::SettingsError;
use aether_core::request_log::REQUEST_ID_HEADER;
use aether_core::state::AppState;
use aether_orm::{CreatedSession, NewChallenge, SessionError, create_challenge, create_session};
use axum::http::{HeaderMap, header::USER_AGENT};
use serde_json::Value as JsonValue;
use surrealdb::{Surreal, engine::any::Any as Client, types::RecordId};

pub enum SignIn {
    Session(CreatedSession),
    /// No session yet: the person must give (`code`) or set up (`enroll`) a second factor first.
    Challenge { raw_token: String, need: &'static str },
}

/// The database failed; callers answer 500.
#[derive(Debug)]
pub struct SignInError(String);

impl std::fmt::Display for SignInError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SignInError {}

impl From<SessionError> for SignInError {
    fn from(error: SessionError) -> Self {
        Self(error.to_string())
    }
}

impl From<SettingsError> for SignInError {
    fn from(error: SettingsError) -> Self {
        Self(error.to_string())
    }
}

impl From<mfa::MfaError> for SignInError {
    fn from(error: mfa::MfaError) -> Self {
        Self(error.to_string())
    }
}

/// Create the session, or the challenge the organization's policy asks for. `provider_claims` are the identity
/// provider's claims (its `amr` may show it already checked a factor); `None` for password and magic link.
pub async fn finish_sign_in(
    state: &AppState,
    core: &Surreal<Client>,
    user_id: RecordId,
    org_db: Option<String>,
    provider: &str,
    provider_claims: Option<&JsonValue>,
    headers: &HeaderMap,
) -> Result<SignIn, SignInError> {
    let user = record_id_string(&user_id);
    // One organization per installation: a sign-in that names none is for that one.
    let org = org_db.clone().unwrap_or_else(|| state.config.tenancy.single_org_db_name.clone());
    let policy = mfa_policy(state, &org).await?;
    let trusted = mfa::provider_did_mfa(provider_claims) && trusts_provider_mfa(state, &org).await;
    let enrolled = mfa::factor(core, &user).await?.is_some_and(|f| f.confirmed);

    let need = match mfa::sign_in_need(policy.as_deref(), enrolled, trusted) {
        Need::Nothing => {
            let session = create_session(core, user_id, provider, org_db, aether_orm::SESSION_IDLE_HOURS, trusted).await?;
            if trusted {
                log::info!("sign-in: `{user}` via {provider}: the provider's second factor was accepted");
                audit(state, &org, &user, headers, "mfa:provider_trusted").await;
            }
            return Ok(SignIn::Session(session));
        }
        Need::Code => "code",
        Need::Enroll => "enroll",
    };
    let raw_token =
        create_challenge(core, NewChallenge { user: user_id, org_database_id: org_db, provider, need }).await?;
    log::info!("sign-in: `{user}` via {provider}: second factor asked ({need})");
    audit(state, &org, &user, headers, "mfa:challenge").await;
    Ok(SignIn::Challenge { raw_token, need })
}

/// An audit row in the organization; a failure is logged and never stops the sign-in.
pub(crate) async fn audit(state: &AppState, org_db: &str, user: &str, headers: &HeaderMap, function: &str) {
    let trusted = state.config.server.as_ref().map(|server| server.trusted_proxies.as_slice()).unwrap_or_default();
    let context = AuditContext {
        actor: Actor::User(user.to_string()),
        request_id: headers
            .get(REQUEST_ID_HEADER)
            .and_then(|value| value.to_str().ok())
            .map_or_else(new_request_id, str::to_string),
        ip: state.limits.ip_policy.apply(client_ip(headers, None, trusted)),
        user_agent: headers.get(USER_AGENT).and_then(|value| value.to_str().ok()).map(clip_user_agent),
    };
    let written = match state.org(org_db).await {
        Ok(org) => record_plugin_call(&org, &context, "kernel", function, 200).await.map_err(|e| e.to_string()),
        Err(error) => Err(error.to_string()),
    };
    if let Err(error) = written {
        log::error!("sign-in: audit row for {function} was not written: {error}");
    }
}
