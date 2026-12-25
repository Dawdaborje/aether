//! Sign-in through the organization's OpenID Connect provider: which provider and rules apply (the
//! `bridge.oidc.*` settings), and who the provider's answer may sign in as.

use std::net::IpAddr;

use aether_auth_bridge::ExternalIdentity;
use aether_core::access::visitor::record_id_string;
use aether_core::application::settings::{Scope, SettingsError, get_setting_plain_in};
use aether_core::state::AppState;
use aether_core::tenancy::OrgRef;
use axum::http::HeaderMap;
use oidc::{Config, OidcBridge};
use serde_json::Value;
use surrealdb::types::{RecordId, SurrealValue};

/// Which organization a provider sign-in is for. One organization per installation here.
pub fn sign_in_org(state: &AppState, _headers: &HeaderMap) -> Option<OrgRef> {
    let name = state.config.tenancy.single_org_db_name.clone();
    Some(OrgRef { slug: name.clone(), db_name: name })
}

/// Which addresses a provider an organization set up may have. Its owner also runs the server here,
/// and may well run the provider on the private network.
fn allowed_address(_state: &AppState) -> Option<fn(IpAddr) -> bool> {
    None
}

/// The organization a SCIM address names: here, only the installation's one.
pub async fn scim_org(state: &AppState, headers: &HeaderMap, slug: &str) -> Option<OrgRef> {
    sign_in_org(state, headers).filter(|org| org.db_name == slug || org.db_name == format!("org_{slug}"))
}

/// The identity marking an account that `org`'s provider made over SCIM.
pub fn scim_identity(org: &OrgRef) -> String {
    format!("scim:{}", org.db_name)
}

/// A new member's starting role, when the rules name one.
pub async fn grant_default_role(state: &AppState, org: &OrgRef, user_id: &str) -> Result<(), SettingsError> {
    let mut role = get_setting_plain_in(state, "bridge.oidc.default_role", Scope::Org(org)).await?;
    if role.is_none() {
        role = get_setting_plain_in(state, "bridge.oidc.default_role", Scope::Global).await?;
    }
    let Some(role) = role.as_ref().and_then(Value::as_str).map(str::trim).filter(|r| !matches!(*r, "" | "member")) else {
        return Ok(());
    };
    give(state, org, user_id, role).await;
    Ok(())
}

/// Grant a role the rules name; one that does not exist is logged, not fatal to the sign-in.
async fn give(state: &AppState, org: &OrgRef, user_id: &str, role: &str) {
    let outcome = async {
        let db = state.org(&org.db_name).await.map_err(|e| e.to_string())?;
        aether_core::roles::ensure_system_roles(&db).await.map_err(|e| e.to_string())?;
        aether_core::roles::grant_by_id(&db, user_id, role).await.map_err(|e| e.to_string())
    };
    if let Err(error) = outcome.await {
        log::warn!("sso: role `{role}` in `{}`: {error}", org.db_name);
    }
}

pub struct Provider {
    pub bridge: OidcBridge,
    /// The organization set this provider up itself (not the installation).
    pub own: bool,
    pub rules: Rules,
}

#[derive(Default, Debug, Clone)]
pub struct Rules {
    pub groups_claim: String,
    /// `group=role` pairs, separated by commas or lines.
    pub group_roles: String,
    /// For someone none of the pairs match: a role, `member` (no extra role), or blank to refuse.
    pub default_role: String,
}

impl Rules {
    fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.group_roles
            .split([',', '\n'])
            .filter_map(|pair| pair.split_once('='))
            .map(|(group, role)| (group.trim(), role.trim()))
            .filter(|(group, role)| !group.is_empty() && !role.is_empty())
    }

    /// The roles the provider's groups give.
    fn mapped(&self, claims: Option<&Value>) -> Vec<String> {
        let claim = if self.groups_claim.is_empty() { "groups" } else { &self.groups_claim };
        let groups: Vec<&str> = match claims.map(|claims| &claims[claim]) {
            Some(Value::Array(all)) => all.iter().filter_map(Value::as_str).collect(),
            Some(Value::String(one)) => vec![one.as_str()],
            _ => Vec::new(),
        };
        let mut roles: Vec<String> =
            self.pairs().filter(|(group, _)| groups.contains(group)).map(|(_, role)| role.to_string()).collect();
        roles.sort();
        roles.dedup();
        roles
    }
}

