//! An organization's second-factor settings, read in one place for sign-in, the app login and switching organization.

use crate::access::mfa;
use crate::application::settings::{SettingsError, get_org_setting};
use crate::chatter::org_ref;
use crate::state::AppState;

/// The role the organization's owner counts as, whether or not it was granted to them.
const OWNER_ROLE: &str = "org_admin";

/// [`mfa_policy`] as it applies to this person: under `required_for_roles` their roles decide. A role list, a role or
/// an owner that cannot be read is an error, never `optional`.
// shortcut: under `required_for_roles` this reads the owner on each call for someone without a listed role; cache it
// if that shows up.
pub async fn mfa_policy_for(state: &AppState, org_db: &str, user_id: &str) -> Result<Option<String>, SettingsError> {
    let policy = mfa_policy(state, org_db).await?;
    if policy.as_deref() != Some("required_for_roles") {
        return Ok(policy);
    }
    let required: Vec<String> = match get_org_setting(state, &org_ref(org_db), "auth.mfa.required_roles").await? {
        Some(setting) if !setting.value.is_null() => serde_json::from_value(setting.value)
            .map_err(|_| SettingsError::Invalid("`auth.mfa.required_roles` is not a list of role names".into()))?,
        _ => vec![OWNER_ROLE.to_string()],
    };
    let org = state.org(org_db).await?;
    let mut roles = crate::roles::roles_of_cached(&state.cache, org_db, &org, user_id).await?;
    if mfa::effective_policy(policy.as_deref(), &required, &roles) != Some("required") {
        let core = state.core().await?;
        let owners: Vec<Option<String>> = core
            .query("SELECT VALUE owner_user_id FROM organizations WHERE db_name = $db_name LIMIT 1;")
            .bind(("db_name", org_db.to_string()))
            .await?
            .check()?
            .take(0)?;
        if owners.into_iter().next().flatten().as_deref() == Some(user_id) {
            roles.push(OWNER_ROLE.to_string());
        }
    }
    Ok(mfa::effective_policy(policy.as_deref(), &required, &roles).map(str::to_string))
}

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
