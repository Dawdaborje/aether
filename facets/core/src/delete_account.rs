//! A person deletes their own account. What identifies them and lets them in goes; the business's records stay, with the
//! emptied account behind them.

use surrealdb::types::RecordId;
use thiserror::Error;

use crate::access::visitor::record_id_string;
use crate::app_dir::AppDir;
use crate::state::AppState;
use crate::super_users::{self, SuperUserError};

#[derive(Debug, Error)]
pub enum DeleteError {
    #[error("You own {0}. Give it to someone else first.")]
    Owner(String),
    #[error("You are the last super user. Add another one first.")]
    LastSuperUser,
    #[error("{0}")]
    Failed(String),
}

impl From<surrealdb::Error> for DeleteError {
    fn from(error: surrealdb::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

/// The caller has proved who they are.
pub async fn delete_account(state: &AppState, user: &RecordId) -> Result<(), DeleteError> {
    let id = record_id_string(user);
    let core = state.core().await?;
    let owned: Vec<String> = core
        .query("SELECT VALUE name FROM organizations WHERE owner_user_id = $id ORDER BY name;")
        .bind(("id", id.clone()))
        .await?
        .check()?
        .take(0)?;
    if !owned.is_empty() {
        return Err(DeleteError::Owner(owned.join(", ")));
    }
    super_users::set(state.databases(), &id, false, Some(&id)).await.map_err(|error| match error {
        SuperUserError::Last => DeleteError::LastSuperUser,
        other => DeleteError::Failed(other.to_string()),
    })?;

    // Locked first: if a later step fails, nobody can sign in, and the memberships can be removed by hand.
    core.query(
        "BEGIN;
         LET $email = (SELECT VALUE string::lowercase(email ?? '') FROM ONLY $user);
         UPDATE $user SET is_active = false, is_email_verified = false, hashed_password = NONE, email = NONE, username = NONE, \
           display_name = 'Deleted account', avatar_url = NONE;
         DELETE sessions WHERE user = $user;
         DELETE sign_in_challenges WHERE user = $user;
         DELETE user_identities WHERE user = $user;
         DELETE api_tokens WHERE user = $id;
         DELETE passkeys WHERE user = $id;
         DELETE passkey_challenges WHERE user = $id;
         DELETE user_factors WHERE user = $id;
         DELETE mfa_recovery WHERE user = $id;
         DELETE trusted_devices WHERE user = $id;
         DELETE nexus_access WHERE user = $id;
         DELETE nexus_families WHERE user = $id;
         DELETE nexus_codes WHERE user = $id;
         DELETE nexus_device_codes WHERE user = $id;
         DELETE nexus_devices WHERE user = $id;
         DELETE org_invitations WHERE email != NONE AND email = $email;
         DELETE sign_ups WHERE email = $email;
         COMMIT;",
    )
    .bind(("user", user.clone()))
    .bind(("id", id.clone()))
    .await?
    .check()?;
    Ok(())
}

/// The rest, once the account is locked: memberships in every organization, the photo and what was cached.
pub async fn leave_everywhere(state: &AppState, user: &RecordId) -> Result<(), DeleteError> {
    let id = record_id_string(user);
    let core = state.core().await?;
    // Former memberships too: the name is still in those organizations.
    let orgs: Vec<String> = core
        .query("SELECT VALUE organization_id FROM organization_users WHERE user_id = $id;")
        .bind(("id", id.clone()))
        .await?
        .check()?
        .take(0)?;
    for org in orgs.iter().filter_map(|org| org.strip_prefix("organizations:")) {
        state
            .org(org)
            .await?
            .query(
                "UPDATE org_users SET display_name = 'Deleted account', is_active = false, deleted_at = deleted_at ?? time::now(), \
                   deleted_by = deleted_by ?? $id WHERE core_user_id = $id; \
                 UPDATE org_user_roles SET deleted_at = time::now(), deleted_by = $id WHERE org_user.core_user_id = $id AND deleted_at = NONE;",
            )
            .bind(("id", id.clone()))
            .await?
            .check()?;
        let _ = state.cache.warm_invalidate_roles(org, &id);
    }
    core.query("UPDATE organization_users SET deleted_at = deleted_at ?? time::now(), deleted_by = deleted_by ?? $id WHERE user_id = $id;")
        .bind(("id", id.clone()))
        .await?
        .check()?;
    let _ = state.cache.warm_invalidate_memberships(&id);
    crate::user_avatar::clear_avatar(&core, &AppDir::new(&state.config.app_dir), user)
        .await
        .map_err(|error| DeleteError::Failed(error.to_string()))?;
    Ok(())
}