/// The provider and rules for `org`: all from its own settings when it names an issuer, else all from
/// the installation's, so one company's secret is never sent to another's address.
pub async fn load(state: &AppState, org: &OrgRef, flow: &str) -> Result<Provider, SettingsError> {
    let own = get_setting_plain_in(state, "bridge.oidc.issuer", Scope::Org(org)).await?.is_some();
    let read = async |field: &str| -> Result<String, SettingsError> {
        let key = format!("bridge.oidc.{field}");
        let scope = if own { Scope::Org(org) } else { Scope::Global };
        let value = get_setting_plain_in(state, &key, scope).await?;
        Ok(value.and_then(|v| v.as_str().map(|s| s.trim().to_string())).unwrap_or_default())
    };
    let scopes = read("scopes").await?;
    let config = Config {
        issuer: read("issuer").await?,
        client_id: read("client_id").await?,
        client_secret: read("client_secret").await?,
        scopes: if scopes.is_empty() { "email profile".into() } else { scopes },
        allowed_address: if own { allowed_address(state) } else { None },
    };
    // The rules belong to the organization even when the provider is the installation's.
    let rule = async |field: &str| -> Result<String, SettingsError> {
        let key = format!("bridge.oidc.{field}");
        let mut value = get_setting_plain_in(state, &key, Scope::Org(org)).await?;
        if value.is_none() && !own {
            value = get_setting_plain_in(state, &key, Scope::Global).await?;
        }
        Ok(value.and_then(|v| v.as_str().map(|s| s.trim().to_string())).unwrap_or_default())
    };
    let rules = Rules {
        groups_claim: rule("groups_claim").await?,
        group_roles: rule("group_roles").await?,
        default_role: rule("default_role").await?,
    };
    Ok(Provider { bridge: OidcBridge::new(config, flow), own, rules })
}

#[derive(Debug)]
pub enum Refused {
    /// No group of theirs maps to a role, and there is no default role.
    NoRole,
    /// The address belongs to an account this provider may not sign in as.
    OtherAccount,
    /// Removed from the organization, or deactivated.
    Removed,
    Failed(String),
}

impl Refused {
    /// The `?sso=` value the sign-in page explains.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoRole => "no_role",
            Self::OtherAccount => "other_account",
            Self::Removed => "removed",
            Self::Failed(_) => "failed",
        }
    }
}

impl<E: std::error::Error> From<E> for Refused {
    fn from(error: E) -> Self {
        Self::Failed(error.to_string())
    }
}

#[derive(serde::Deserialize, SurrealValue)]
struct Found {
    id: RecordId,
}

#[derive(serde::Deserialize, SurrealValue)]
struct Membership {
    db_name: Option<String>,
    owner: Option<String>,
    developer: Option<bool>,
    removed: bool,
}

