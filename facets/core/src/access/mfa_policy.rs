//! An organization's second-factor settings, read in one place for sign-in, the app login and switching organization.

use crate::application::settings::{SettingsError, get_org_setting};
use crate::chatter::org_ref;
use crate::state::AppState;

/// The organization's policy: `off`, `optional` (the default) or `required`. A read error is returned, not taken
/// for "no policy": that would read as `optional` and let a `required` organization in without a factor.
pub async fn mfa_policy(state: &AppState, org_db: &str) -> Result<Option<String>, SettingsError> {
    Ok(get_org_setting(state, &org_ref(org_db), "auth.mfa.policy")
        .await?
        .and_then(|setting| setting.value.as_str().map(str::to_string)))
}

/// Whether the organization accepts a second factor its identity provider already checked (default no).
pub async fn trusts_provider_mfa(state: &AppState, org_db: &str) -> bool {
    get_org_setting(state, &org_ref(org_db), "auth.mfa.trust_provider_mfa")
        .await
        .ok()
        .flatten()
        .is_some_and(|setting| setting.value.as_bool() == Some(true))
}