/// The account `identity` signs in as, made and put in the organization on first use, with the roles
/// the provider's groups give. `own`: the organization set the provider up itself, so it is trusted
/// only for accounts that belong to this organization and no other.
pub async fn admit(state: &AppState, org: &OrgRef, own: bool, rules: &Rules, identity: &ExternalIdentity) -> Result<RecordId, Refused> {
    let core = state.core().await?;
    let claims = identity.raw_claims.as_ref();
    let email = identity.email.as_deref().map(str::to_lowercase);
    let verified = claims.is_some_and(|c| c["email_verified"] == Value::Bool(true));

    let mut found = core
        .query("SELECT user AS id FROM user_identities WHERE provider = $provider AND provider_user_id = $sub LIMIT 1;")
        .bind(("provider", identity.provider.clone()))
        .bind(("sub", identity.provider_user_id.clone()))
        .await?
        .check()?;
    let mut user = found.take::<Vec<Found>>(0)?.pop().map(|row| row.id);
    let linked = user.is_some();
    if user.is_none() && let Some(email) = &email {
        let mut found = core
            .query("SELECT id FROM users WHERE string::lowercase(email ?? '') = $email LIMIT 1;")
            .bind(("email", email.clone()))
            .await?
            .check()?;
        user = found.take::<Vec<Found>>(0)?.pop().map(|row| row.id);
        // Without the provider's word that the address is theirs, it names nobody's account, except one this
        // organization's provider made itself over SCIM.
        if let Some(found) = &user
            && !verified
        {
            let mut made = core
                .query("SELECT user AS id FROM user_identities WHERE user = $user AND provider = $provider LIMIT 1;")
                .bind(("user", found.clone()))
                .bind(("provider", scim_identity(org)))
                .await?
                .check()?;
            if made.take::<Vec<Found>>(0)?.is_empty() {
                return Err(Refused::OtherAccount);
            }
        }
    }

    let roles = rules.mapped(claims);
    let mut member = false;
    if let Some(user) = &user {
        let mut answer = core
            .query(
                "LET $orgs = (SELECT type::string(id) AS id, db_name, owner_user_id FROM organizations);
                 SELECT VALUE is_active FROM ONLY $user;
                 SELECT deleted_at != NONE AS removed, is_developer AS developer,
                        array::first($orgs[WHERE id = $parent.organization_id].db_name) AS db_name,
                        array::first($orgs[WHERE id = $parent.organization_id].owner_user_id) AS owner
                 FROM organization_users WHERE user_id = $id;",
            )
            .bind(("user", user.clone()))
            .bind(("id", record_id_string(user)))
            .await?
            .check()?;
        if answer.take::<Option<bool>>(1)? == Some(false) {
            return Err(Refused::Removed);
        }
        let memberships: Vec<Membership> = answer.take(2)?;
        let here = |m: &&Membership| m.db_name.as_deref() == Some(org.db_name.as_str());
        if memberships.iter().filter(here).any(|m| m.removed) {
            return Err(Refused::Removed);
        }
        member = memberships.iter().any(|m| here(&m));
        let elsewhere = memberships.iter().any(|m| !m.removed && !here(&m));
        let developer = memberships.iter().any(|m| m.developer == Some(true));
        if own && (elsewhere || developer) {
            return Err(Refused::OtherAccount);
        }
        // Taking over an existing account by its address: only a plain member of this organization.
        let owner = memberships.iter().filter(here).any(|m| m.owner.as_deref() == Some(record_id_string(user).as_str()));
        if !linked && (!member || elsewhere || developer || owner) {
            return Err(Refused::OtherAccount);
        }
        // The owner chose the provider and who is a member, so neither proves whose account it is.
        if own && !linked && !aether_core::org_admin::governs_account(state.databases(), &org.db_name, &record_id_string(user)).await? {
            return Err(Refused::OtherAccount);
        }
    }
    if roles.is_empty() && rules.default_role.is_empty() && !(member && rules.pairs().next().is_none()) {
        return Err(Refused::NoRole);
    }

    let name = identity.display_name.clone().or_else(|| email.clone()).unwrap_or_else(|| identity.provider_user_id.clone());
    let user = match user {
        Some(user) if linked => user,
        Some(user) => {
            link(state, &user, identity, email.clone()).await?;
            user
        }
        None => {
            let mut made = core
                .query("CREATE users SET email = $email, display_name = $name, is_active = true, is_email_verified = $verified RETURN id;")
                .bind(("email", email.clone()))
                .bind(("name", name.clone()))
                .bind(("verified", verified))
                .await?
                .check()?;
            let user = made.take::<Vec<Found>>(0)?.pop().ok_or_else(|| Refused::Failed("no account was made".into()))?.id;
            link(state, &user, identity, email.clone()).await?;
            aether_core::org_admin::mark_made_for(state.databases(), &org.db_name, &record_id_string(&user)).await?;
            user
        }
    };
    let id = record_id_string(&user);
    let joined = !member;
    if joined {
        aether_core::org_admin::assign_user_by_id(state.databases(), &id, &name, &org.db_name).await?;
    }

    // Roles the rules name follow the provider; the default is only a starting point.
    let db = state.org(&org.db_name).await?;
    aether_core::roles::ensure_system_roles(&db).await?;
    let managed: Vec<&str> = rules.pairs().map(|(_, role)| role).filter(|role| *role != "member").collect();
    for role in &managed {
        let outcome = if roles.iter().any(|r| r == role) {
            aether_core::roles::grant_by_id(&db, &id, role).await
        } else {
            aether_core::roles::revoke_by_id(&db, &id, role).await
        };
        if let Err(error) = outcome {
            log::warn!("sso: role `{role}` in `{}`: {error}", org.db_name);
        }
    }
    if joined && roles.is_empty() && !matches!(rules.default_role.as_str(), "" | "member") {
        give(state, org, &id, &rules.default_role).await;
    }
    let _ = state.cache.warm_invalidate_roles(&org.db_name, &id);
    Ok(user)
}

async fn link(state: &AppState, user: &RecordId, identity: &ExternalIdentity, email: Option<String>) -> Result<(), Refused> {
    let core = state.core().await?;
    core.query("CREATE user_identities SET user = $user, provider = $provider, provider_user_id = $sub, email = $email;")
        .bind(("user", user.clone()))
        .bind(("provider", identity.provider.clone()))
        .bind(("sub", identity.provider_user_id.clone()))
        .bind(("email", email))
        .await?
        .check()?;
    Ok(())
}
