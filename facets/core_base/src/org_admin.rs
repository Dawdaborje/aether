//! Creating organizations and putting users in them.
//!
//! Shared by the command line (`--create-org`, `--assign-user`) and the web app, so both
//! do exactly the same work.

use aether_orm::models::core::{
    CoreUser, NewCoreUser, NewOrgDatabase, NewOrganization, OrgUser, Organization,
    OrganizationUser, TenantOrganization,
};
use aether_orm::{hash_password, migrate_org};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::{
    Surreal,
    engine::any::Any as Client,
    types::{Datetime, SurrealValue, ToSql},
};

use crate::{
    app_dir::AppDir,
    org_storage::{OrgStorage, OrgStorageError, provision_org_storage},
};
use aether_storage::MediaBackend;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OrganizationError {
    #[error("surrealdb error: {0}")]
    Surreal(#[from] surrealdb::Error),

    #[error("organization name cannot be empty")]
    EmptyOrganizationName,

    #[error("enter the organization's email address")]
    InvalidOrganizationEmail,

    #[error("{0}")]
    InvalidRegion(String),

    #[error("user username, email, and password are required")]
    MissingUserCredentials,

    #[error("organization `{0}` already exists")]
    AlreadyExists(String),

    #[error("could not give the administrator role: {0}")]
    Role(String),

    #[error("a user called `{0}` (or with that email) already exists")]
    UserExists(String),

    #[error("an account with this email already exists")]
    AccountAlreadyExists,

    #[error("invalid organization database name: {0}")]
    InvalidDatabaseName(String),

    #[error("password hashing failed: {0}")]
    PasswordHash(String),

    #[error("user creation returned no record id")]
    UserCreationReturnedNoId,

    #[error("user `{0}` was not found")]
    UserNotFound(String),

    #[error("organization database `{0}` was not found")]
    OrganizationNotFound(String),

    #[error("organization migration failed: {0}")]
    Migration(#[from] aether_orm::MigrationError),

    #[error("could not set up the organization's storage: {0}")]
    Storage(#[from] OrgStorageError),

    #[error("only the organization owner can transfer ownership")]
    NotOwner,

    #[error("`{0}` is already the owner of this organization")]
    AlreadyOwner(String),

    #[error("`{0}` is not a member of organization `{1}`")]
    NotAMember(String, String),

    #[error("invalid logo: {0}")]
    InvalidLogo(String),

    #[error("filesystem error: {0}")]
    Io(String),

    #[error("not allowed to manage users in this organization")]
    Forbidden,

    #[error("only the owner or an administrator may grant or revoke the administrator role")]
    CannotManageAdminRole,

    #[error("only the organization owner may do that")]
    OwnerRequired,

    #[error("the organization owner cannot be removed or deactivated")]
    CannotTargetOwner,

    #[error("you cannot perform that action on your own account")]
    CannotTargetSelf,

    #[error("this account is not the organization's: the person made it themself, is also in another organization, or is a super user")]
    AccountNotGoverned,
}

#[derive(Debug, SurrealValue)]
struct OrgDatabaseRow {
    #[allow(dead_code)]
    db_name: String,
}

/// Where an organization's files go: its folder in `app_dir` and its place in
/// the media backend.
pub struct StorageTarget {
    pub app_dir: AppDir,
    pub media: Arc<dyn MediaBackend>,
}

/// Who the organization starts with.
#[derive(Clone, Copy)]
pub enum FirstMember<'a> {
    /// A user, created now unless one with this username or email already exists.
    User {
        username: &'a str,
        email: &'a str,
        password: &'a str,
    },
    /// A user that already exists, found by username or email.
    Existing { login: &'a str },
    /// No member yet: the organization is created empty, with no owner.
    None,
}

/// What to create for a new organization.
pub struct OrganizationRequest<'a> {
    pub name: &'a str,
    /// The organization's contact address (required): it becomes the email of its default company.
    pub email: &'a str,
    /// Database name; defaults to a slug of `name`.
    pub db_name: Option<&'a str>,
    pub member: FirstMember<'a>,
    pub description: Option<&'a str>,
}

/// A plausible address: one `@`, text on both sides, no spaces. Delivery is not checked.
pub fn is_valid_email(value: &str) -> bool {
    let value = value.trim();
    match value.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !value.chars().any(char::is_whitespace)
        }
        None => false,
    }
}

/// Database names that belong to the kernel and cannot be an organization's.
const RESERVED_DATABASES: &[&str] = &["core"];

/// Create an organization: its storage first (the folder in `app_dir` and its
/// media prefix, so an unwritable location fails before anything exists), then
/// its first user, its core records and its database.
pub async fn create_organization(
    databases: &crate::databases::Databases,
    request: &OrganizationRequest<'_>,
    storage: &StorageTarget,
) -> Result<(String, OrgStorage), OrganizationError> {
    let OrganizationRequest {
        name: organization_name,
        email: organization_email,
        db_name: organization_db_name,
        member,
        description,
    } = *request;
    if organization_name.trim().is_empty() {
        return Err(OrganizationError::EmptyOrganizationName);
    }
    if !is_valid_email(organization_email) {
        return Err(OrganizationError::InvalidOrganizationEmail);
    }
    if let FirstMember::User {
        username,
        email,
        password,
    } = member
        && (username.trim().is_empty() || email.trim().is_empty() || password.is_empty())
    {
        return Err(OrganizationError::MissingUserCredentials);
    }

    let db_name = organization_db_name
        .map(str::to_owned)
        .unwrap_or_else(|| slugify(organization_name));
    if db_name.is_empty()
        || RESERVED_DATABASES.contains(&db_name.as_str())
        || !db_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(OrganizationError::InvalidDatabaseName(db_name));
    }

    // Checked before anything is created, so a taken name leaves nothing behind.
    let db = &*databases.platform().await?;
    let mut taken = db
        .query("SELECT db_name FROM org_databases WHERE db_name = $name LIMIT 1;")
        .bind(("name", db_name.clone()))
        .await?
        .check()?;
    let taken: Vec<OrgDatabaseRow> = taken.take(0)?;
    if !taken.is_empty() {
        return Err(OrganizationError::AlreadyExists(db_name));
    }
    let description = normalize_optional(description);
    // The user is looked up before anything is created too.
    let existing_member = match member {
        FirstMember::Existing { login } => Some(
            find_existing_user_id(db, login, login)
                .await?
                .ok_or_else(|| OrganizationError::UserNotFound(login.to_string()))?,
        ),
        FirstMember::User { .. } | FirstMember::None => None,
    };

    let org_storage =
        provision_org_storage(&storage.app_dir, storage.media.clone(), &db_name).await?;
    log::info!(
        "Organization storage ready: files in {}, media under `{}`",
        org_storage.directory.display(),
        org_storage.media_prefix
    );

    let first: Option<(String, &str)> = match (member, existing_member) {
        (FirstMember::None, _) => None,
        (FirstMember::Existing { login }, Some(user_id)) => Some((user_id, login)),
        (
            FirstMember::User {
                username,
                email,
                password,
            },
            _,
        ) => {
            let id =
                if let Some(existing_user_id) = find_existing_user_id(db, username, email).await? {
                    log::info!("Using existing user for organization membership: {username}");
                    existing_user_id
                } else {
                    let hashed_password = hash_password(password)
                        .map_err(|err| OrganizationError::PasswordHash(err.to_string()))?;
                    let now = Datetime::now();
                    let _: Option<CoreUser> = db
                        .create::<Option<CoreUser>>("users")
                        .content(NewCoreUser {
                            username: username.to_string(),
                            email: email.to_string(),
                            display_name: username.to_string(),
                            hashed_password,
                            is_super_user: false,
                            is_active: true,
                            is_email_verified: false,
                            date_created: now.clone(),
                            date_updated: now,
                        })
                        .await?;

                    find_existing_user_id(db, username, email)
                        .await?
                        .ok_or(OrganizationError::UserCreationReturnedNoId)?
                };
            Some((id, username))
        }
        (FirstMember::Existing { login }, None) => {
            return Err(OrganizationError::UserNotFound(login.to_string()));
        }
    };

    let now = Datetime::now();
    let _: Option<Organization> = db
        .create::<Option<Organization>>(("organizations", db_name.clone()))
        .content(NewOrganization {
            name: organization_name.to_string(),
            db_name: db_name.clone(),
            owner_user_id: first.as_ref().map(|(id, _)| id.clone()),
            description: description.clone(),
            email: Some(organization_email.trim().to_string()),
            date_created: now.clone(),
            date_updated: now.clone(),
        })
        .await?;
    if let Some((user_id, _)) = &first {
        let _: Option<OrganizationUser> = db
            .upsert::<Option<OrganizationUser>>((
                "organization_users",
                format!("{}_{}", db_name, slugify(&user_id)),
            ))
            .content(OrganizationUser {
                organization_id: format!("organizations:{db_name}"),
                user_id: user_id.clone(),
                date_created: now.clone(),
                deleted_at: None,
                deleted_by: None,
            })
            .await?;
    }
    let _: Option<aether_orm::models::core::OrgDatabase> = db
        .upsert::<Option<aether_orm::models::core::OrgDatabase>>(("org_databases", db_name.clone()))
        .content(NewOrgDatabase {
            db_name: db_name.clone(),
            date_created: now.clone(),
            date_updated: now,
        })
        .await?;

    create_and_migrate_org_database(databases, &db_name).await?;
    let db = &*databases.org(&db_name).await?;
    let now = Datetime::now();
    let _: Option<TenantOrganization> = db
        .create::<Option<TenantOrganization>>("organizations")
        .content(TenantOrganization {
            name: organization_name.to_string(),
            date_created: now.clone(),
            date_updated: now.clone(),
        })
        .await?;
    // The first member, when there is one, owns the organization and is its administrator.
    if let Some((user_id, username)) = first {
        let _: Option<OrgUser> = db
            .create::<Option<OrgUser>>(("org_users", slugify(&user_id)))
            .content(OrgUser {
                core_user_id: user_id.clone(),
                display_name: Some(username.to_string()),
                is_active: true,
                date_created: now.clone(),
                date_updated: now,
                deleted_at: None,
                deleted_by: None,
            })
            .await?;
        crate::roles::ensure_system_roles(db)
            .await
            .map_err(|error| OrganizationError::Role(error.to_string()))?;
        crate::roles::grant_by_id(db, &user_id, crate::roles::ORG_ADMIN)
            .await
            .map_err(|error| OrganizationError::Role(error.to_string()))?;
    }

    Ok((db_name, org_storage))
}

#[derive(Debug, Deserialize, SurrealValue)]
struct OrgOwnerRow {
    owner_user_id: Option<String>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct MembershipRow {
    user_id: String,
}

/// Transfer organization ownership. The previous owner keeps `org_admin`; the new
/// owner is granted it. Every transfer is appended to `org_ownership_transfers`.
///
/// Only the current owner may transfer, unless `actor_is_super_user` (a super user
/// hands any organization to one of its members). `to_login` is a username, an email or a user
/// record id (`users:…`). Returns the new owner's user id.
pub async fn transfer_ownership(
    databases: &crate::databases::Databases,
    organization_db_name: &str,
    actor_user_id: &str,
    actor_is_super_user: bool,
    to_login: &str,
    note: Option<&str>,
) -> Result<String, OrganizationError> {
    let db = &*databases.platform().await?;

    let mut response = db
        .query("SELECT owner_user_id FROM organizations WHERE db_name = $org LIMIT 1;")
        .bind(("org", organization_db_name.to_string()))
        .await?
        .check()?;
    let rows: Vec<OrgOwnerRow> = response.take(0)?;
    let Some(org) = rows.into_iter().next() else {
        return Err(OrganizationError::OrganizationNotFound(
            organization_db_name.to_string(),
        ));
    };

    let mut owner_id = org.owner_user_id.filter(|id| !id.is_empty());
    if owner_id.is_none() {
        // Pre-ownership orgs: first member becomes owner so transfer can proceed.
        owner_id = backfill_owner(db, organization_db_name).await?;
    }
    let from_user_id = owner_id
        .ok_or_else(|| OrganizationError::OrganizationNotFound(organization_db_name.to_string()))?;

    if from_user_id != actor_user_id && !actor_is_super_user {
        return Err(OrganizationError::NotOwner);
    }

    let to_user_id = find_user_id(db, to_login)
        .await?
        .ok_or_else(|| OrganizationError::UserNotFound(to_login.to_string()))?;
    if to_user_id == from_user_id {
        return Err(OrganizationError::AlreadyOwner(to_login.to_string()));
    }

    let organization_id = format!("organizations:{organization_db_name}");
    let mut members = db
        .query(
            "SELECT user_id FROM organization_users WHERE organization_id = $org AND user_id = $user LIMIT 1;",
        )
        .bind(("org", organization_id.clone()))
        .bind(("user", to_user_id.clone()))
        .await?
        .check()?;
    let member_rows: Vec<MembershipRow> = members.take(0)?;
    if member_rows.is_empty() {
        return Err(OrganizationError::NotAMember(
            to_login.to_string(),
            organization_db_name.to_string(),
        ));
    }

    let note = note
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    db.query(
        "UPDATE organizations SET owner_user_id = $to, date_updated = time::now() WHERE db_name = $org;\
         CREATE org_ownership_transfers CONTENT {\
           organization_id: $organization_id,\
           from_user_id: $from,\
           to_user_id: $to,\
           transferred_by: $actor,\
           note: $note\
         };",
    )
    .bind(("org", organization_db_name.to_string()))
    .bind(("organization_id", organization_id))
    .bind(("from", from_user_id))
    .bind(("to", to_user_id.clone()))
    .bind(("actor", actor_user_id.to_string()))
    .bind(("note", note))
    .await?
    .check()?;

    let org = databases.org(organization_db_name).await?;
    crate::roles::grant_by_id(&org, &to_user_id, crate::roles::ORG_ADMIN)
        .await
        .map_err(|error| OrganizationError::Role(error.to_string()))?;

    Ok(to_user_id)
}

/// When `owner_user_id` is missing, set it from the earliest membership.
async fn backfill_owner(
    db: &Surreal<Client>,
    organization_db_name: &str,
) -> Result<Option<String>, OrganizationError> {
    let organization_id = format!("organizations:{organization_db_name}");
    let mut response = db
        .query(
            "SELECT user_id, date_created FROM organization_users WHERE organization_id = $org ORDER BY date_created ASC LIMIT 1;",
        )
        .bind(("org", organization_id))
        .await?
        .check()?;
    let rows: Vec<MembershipRow> = response.take(0)?;
    let Some(first) = rows.into_iter().next() else {
        return Ok(None);
    };
    db.query(
        "UPDATE organizations SET owner_user_id = $user, date_updated = time::now() WHERE db_name = $org;",
    )
    .bind(("user", first.user_id.clone()))
    .bind(("org", organization_db_name.to_string()))
    .await?
    .check()?;
    Ok(Some(first.user_id))
}

/// Create the folder and media prefix for an organization that already exists
/// (for example one created before storage was provisioned). Safe to repeat.
pub async fn provision_existing_organization(
    databases: &crate::databases::Databases,
    organization: &str,
    storage: &StorageTarget,
) -> Result<OrgStorage, OrganizationError> {
    let db = &*databases.platform().await?;
    let mut response = db
        .query("SELECT db_name FROM org_databases WHERE db_name = $org LIMIT 1;")
        .bind(("org", organization.to_string()))
        .await?
        .check()?;
    let found: Vec<OrgDatabaseRow> = response.take(0)?;
    if found.is_empty() {
        return Err(OrganizationError::OrganizationNotFound(
            organization.to_string(),
        ));
    }
    Ok(provision_org_storage(&storage.app_dir, storage.media.clone(), organization).await?)
}

pub async fn assign_user(
    databases: &crate::databases::Databases,
    user_login: &str,
    organization_db_name: &str,
) -> Result<(), OrganizationError> {
    let db = &*databases.platform().await?;

    let users: Vec<CoreUser> = db.select("users").await?;
    let user_id = users
        .into_iter()
        .find(|user| {
            user.username.as_deref() == Some(user_login)
                || user.email.as_deref() == Some(user_login)
        })
        .map(|user| record_id_string(&user.id))
        .ok_or_else(|| OrganizationError::UserNotFound(user_login.to_string()))?;
    assign_user_by_id(databases, &user_id, user_login, organization_db_name).await
}

/// [`assign_user`] for an account known by its id (`users:…`); `display_name` is what the
/// organization shows for them until they set their own. For accounts with no username or email.
pub async fn assign_user_by_id(
    databases: &crate::databases::Databases,
    user_id: &str,
    display_name: &str,
    organization_db_name: &str,
) -> Result<(), OrganizationError> {
    place_user(databases, user_id, display_name, organization_db_name, true).await
}

/// [`assign_user_by_id`] for someone who lets themself in (signing up, an invitation): roles they held in an earlier
/// membership do not come back, because nobody decided that they should.
pub async fn admit_user_by_id(
    databases: &crate::databases::Databases,
    user_id: &str,
    display_name: &str,
    organization_db_name: &str,
) -> Result<(), OrganizationError> {
    place_user(databases, user_id, display_name, organization_db_name, false).await
}

async fn place_user(
    databases: &crate::databases::Databases,
    user_id: &str,
    display_name: &str,
    organization_db_name: &str,
    revive_roles: bool,
) -> Result<(), OrganizationError> {
    let db = &*databases.platform().await?;
    let user_id = user_id.to_string();
    let user_login = display_name;
    let organizations: Vec<Organization> = db.select("organizations").await?;
    let organization_id = organizations
        .into_iter()
        .find(|organization| organization.db_name == organization_db_name)
        .map(|organization| record_id_string(&organization.id))
        .ok_or_else(|| OrganizationError::OrganizationNotFound(organization_db_name.to_string()))?;

    let membership_key = slugify(&user_id);
    let link_key = format!("{}_{}", slugify(organization_db_name), membership_key);
    let _: Option<OrganizationUser> = db
        .upsert::<Option<OrganizationUser>>(("organization_users", link_key.clone()))
        .content(OrganizationUser {
            organization_id: organization_id.clone(),
            user_id: user_id.clone(),
            date_created: Datetime::now(),
            deleted_at: None,
            deleted_by: None,
        })
        .await?;
    // Clear a prior soft-kick if the unique key already existed.
    db.query(
        "UPDATE type::record('organization_users', $key) SET deleted_at = NONE, deleted_by = NONE;",
    )
    .bind(("key", link_key))
    .await?
    .check()?;
    create_and_migrate_org_database(databases, organization_db_name).await?;
    let db = &*databases.org(organization_db_name).await?;
    let _: Option<OrgUser> = db
        .upsert::<Option<OrgUser>>(("org_users", membership_key.clone()))
        .content(OrgUser {
            core_user_id: user_id.clone(),
            display_name: Some(user_login.to_string()),
            is_active: true,
            date_created: Datetime::now(),
            date_updated: Datetime::now(),
            deleted_at: None,
            deleted_by: None,
        })
        .await?;
    db.query(
        "UPDATE type::record('org_users', $key) SET deleted_at = NONE, deleted_by = NONE, is_active = true; \
         IF $revive { UPDATE org_user_roles SET deleted_at = NONE, deleted_by = NONE \
         WHERE org_user = type::record('org_users', $key) };",
    )
    .bind(("key", membership_key))
    .bind(("revive", revive_roles))
    .await?
    .check()?;

    Ok(())
}

/// Create a login account. It belongs to no organization until `assign_user` puts it in one.
pub async fn create_user(
    databases: &crate::databases::Databases,
    username: &str,
    email: &str,
    password: &str,
) -> Result<String, OrganizationError> {
    if username.trim().is_empty() || email.trim().is_empty() || password.is_empty() {
        return Err(OrganizationError::MissingUserCredentials);
    }
    let db = &*databases.platform().await?;
    if find_existing_user_id(db, username, email).await?.is_some() {
        return Err(OrganizationError::UserExists(username.to_string()));
    }
    let hashed_password =
        hash_password(password).map_err(|err| OrganizationError::PasswordHash(err.to_string()))?;
    let now = Datetime::now();
    let _: Option<CoreUser> = db
        .create::<Option<CoreUser>>("users")
        .content(NewCoreUser {
            username: username.to_string(),
            email: email.to_string(),
            display_name: username.to_string(),
            hashed_password,
            is_super_user: false,
            is_active: true,
            is_email_verified: false,
            date_created: now.clone(),
            date_updated: now,
        })
        .await?;
    find_existing_user_id(db, username, email)
        .await?
        .ok_or(OrganizationError::UserCreationReturnedNoId)
}

/// Create an account someone asked for themself: a username is made from the email address. It is in no organization and
/// has no role. `hashed_password` is already hashed.
pub async fn create_account(
    databases: &crate::databases::Databases,
    email: &str,
    name: &str,
    hashed_password: &str,
    email_verified: bool,
) -> Result<String, OrganizationError> {
    let db = &*databases.platform().await?;
    let base = username_from_email(email);
    for attempt in 0..20 {
        let username = match attempt {
            0 => base.clone(),
            1..10 => format!("{base}{attempt}"),
            // A common name: stop counting up.
            _ => format!("{base}_{}", rand::random::<u32>()),
        };
        let mut taken = db
            .query("SELECT VALUE id FROM users WHERE username = $username; SELECT VALUE id FROM users WHERE email = $email;")
            .bind(("username", username.clone()))
            .bind(("email", email.to_string()))
            .await?
            .check()?;
        if !taken.take::<Vec<surrealdb::types::RecordId>>(1)?.is_empty() {
            return Err(OrganizationError::AccountAlreadyExists);
        }
        if !taken.take::<Vec<surrealdb::types::RecordId>>(0)?.is_empty() {
            continue;
        }
        let now = Datetime::now();
        let made: Result<Option<CoreUser>, _> = db
            .create::<Option<CoreUser>>("users")
            .content(NewCoreUser {
                username,
                email: email.to_string(),
                display_name: name.to_string(),
                hashed_password: hashed_password.to_string(),
                is_super_user: false,
                is_active: true,
                is_email_verified: email_verified,
                date_created: now.clone(),
                date_updated: now,
            })
            .await;
        match made {
            Ok(Some(user)) => return Ok(record_id_string(&user.id)),
            Ok(None) => return Err(OrganizationError::UserCreationReturnedNoId),
            // Someone took the name or the address in between (both are unique): look again, which says which.
            Err(error) if attempt == 19 => return Err(error.into()),
            Err(error) => log::warn!("creating an account, trying again: {error}"),
        }
    }
    Err(OrganizationError::UserExists(base))
}

async fn find_existing_user_id(
    db: &Surreal<Client>,
    username: &str,
    email: &str,
) -> Result<Option<String>, OrganizationError> {
    let users: Vec<CoreUser> = db.select("users").await?;
    Ok(users
        .into_iter()
        .find(|user| {
            user.username.as_deref() == Some(username) || user.email.as_deref() == Some(email)
        })
        .map(|user| record_id_string(&user.id)))
}

/// A user named by username, email or record id (`users:…`).
async fn find_user_id(db: &Surreal<Client>, login: &str) -> Result<Option<String>, OrganizationError> {
    let users: Vec<CoreUser> = db.select("users").await?;
    Ok(users
        .into_iter()
        .map(|user| (record_id_string(&user.id), user))
        .find(|(id, user)| {
            id == login
                || user.username.as_deref() == Some(login)
                || user.email.as_deref() == Some(login)
        })
        .map(|(id, _)| id))
}

fn record_id_string(id: &surrealdb::types::RecordId) -> String {
    format!("{}:{}", id.table.as_str(), id.key.to_sql())
}

/// Selecting a new namespace and database creates them when they do not exist.
/// Migrations then establish the complete organization schema before its records
/// are inserted. The organization is the namespace named after it, with database `core`.
async fn create_and_migrate_org_database(
    databases: &crate::databases::Databases,
    org: &str,
) -> Result<(), OrganizationError> {
    // The one step that needs a handle that can move: the namespace does not exist yet.
    let db = databases.fresh_session();
    let namespace = databases.org_namespace(org);
    let database = crate::databases::ORG_DATABASE;
    db.use_ns(&namespace).await?;
    db.use_db(database).await?;
    log::info!("Created or selected organization database: {namespace}/{database}");

    let applied = migrate_org(&db, &namespace, database).await?;
    if applied.is_empty() {
        log::info!("Organization {org} migrations are up to date");
    } else {
        log::info!(
            "Applied organization migrations to {org}: {}",
            applied.join(", ")
        );
    }

    Ok(())
}

pub fn slugify(value: &str) -> String {
    value
        .trim()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .split('_')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

fn normalize_optional(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// Organization as shown on the desk list and detail pages.
#[derive(Debug, Clone, Serialize)]
pub struct OrganizationProfile {
    pub db_name: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    /// ISO 3166-1 alpha-2 country the organization is established in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// ISO 4217 currency its books are kept in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_login: Option<String>,
    pub member_count: u64,
    /// When a super user disabled the organization; absent while it is in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_at: Option<String>,
    pub date_created: String,
    pub date_updated: String,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct OrgProfileRow {
    name: String,
    db_name: String,
    description: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    country: Option<String>,
    #[serde(default)]
    currency: Option<String>,
    logo_file: Option<String>,
    owner_user_id: Option<String>,
    #[serde(default)]
    disabled_at: Option<Datetime>,
    date_created: Option<Datetime>,
    date_updated: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrgMemberRow {
    pub user_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub is_owner: bool,
    /// Active in this organization (`org_users.is_active`).
    pub is_active: bool,
    pub date_joined: String,
    /// Role names held in this organization.
    #[serde(default)]
    pub roles: Vec<String>,
    /// A developer for this organization only (`organization_users.is_developer`); super
    /// users are `users.is_super_user` and are not marked here.
    #[serde(default)]
    pub is_developer: bool,
}

/// A platform user for the super users' Users page.
#[derive(Debug, Clone, Serialize)]
pub struct PlatformUserRow {
    pub user_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub is_super_user: bool,
    pub is_active: bool,
    /// Organization database names this user belongs to.
    pub organizations: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OwnershipTransferRow {
    pub from_user_id: String,
    pub to_user_id: String,
    pub transferred_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_login: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_login: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub date_created: String,
}

/// Fields a super user may change on an organization's profile.
pub struct OrganizationUpdate<'a> {
    pub name: Option<&'a str>,
    /// Replaces the organization's email; it cannot be cleared.
    pub email: Option<&'a str>,
    pub description: Option<Option<&'a str>>,
    /// Replaces the country (ISO 3166-1 alpha-2); it cannot be cleared.
    pub country: Option<&'a str>,
    /// Replaces the currency (ISO 4217); it cannot be cleared.
    pub currency: Option<&'a str>,
}

/// Set the country and currency together (first-run setup); each is checked like an update's.
pub async fn set_region(
    databases: &crate::databases::Databases,
    db_name: &str,
    country: &str,
    currency: &str,
) -> Result<(), OrganizationError> {
    let country = region_code(country, 2, "country")?;
    let currency = region_code(currency, 3, "currency")?;
    let db = &*databases.platform().await?;
    db.query(
        "UPDATE organizations SET country = $country, currency = $currency, date_updated = time::now() \
         WHERE db_name = $org;",
    )
    .bind(("country", country))
    .bind(("currency", currency))
    .bind(("org", db_name.to_string()))
    .await?
    .check()?;
    Ok(())
}

/// A country (2 letters) or currency (3 letters) code, upper-cased; anything else is refused.
fn region_code(value: &str, length: usize, what: &str) -> Result<String, OrganizationError> {
    let code = value.trim().to_ascii_uppercase();
    if code.len() == length && code.chars().all(|c| c.is_ascii_alphabetic()) {
        Ok(code)
    } else {
        Err(OrganizationError::InvalidRegion(format!("Choose a valid {what}.")))
    }
}

fn logo_url_for(db_name: &str, logo_file: Option<&str>) -> Option<String> {
    logo_file
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|_| format!("/api/ui/organizations/{db_name}/logo"))
}

fn format_dt(value: Option<Datetime>) -> String {
    value.map(|dt| dt.to_string()).unwrap_or_default()
}

async fn login_for(
    db: &Surreal<Client>,
    user_id: &str,
) -> Result<Option<String>, OrganizationError> {
    let users: Vec<CoreUser> = db.select("users").await?;
    Ok(users
        .into_iter()
        .find(|user| record_id_string(&user.id) == user_id)
        .and_then(|user| user.username.or(user.email)))
}

async fn profile_from_row(
    db: &Surreal<Client>,
    row: OrgProfileRow,
) -> Result<OrganizationProfile, OrganizationError> {
    let owner_login = match row.owner_user_id.as_deref() {
        Some(id) => login_for(db, id).await?,
        None => None,
    };
    let organization_id = format!("organizations:{}", row.db_name);
    let mut response = db
        .query("SELECT user_id FROM organization_users WHERE organization_id = $org;")
        .bind(("org", organization_id))
        .await?
        .check()?;
    let members: Vec<MembershipRow> = response.take(0)?;
    let member_count = members.len() as u64;
    Ok(OrganizationProfile {
        logo_url: logo_url_for(&row.db_name, row.logo_file.as_deref()),
        db_name: row.db_name,
        name: row.name,
        description: row.description,
        email: row.email,
        country: row.country,
        currency: row.currency,
        owner_user_id: row.owner_user_id,
        owner_login,
        member_count,
        disabled_at: row.disabled_at.map(|dt| dt.to_string()),
        date_created: format_dt(row.date_created),
        date_updated: format_dt(row.date_updated),
    })
}

/// Every organization in the catalog (desk list).
pub async fn list_profiles(
    databases: &crate::databases::Databases,
) -> Result<Vec<OrganizationProfile>, OrganizationError> {
    let db = &*databases.platform().await?;
    let mut response = db
        .query(
            "SELECT name, db_name, description, email, country, currency, logo_file, owner_user_id, \
             disabled_at, date_created, date_updated FROM organizations ORDER BY name;",
        )
        .await?
        .check()?;
    let rows: Vec<OrgProfileRow> = response.take(0)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(profile_from_row(db, row).await?);
    }
    Ok(out)
}

/// One organization by database name.
pub async fn get_profile(
    databases: &crate::databases::Databases,
    db_name: &str,
) -> Result<OrganizationProfile, OrganizationError> {
    let db = &*databases.platform().await?;
    let mut response = db
        .query(
            "SELECT name, db_name, description, email, country, currency, logo_file, owner_user_id, \
             disabled_at, date_created, date_updated FROM organizations WHERE db_name = $org LIMIT 1;",
        )
        .bind(("org", db_name.to_string()))
        .await?
        .check()?;
    let rows: Vec<OrgProfileRow> = response.take(0)?;
    let row = rows
        .into_iter()
        .next()
        .ok_or_else(|| OrganizationError::OrganizationNotFound(db_name.to_string()))?;
    profile_from_row(db, row).await
}

/// Database names of the organizations a super user has disabled.
pub async fn disabled_db_names(db: &Surreal<Client>) -> Result<Vec<String>, surrealdb::Error> {
    let mut response = db
        .query("SELECT VALUE db_name FROM organizations WHERE disabled_at != NONE;")
        .await?
        .check()?;
    response.take(0)
}

/// Update name, description and/or parent.
pub async fn update_profile(
    databases: &crate::databases::Databases,
    db_name: &str,
    update: OrganizationUpdate<'_>,
) -> Result<OrganizationProfile, OrganizationError> {
    let db = &*databases.platform().await?;
    let _ = get_profile(databases, db_name).await?;

    if let Some(name) = update.name {
        let name = name.trim();
        if name.is_empty() {
            return Err(OrganizationError::EmptyOrganizationName);
        }
        db.query(
            "UPDATE organizations SET name = $name, date_updated = time::now() WHERE db_name = $org;",
        )
        .bind(("name", name.to_string()))
        .bind(("org", db_name.to_string()))
        .await?
        .check()?;
    }
    if let Some(email) = update.email {
        if !is_valid_email(email) {
            return Err(OrganizationError::InvalidOrganizationEmail);
        }
        db.query(
            "UPDATE organizations SET email = $email, date_updated = time::now() WHERE db_name = $org;",
        )
        .bind(("email", email.trim().to_string()))
        .bind(("org", db_name.to_string()))
        .await?
        .check()?;
    }
    for (column, value, length, what) in [
        ("country", update.country, 2, "country"),
        ("currency", update.currency, 3, "currency"),
    ] {
        let Some(value) = value else { continue };
        let code = region_code(value, length, what)?;
        db.query(format!(
            "UPDATE organizations SET {column} = $code, date_updated = time::now() WHERE db_name = $org;"
        ))
        .bind(("code", code))
        .bind(("org", db_name.to_string()))
        .await?
        .check()?;
    }
    if let Some(description) = update.description {
        let description = description
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        db.query(
            "UPDATE organizations SET description = $description, date_updated = time::now() WHERE db_name = $org;",
        )
        .bind(("description", description))
        .bind(("org", db_name.to_string()))
        .await?
        .check()?;
    }
    get_profile(databases, db_name).await
}

/// Save a logo from base64 bytes into `app_dir/orgs/<db>/logo.<ext>`.
pub async fn set_logo(
    databases: &crate::databases::Databases,
    app_dir: &AppDir,
    db_name: &str,
    filename: &str,
    data_base64: &str,
) -> Result<OrganizationProfile, OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    let from_name = std::path::Path::new(filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = match from_name.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "ico" | "jfif" => {
            if from_name == "jfif" {
                "jpg".to_string()
            } else {
                from_name
            }
        }
        _ => {
            let mime = data_base64
                .strip_prefix("data:")
                .and_then(|rest| rest.split(';').next())
                .unwrap_or("")
                .to_ascii_lowercase();
            match mime.as_str() {
                "image/png" => "png".into(),
                "image/jpeg" | "image/jpg" => "jpg".into(),
                "image/webp" => "webp".into(),
                "image/gif" => "gif".into(),
                "image/svg+xml" => "svg".into(),
                "image/x-icon" | "image/vnd.microsoft.icon" => "ico".into(),
                _ => {
                    return Err(OrganizationError::InvalidLogo(
                        "use a png, jpg, webp, gif, svg or ico file".into(),
                    ));
                }
            }
        }
    };
    let raw = data_base64
        .split(',')
        .next_back()
        .unwrap_or(data_base64)
        .trim();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw)
        .map_err(|_| OrganizationError::InvalidLogo("the file data is not valid base64".into()))?;
    if bytes.is_empty() || bytes.len() > 2_000_000 {
        return Err(OrganizationError::InvalidLogo(
            "logo must be between 1 byte and 2 MB".into(),
        ));
    }
    let directory = app_dir
        .ensure_org(db_name)
        .await
        .map_err(|error| OrganizationError::Io(error.to_string()))?;
    let file_name = format!("logo.{ext}");
    let path = directory.join(&file_name);
    // Drop any previous logo.* so only one remains.
    if let Ok(mut entries) = tokio::fs::read_dir(&directory).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("logo.") && name != file_name {
                let _ = tokio::fs::remove_file(entry.path()).await;
            }
        }
    }
    tokio::fs::write(&path, &bytes)
        .await
        .map_err(|error| OrganizationError::Io(error.to_string()))?;

    let db = &*databases.platform().await?;
    db.query(
        "UPDATE organizations SET logo_file = $file, date_updated = time::now() WHERE db_name = $org;",
    )
    .bind(("file", file_name))
    .bind(("org", db_name.to_string()))
    .await?
    .check()?;
    get_profile(databases, db_name).await
}

/// Remove the staged logo file and clear `logo_file`.
pub async fn clear_logo(
    databases: &crate::databases::Databases,
    app_dir: &AppDir,
    db_name: &str,
) -> Result<OrganizationProfile, OrganizationError> {
    let db = &*databases.platform().await?;
    let mut response = db
        .query("SELECT logo_file FROM organizations WHERE db_name = $org LIMIT 1;")
        .bind(("org", db_name.to_string()))
        .await?
        .check()?;
    #[derive(Debug, Deserialize, SurrealValue)]
    struct LogoRow {
        logo_file: Option<String>,
    }
    let rows: Vec<LogoRow> = response.take(0)?;
    if rows.is_empty() {
        return Err(OrganizationError::OrganizationNotFound(db_name.to_string()));
    }
    if let Some(file) = rows
        .into_iter()
        .next()
        .and_then(|row| row.logo_file)
        .filter(|f| !f.trim().is_empty())
    {
        let path = app_dir
            .org_dir(db_name)
            .map_err(|error| OrganizationError::Io(error.to_string()))?
            .join(file);
        let _ = tokio::fs::remove_file(path).await;
    }
    db.query(
        "UPDATE organizations SET logo_file = NONE, date_updated = time::now() WHERE db_name = $org;",
    )
    .bind(("org", db_name.to_string()))
    .await?
    .check()?;
    get_profile(databases, db_name).await
}

/// Read the staged logo bytes and a content type, if present.
pub async fn read_logo(
    databases: &crate::databases::Databases,
    app_dir: &AppDir,
    db_name: &str,
) -> Result<Option<(Vec<u8>, &'static str)>, OrganizationError> {
    let db = &*databases.platform().await?;
    let mut response = db
        .query("SELECT logo_file FROM organizations WHERE db_name = $org LIMIT 1;")
        .bind(("org", db_name.to_string()))
        .await?
        .check()?;
    #[derive(Debug, Deserialize, SurrealValue)]
    struct LogoRow {
        logo_file: Option<String>,
    }
    let rows: Vec<LogoRow> = response.take(0)?;
    let Some(row) = rows.into_iter().next() else {
        return Err(OrganizationError::OrganizationNotFound(db_name.to_string()));
    };
    let Some(file) = row.logo_file.filter(|f| !f.trim().is_empty()) else {
        return Ok(None);
    };
    let path = app_dir
        .org_dir(db_name)
        .map_err(|error| OrganizationError::Io(error.to_string()))?
        .join(&file);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|error| OrganizationError::Io(error.to_string()))?;
    let content_type = match std::path::Path::new(&file)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    };
    Ok(Some((bytes, content_type)))
}

/// Whether `actor_user_id` may list and manage members in `db_name`.
pub async fn can_manage_users(
    databases: &crate::databases::Databases,
    db_name: &str,
    actor_user_id: &str,
) -> Result<bool, OrganizationError> {
    has_permission(databases, db_name, actor_user_id, crate::roles::permission::MEMBERS_MANAGE).await
}

/// Whether `actor_user_id` holds the kernel permission `permission` in `db_name`.
///
/// The owner always does. Otherwise the actor must be an active member and one of their roles must
/// carry the permission (see [`crate::roles::permissions_of`]). Being a developer or a super user grants nothing here.
pub async fn has_permission(
    databases: &crate::databases::Databases,
    db_name: &str,
    actor_user_id: &str,
    permission: &str,
) -> Result<bool, OrganizationError> {
    let profile = get_profile(databases, db_name).await?;
    if profile.owner_user_id.as_deref() == Some(actor_user_id) {
        return Ok(true);
    }
    // Must be a member first.
    let organization_id = format!("organizations:{db_name}");
    let mut response = databases
        .platform()
        .await?
        .query(
            "SELECT VALUE user_id FROM organization_users \
             WHERE organization_id = $org AND user_id = $user AND deleted_at = NONE LIMIT 1;",
        )
        .bind(("org", organization_id))
        .bind(("user", actor_user_id.to_string()))
        .await?
        .check()?;
    let links: Vec<String> = response.take(0)?;
    if links.is_empty() {
        return Ok(false);
    }
    let db = &*databases.org(db_name).await?;
    // Soft-deleted or inactive org membership cannot manage users.
    let mut active = db
        .query(
            "SELECT VALUE is_active FROM org_users \
             WHERE core_user_id = $user AND deleted_at = NONE LIMIT 1;",
        )
        .bind(("user", actor_user_id.to_string()))
        .await?
        .check()?;
    let flags: Vec<bool> = active.take(0)?;
    if !flags.first().copied().unwrap_or(false) {
        return Ok(false);
    }
    crate::roles::ensure_system_roles(db).await?;
    let roles = crate::roles::roles_of(db, actor_user_id).await?;
    let held = crate::roles::permissions_of(db, &roles).await?;
    Ok(held.iter().any(|key| key == permission))
}

/// True when the actor may grant or revoke `org_admin` (org_admin or owner).
pub async fn can_manage_admin_role(
    databases: &crate::databases::Databases,
    db_name: &str,
    actor_user_id: &str,
) -> Result<bool, OrganizationError> {
    let profile = get_profile(databases, db_name).await?;
    if profile.owner_user_id.as_deref() == Some(actor_user_id) {
        return Ok(true);
    }
    let db = &*databases.org(db_name).await?;
    let roles = crate::roles::roles_of(db, actor_user_id).await?;
    Ok(roles.iter().any(|role| role == crate::roles::ORG_ADMIN))
}

/// What a person may do in one organization, as `/api/auth/me` reports it.
#[derive(Debug, Clone, Default)]
pub struct MemberPermissions {
    pub is_owner: bool,
    /// [`can_manage_users`].
    pub can_manage_users: bool,
    /// [`can_manage_admin_role`].
    pub can_manage_org: bool,
    /// May create and edit roles and give them to members.
    pub can_manage_roles: bool,
    /// Every kernel permission their roles carry (all of them for the owner).
    pub permissions: Vec<String>,
    /// [`is_org_developer`].
    pub is_org_developer: bool,
    /// Belongs to the organization. A super user may be inside one that is not theirs.
    pub is_member: bool,
    /// Their role names in the organization.
    pub roles: Vec<String>,
}

/// The answers of [`can_manage_users`], [`can_manage_admin_role`] and [`is_org_developer`] at once,
/// from sessions already on the core database (`core`) and the organization's (`org`). Those
/// functions select databases themselves, so they need a fresh session each, and a fresh session
/// costs a database sign-in (about 150 ms) before its first query.
pub async fn member_permissions(
    cache: &crate::cache::Cache,
    core: &Surreal<Client>,
    org: &Surreal<Client>,
    db_name: &str,
    actor_user_id: &str,
) -> Result<MemberPermissions, OrganizationError> {
    let mut response = core
        .query(
            "SELECT VALUE owner_user_id FROM organizations WHERE db_name = $db_name LIMIT 1; \
             SELECT is_developer FROM organization_users \
             WHERE organization_id = $org AND user_id = $user AND deleted_at = NONE LIMIT 1;",
        )
        .bind(("db_name", db_name.to_string()))
        .bind(("org", format!("organizations:{db_name}")))
        .bind(("user", actor_user_id.to_string()))
        .await?
        .check()?;
    let owners: Vec<Option<String>> = response.take(0)?;
    if owners.is_empty() {
        return Err(OrganizationError::OrganizationNotFound(db_name.to_string()));
    }
    #[derive(Deserialize, SurrealValue)]
    struct Link {
        is_developer: Option<bool>,
    }
    let links: Vec<Link> = response.take(1)?;
    let is_owner = owners.into_iter().next().flatten().as_deref() == Some(actor_user_id);
    let member_developer = links.first().and_then(|link| link.is_developer).unwrap_or(false);

    let mut active = org
        .query(
            "SELECT VALUE is_active FROM org_users \
             WHERE core_user_id = $user AND deleted_at = NONE LIMIT 1;",
        )
        .bind(("user", actor_user_id.to_string()))
        .await?
        .check()?;
    let active: Vec<bool> = active.take(0)?;
    let is_active = active.first().copied().unwrap_or(false);
    crate::roles::ensure_system_roles(org).await?;
    let roles = crate::roles::roles_of_cached(cache, db_name, org, actor_user_id).await?;
    // Only the owner holds everything; a developer or super user gets an organization's rights from its roles.
    let permissions: Vec<String> = if is_owner {
        crate::roles::permission::CATALOG.iter().map(|(key, _, _)| key.to_string()).collect()
    } else if !links.is_empty() && is_active {
        crate::roles::permissions_of(org, &roles).await?
    } else {
        Vec::new()
    };
    let holds = |wanted: &str| permissions.iter().any(|key| key == wanted);

    Ok(MemberPermissions {
        is_owner,
        can_manage_users: holds(crate::roles::permission::MEMBERS_MANAGE),
        can_manage_org: holds(crate::roles::permission::ORG_SETTINGS),
        can_manage_roles: holds(crate::roles::permission::ROLES_MANAGE),
        is_org_developer: member_developer && is_active,
        is_member: !links.is_empty(),
        permissions,
        roles,
    })
}

/// Every platform user (the super users' Users page).
pub async fn list_platform_users(
    databases: &crate::databases::Databases,
) -> Result<Vec<PlatformUserRow>, OrganizationError> {
    let db = &*databases.platform().await?;
    let users: Vec<CoreUser> = db.select("users").await?;
    let mut response = db
        .query("SELECT user_id, organization_id FROM organization_users;")
        .await?
        .check()?;
    #[derive(Debug, Deserialize, SurrealValue)]
    struct Link {
        user_id: String,
        organization_id: String,
    }
    let links: Vec<Link> = response.take(0)?;
    let mut out = Vec::with_capacity(users.len());
    for user in users {
        let user_id = record_id_string(&user.id);
        let mut organizations: Vec<String> = links
            .iter()
            .filter(|link| link.user_id == user_id)
            .filter_map(|link| {
                link.organization_id
                    .strip_prefix("organizations:")
                    .map(str::to_string)
            })
            .collect();
        organizations.sort();
        organizations.dedup();
        out.push(PlatformUserRow {
            user_id,
            username: user.username,
            email: user.email,
            display_name: user.display_name,
            is_super_user: user.is_super_user,
            is_active: user.is_active,
            organizations,
        });
    }
    out.sort_by(|a, b| {
        a.username
            .as_deref()
            .unwrap_or("")
            .cmp(b.username.as_deref().unwrap_or(""))
    });
    Ok(out)
}

/// Members of an organization (core catalog), with roles from the org database.
pub async fn list_members(
    databases: &crate::databases::Databases,
    db_name: &str,
) -> Result<Vec<OrgMemberRow>, OrganizationError> {
    let profile = get_profile(databases, db_name).await?;
    let core = databases.platform().await?;
    let organization_id = format!("organizations:{db_name}");
    let mut response = core
        .query(
            "SELECT user_id, date_created, is_developer FROM organization_users \
             WHERE organization_id = $org AND deleted_at = NONE \
             ORDER BY date_created;",
        )
        .bind(("org", organization_id))
        .await?
        .check()?;
    #[derive(Debug, Deserialize, SurrealValue)]
    struct MemberLink {
        user_id: String,
        date_created: Option<Datetime>,
        is_developer: Option<bool>,
    }
    let links: Vec<MemberLink> = response.take(0)?;
    let users: Vec<CoreUser> = core.select("users").await?;
    let db = &*databases.org(db_name).await?;
    let _ = crate::roles::ensure_system_roles(db).await;
    let mut active_response = db
        .query("SELECT core_user_id, is_active FROM org_users WHERE deleted_at = NONE;")
        .await?
        .check()?;
    #[derive(Debug, Deserialize, SurrealValue)]
    struct OrgActive {
        core_user_id: String,
        is_active: bool,
    }
    let org_active: Vec<OrgActive> = active_response.take(0)?;
    let mut out = Vec::with_capacity(links.len());
    for link in links {
        let user = users
            .iter()
            .find(|user| record_id_string(&user.id) == link.user_id);
        let is_active = org_active
            .iter()
            .find(|row| row.core_user_id == link.user_id)
            .map(|row| row.is_active)
            .unwrap_or(true);
        let roles = crate::roles::roles_of(db, &link.user_id)
            .await
            .unwrap_or_default();
        out.push(OrgMemberRow {
            is_owner: profile.owner_user_id.as_deref() == Some(link.user_id.as_str()),
            user_id: link.user_id,
            username: user.and_then(|u| u.username.clone()),
            email: user.and_then(|u| u.email.clone()),
            display_name: user.and_then(|u| u.display_name.clone()),
            is_active,
            date_joined: format_dt(link.date_created),
            roles,
            is_developer: link.is_developer.unwrap_or(false),
        });
    }
    Ok(out)
}

/// Create a new account and assign it to the organization, or assign an existing login.
pub async fn add_member(
    databases: &crate::databases::Databases,
    db_name: &str,
    new_user: Option<(&str, &str, &str)>,
    existing_login: Option<&str>,
) -> Result<(), OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    match (new_user, existing_login) {
        (Some((username, email, password)), None) => {
            let user_id = create_user(databases, username, email, password).await?;
            mark_made_for(databases, db_name, &user_id).await?;
            assign_user(databases, username, db_name).await?;
        }
        (None, Some(login)) => {
            assign_user(databases, login, db_name).await?;
        }
        _ => return Err(OrganizationError::MissingUserCredentials),
    }
    Ok(())
}

/// Grant a role to a member. `actor_may_manage_admin` must be true to grant `org_admin`.
pub async fn grant_member_role(
    databases: &crate::databases::Databases,
    db_name: &str,
    target_user_id: &str,
    role: &str,
    actor_may_manage_admin: bool,
) -> Result<(), OrganizationError> {
    if role == crate::roles::ORG_ADMIN && !actor_may_manage_admin {
        return Err(OrganizationError::CannotManageAdminRole);
    }
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.org(db_name).await?;
    crate::roles::ensure_system_roles(db).await?;
    crate::roles::grant_by_id(db, target_user_id, role)
        .await
        .map_err(|error| match error {
            crate::roles::RoleError::NotAMember(_, _) => {
                OrganizationError::NotAMember(target_user_id.to_string(), db_name.to_string())
            }
            other => OrganizationError::Role(other.to_string()),
        })?;
    Ok(())
}

/// Revoke a role from a member. `actor_may_manage_admin` must be true to revoke `org_admin`.
pub async fn revoke_member_role(
    databases: &crate::databases::Databases,
    db_name: &str,
    target_user_id: &str,
    role: &str,
    actor_may_manage_admin: bool,
) -> Result<(), OrganizationError> {
    if role == crate::roles::ORG_ADMIN && !actor_may_manage_admin {
        return Err(OrganizationError::CannotManageAdminRole);
    }
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.org(db_name).await?;
    crate::roles::revoke_by_id(db, target_user_id, role)
        .await
        .map_err(|error| OrganizationError::Role(error.to_string()))?;
    Ok(())
}

/// Create a custom role (`custom.<slug>`) in the organization.
pub async fn create_org_role(
    databases: &crate::databases::Databases,
    db_name: &str,
    slug: &str,
    label: &str,
    description: Option<&str>,
) -> Result<crate::roles::RoleSummary, OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.org(db_name).await?;
    crate::roles::create_custom(db, slug, label, description)
        .await
        .map_err(|error| OrganizationError::Role(error.to_string()))
}

/// Update a custom role's label/description.
pub async fn update_org_role(
    databases: &crate::databases::Databases,
    db_name: &str,
    role: &str,
    label: Option<&str>,
    description: Option<Option<&str>>,
) -> Result<(), OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.org(db_name).await?;
    crate::roles::update_custom(db, role, label, description)
        .await
        .map_err(|error| OrganizationError::Role(error.to_string()))
}

/// Every kernel permission with whether `role` holds it, and whether it does so by definition
/// (a system role) or because an administrator gave it.
pub async fn role_kernel_permissions(
    databases: &crate::databases::Databases,
    db_name: &str,
    role: &str,
) -> Result<Vec<RoleKernelPermission>, OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.org(db_name).await?;
    crate::roles::ensure_system_roles(db).await?;
    let built_in = crate::roles::builtin_permissions(role);
    let granted = crate::roles::granted_permissions(db, role).await?;
    Ok(crate::roles::permission::CATALOG
        .iter()
        .map(|(key, label, description)| RoleKernelPermission {
            key: key.to_string(),
            label: label.to_string(),
            description: description.to_string(),
            granted: built_in.contains(key) || granted.iter().any(|g| g == key),
            built_in: built_in.contains(key),
        })
        .collect())
}

/// One kernel permission as shown for a role.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RoleKernelPermission {
    pub key: String,
    pub label: String,
    pub description: String,
    pub granted: bool,
    /// Held by definition; cannot be taken away.
    pub built_in: bool,
}

/// Set the kernel permissions of a custom role. `actor_permissions` are the actor's own: nobody can
/// give a role a permission they do not hold themselves.
pub async fn set_org_role_permissions(
    databases: &crate::databases::Databases,
    db_name: &str,
    role: &str,
    keys: &[String],
    actor_permissions: &[String],
) -> Result<(), OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.org(db_name).await?;
    let before = crate::roles::granted_permissions(db, role).await?;
    if let Some(key) = keys
        .iter()
        .find(|key| !before.contains(key) && !actor_permissions.contains(key))
    {
        return Err(OrganizationError::Role(format!(
            "you cannot give a role the permission `{key}` because you do not hold it yourself"
        )));
    }
    crate::roles::set_role_permissions(db, role, keys)
        .await
        .map_err(|error| OrganizationError::Role(error.to_string()))
}

/// Set the record access of a custom role (see [`crate::roles::set_role_grants`]).
pub async fn set_org_role_grants(
    databases: &crate::databases::Databases,
    db_name: &str,
    role: &str,
    grants: &[(String, Vec<String>)],
) -> Result<(), OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.org(db_name).await?;
    crate::roles::set_role_grants(db, role, grants)
        .await
        .map_err(|error| OrganizationError::Role(error.to_string()))
}

/// Delete a custom role and soft-revoke its holders.
pub async fn delete_org_role(
    databases: &crate::databases::Databases,
    db_name: &str,
    role: &str,
) -> Result<(), OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.org(db_name).await?;
    crate::roles::delete_custom(db, role)
        .await
        .map_err(|error| OrganizationError::Role(error.to_string()))
}

/// Ownership transfer history for an organization.
pub async fn list_ownership_transfers(
    databases: &crate::databases::Databases,
    db_name: &str,
) -> Result<Vec<OwnershipTransferRow>, OrganizationError> {
    let _ = get_profile(databases, db_name).await?;
    let db = &*databases.platform().await?;
    let organization_id = format!("organizations:{db_name}");
    let mut response = db
        .query(
            "SELECT from_user_id, to_user_id, transferred_by, note, date_created \
             FROM org_ownership_transfers WHERE organization_id = $org ORDER BY date_created DESC;",
        )
        .bind(("org", organization_id))
        .await?
        .check()?;
    #[derive(Debug, Deserialize, SurrealValue)]
    struct TransferDb {
        from_user_id: String,
        to_user_id: String,
        transferred_by: String,
        note: Option<String>,
        date_created: Option<Datetime>,
    }
    let rows: Vec<TransferDb> = response.take(0)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(OwnershipTransferRow {
            from_login: login_for(db, &row.from_user_id).await?,
            to_login: login_for(db, &row.to_user_id).await?,
            from_user_id: row.from_user_id,
            to_user_id: row.to_user_id,
            transferred_by: row.transferred_by,
            note: row.note,
            date_created: format_dt(row.date_created),
        });
    }
    Ok(out)
}

/// Whether `user_id` may use the developer tools of the organization `db_name`. A super user
/// (`users.is_super_user`) may in every organization; anyone else only through an active
/// membership there marked `is_developer`, which a super user sets.
pub async fn is_org_developer(
    databases: &crate::databases::Databases,
    db_name: &str,
    user_id: &str,
    is_super_user: bool,
) -> Result<bool, OrganizationError> {
    if is_super_user {
        return Ok(true);
    }
    let db = &*databases.platform().await?;
    let mut response = db
        .query(
            "SELECT VALUE is_developer FROM organization_users \
             WHERE organization_id = $org AND user_id = $user AND deleted_at = NONE \
             AND $db IN (SELECT VALUE db_name FROM organizations WHERE db_name = $db AND disabled_at = NONE) LIMIT 1;",
        )
        .bind(("org", format!("organizations:{db_name}")))
        .bind(("db", db_name.to_string()))
        .bind(("user", user_id.to_string()))
        .await?
        .check()?;
    let flags: Vec<Option<bool>> = response.take(0)?;
    if flags.into_iter().next().flatten() != Some(true) {
        return Ok(false);
    }
    // Deactivated in the organization: what they were there ends too.
    let mut response = databases
        .org(db_name)
        .await?
        .query("SELECT VALUE is_active FROM org_users WHERE core_user_id = $user AND deleted_at = NONE LIMIT 1;")
        .bind(("user", user_id.to_string()))
        .await?
        .check()?;
    let active: Vec<bool> = response.take(0)?;
    Ok(active.first() == Some(&true))
}

/// The organizations `user_id` is a developer of, by [`is_org_developer`]'s rules for anyone who is not a super user.
pub async fn developer_organizations(
    databases: &crate::databases::Databases,
    user_id: &str,
) -> Result<Vec<String>, OrganizationError> {
    let mut response = databases
        .platform()
        .await?
        .query(
            "SELECT VALUE organization_id FROM organization_users \
             WHERE user_id = $user AND is_developer = true AND deleted_at = NONE;",
        )
        .bind(("user", user_id.to_string()))
        .await?
        .check()?;
    let marked: Vec<String> = response.take(0)?;
    let mut names = Vec::new();
    for name in marked.iter().filter_map(|id| id.strip_prefix("organizations:")) {
        if is_org_developer(databases, name, user_id, false).await? {
            names.push(name.to_string());
        }
    }
    Ok(names)
}

/// Make a member a developer of the organization `db_name`, or stop them being one. They must be
/// an active member: leaving or being removed from the organization ends it too.
pub async fn set_org_developer(
    databases: &crate::databases::Databases,
    db_name: &str,
    user_id: &str,
    on: bool,
) -> Result<(), OrganizationError> {
    let db = &*databases.platform().await?;
    let mut response = db
        .query(
            "UPDATE organization_users SET is_developer = $on \
             WHERE organization_id = $org AND user_id = $user AND deleted_at = NONE RETURN VALUE id;",
        )
        .bind(("on", on))
        .bind(("org", format!("organizations:{db_name}")))
        .bind(("user", user_id.to_string()))
        .await?
        .check()?;
    let changed: Vec<surrealdb::types::RecordId> = response.take(0)?;
    if changed.is_empty() {
        return Err(OrganizationError::NotAMember(
            user_id.to_string(),
            db_name.to_string(),
        ));
    }
    Ok(())
}

/// Make the account `login` (username or email) a developer of the organization `db_name`, or stop
/// that, from the command line. A super user is another thing: see [`crate::super_users`].
pub async fn set_developer_by_login(
    databases: &crate::databases::Databases,
    login: &str,
    db_name: &str,
    on: bool,
) -> Result<(), OrganizationError> {
    let db = &*databases.platform().await?;
    let mut response = db
        .query("SELECT VALUE id FROM users WHERE username = $login OR email = $login LIMIT 1;")
        .bind(("login", login.to_string()))
        .await?
        .check()?;
    let found: Vec<surrealdb::types::RecordId> = response.take(0)?;
    let user = found
        .into_iter()
        .next()
        .ok_or_else(|| OrganizationError::UserNotFound(login.to_string()))?;
    set_org_developer(databases, db_name, &record_id_string(&user), on)
        .await
        .map_err(|error| match error {
            OrganizationError::NotAMember(_, org) => {
                OrganizationError::NotAMember(login.to_string(), org)
            }
            other => other,
        })
}

/// True when the actor is the organization owner.
pub async fn is_owner(
    databases: &crate::databases::Databases,
    db_name: &str,
    actor_user_id: &str,
) -> Result<bool, OrganizationError> {
    let profile = get_profile(databases, db_name).await?;
    Ok(profile.owner_user_id.as_deref() == Some(actor_user_id))
}

fn guard_target(
    profile_owner: Option<&str>,
    actor_user_id: &str,
    target_user_id: &str,
) -> Result<(), OrganizationError> {
    if target_user_id == actor_user_id {
        return Err(OrganizationError::CannotTargetSelf);
    }
    if profile_owner == Some(target_user_id) {
        return Err(OrganizationError::CannotTargetOwner);
    }
    Ok(())
}

/// Soft-kick a member: mark membership deleted, leave rows in place.
pub async fn soft_kick_member(
    databases: &crate::databases::Databases,
    db_name: &str,
    target_user_id: &str,
    actor_user_id: &str,
) -> Result<(), OrganizationError> {
    if !is_owner(databases, db_name, actor_user_id).await? {
        return Err(OrganizationError::OwnerRequired);
    }
    let profile = get_profile(databases, db_name).await?;
    guard_target(
        profile.owner_user_id.as_deref(),
        actor_user_id,
        target_user_id,
    )?;
    let organization_id = format!("organizations:{db_name}");
    let db = &*databases.platform().await?;
    db.query(
        "UPDATE organization_users SET deleted_at = time::now(), deleted_by = $by \
         WHERE organization_id = $org AND user_id = $user AND deleted_at = NONE;",
    )
    .bind(("org", organization_id))
    .bind(("user", target_user_id.to_string()))
    .bind(("by", actor_user_id.to_string()))
    .await?
    .check()?;
    let db = &*databases.org(db_name).await?;
    db.query(
        "UPDATE org_users SET deleted_at = time::now(), deleted_by = $by, is_active = false \
         WHERE core_user_id = $user AND deleted_at = NONE; \
         UPDATE org_user_roles SET deleted_at = time::now(), deleted_by = $by \
         WHERE org_user.core_user_id = $user AND deleted_at = NONE;",
    )
    .bind(("user", target_user_id.to_string()))
    .bind(("by", actor_user_id.to_string()))
    .await?
    .check()?;
    Ok(())
}

/// Set `org_users.is_active` for a member of this organization.
pub async fn set_member_active(
    databases: &crate::databases::Databases,
    db_name: &str,
    target_user_id: &str,
    is_active: bool,
    actor_user_id: &str,
) -> Result<(), OrganizationError> {
    let profile = get_profile(databases, db_name).await?;
    guard_target(
        profile.owner_user_id.as_deref(),
        actor_user_id,
        target_user_id,
    )?;
    let db = &*databases.org(db_name).await?;
    let mut response = db
        .query(
            "UPDATE org_users SET is_active = $active \
             WHERE core_user_id = $user AND deleted_at = NONE RETURN AFTER;",
        )
        .bind(("user", target_user_id.to_string()))
        .bind(("active", is_active))
        .await?
        .check()?;
    let rows: Vec<serde_json::Value> = response.take(0)?;
    if rows.is_empty() {
        return Err(OrganizationError::NotAMember(
            target_user_id.to_string(),
            db_name.to_string(),
        ));
    }
    Ok(())
}

/// Remember that `db_name` made this account.
pub async fn mark_made_for(databases: &crate::databases::Databases, db_name: &str, user_id: &str) -> Result<(), OrganizationError> {
    databases
        .platform()
        .await?
        .query("UPDATE type::record('users', $key) SET made_for = $org;")
        .bind(("key", user_id.strip_prefix("users:").unwrap_or(user_id).to_string()))
        .bind(("org", format!("organizations:{db_name}")))
        .await?
        .check()?;
    Ok(())
}

/// May this organization decide how the person signs in? An account works on the whole server, and an owner can make anyone a
/// member, so being a member is not enough: the account was made for this organization (or there is no other), the person
/// is in no other, and is not a super user.
pub async fn governs_account(databases: &crate::databases::Databases, db_name: &str, user_id: &str) -> Result<bool, OrganizationError> {
    let mut response = databases
        .platform()
        .await?
        .query(
            "LET $account = (SELECT is_super_user, made_for FROM ONLY type::record('users', $key)); \
             LET $in = array::distinct((SELECT VALUE organization_id FROM organization_users WHERE user_id = $user AND deleted_at = NONE)); \
             RETURN $account != NONE AND $account.is_super_user != true AND $in = [$org] \
                 AND ($account.made_for = $org OR count(SELECT VALUE id FROM organizations) = 1);",
        )
        .bind(("key", user_id.strip_prefix("users:").unwrap_or(user_id).to_string()))
        .bind(("user", user_id.to_string()))
        .bind(("org", format!("organizations:{db_name}")))
        .await?
        .check()?;
    Ok(response.take::<Option<bool>>(2)?.unwrap_or(false))
}

/// Set a member's core login password. Owner only, and only for an account the organization governs.
pub async fn set_member_password(
    databases: &crate::databases::Databases,
    db_name: &str,
    target_user_id: &str,
    new_password: &str,
    actor_user_id: &str,
) -> Result<(), OrganizationError> {
    if !is_owner(databases, db_name, actor_user_id).await? {
        return Err(OrganizationError::OwnerRequired);
    }
    let profile = get_profile(databases, db_name).await?;
    if target_user_id == actor_user_id {
        return Err(OrganizationError::CannotTargetSelf);
    }
    if profile.owner_user_id.as_deref() == Some(target_user_id) {
        return Err(OrganizationError::CannotTargetOwner);
    }
    let organization_id = format!("organizations:{db_name}");
    let db = &*databases.platform().await?;
    let mut response = db
        .query(
            "SELECT VALUE user_id FROM organization_users \
             WHERE organization_id = $org AND user_id = $user AND deleted_at = NONE LIMIT 1;",
        )
        .bind(("org", organization_id))
        .bind(("user", target_user_id.to_string()))
        .await?
        .check()?;
    let links: Vec<String> = response.take(0)?;
    if links.is_empty() {
        return Err(OrganizationError::NotAMember(
            target_user_id.to_string(),
            db_name.to_string(),
        ));
    }
    if !governs_account(databases, db_name, target_user_id).await? {
        return Err(OrganizationError::AccountNotGoverned);
    }
    let hashed = hash_password(new_password)
        .map_err(|err| OrganizationError::PasswordHash(err.to_string()))?;
    let key = target_user_id
        .strip_prefix("users:")
        .unwrap_or(target_user_id);
    db.query("UPDATE type::record('users', $key) SET hashed_password = $hashed;")
        .bind(("key", key.to_string()))
        .bind(("hashed", hashed))
        .await?
        .check()?;
    Ok(())
}

/// Derive a username from an email local-part for invites.
pub fn username_from_email(email: &str) -> String {
    let local = email.split('@').next().unwrap_or("user");
    let mut out: String = local
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    out = out
        .trim_matches(|c| c == '.' || c == '_' || c == '-')
        .to_string();
    if out.len() < 3 {
        out = format!("user_{out}");
    }
    if out.len() < 3 {
        out = "user".into();
    }
    out.chars().take(48).collect()
}

/// Invite: create user with generated password and assign.
/// Returns `(username, temporary_password)`. If the email already exists, assigns that
/// account and returns an empty password (credentials are not changed).
pub async fn invite_member(
    databases: &crate::databases::Databases,
    db_name: &str,
    email: &str,
    username: Option<&str>,
) -> Result<(String, String), OrganizationError> {
    let email = email.trim();
    if !email.contains('@') || email.chars().any(char::is_whitespace) {
        return Err(OrganizationError::MissingUserCredentials);
    }
    let base_name = username
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| username_from_email(email));
    if base_name.len() < 3 || base_name.chars().any(char::is_whitespace) {
        return Err(OrganizationError::MissingUserCredentials);
    }
    let db = &*databases.platform().await?;
    let users: Vec<CoreUser> = db.select("users").await?;
    if users.iter().any(|u| u.email.as_deref() == Some(email)) {
        assign_user(databases, email, db_name).await?;
        let login = users
            .iter()
            .find(|u| u.email.as_deref() == Some(email))
            .and_then(|u| u.username.clone())
            .unwrap_or_else(|| email.to_string());
        return Ok((login, String::new()));
    }
    let password = aether_orm::generate_password(16);
    for attempt in 0..20 {
        let candidate = if attempt == 0 {
            base_name.clone()
        } else {
            format!("{base_name}{attempt}")
        };
        if users
            .iter()
            .any(|u| u.username.as_deref() == Some(candidate.as_str()))
        {
            continue;
        }
        let user_id = create_user(databases, &candidate, email, &password).await?;
        mark_made_for(databases, db_name, &user_id).await?;
        assign_user(databases, &candidate, db_name).await?;
        return Ok((candidate, password));
    }
    Err(OrganizationError::UserExists(base_name))
}

/// Account id (`users:…`) and username for an email, if one exists.
pub async fn user_by_email(
    databases: &crate::databases::Databases,
    email: &str,
) -> Result<Option<(String, String)>, OrganizationError> {
    let db = &*databases.platform().await?;
    let users: Vec<CoreUser> = db.select("users").await?;
    Ok(users
        .into_iter()
        .find(|user| user.email.as_deref() == Some(email))
        .map(|user| {
            let username = user.username.clone().unwrap_or_else(|| email.to_string());
            (record_id_string(&user.id), username)
        }))
}

/// Set the name shown for a member inside one organization.
pub async fn set_org_display_name(
    databases: &crate::databases::Databases,
    db_name: &str,
    user_id: &str,
    display_name: &str,
) -> Result<(), OrganizationError> {
    let display_name = display_name.trim();
    if display_name.is_empty() {
        return Ok(());
    }
    let db = &*databases.org(db_name).await?;
    db.query(
        "UPDATE org_users SET display_name = $name, date_updated = time::now() \
         WHERE core_user_id = $user AND deleted_at = NONE;",
    )
    .bind(("name", display_name.to_string()))
    .bind(("user", user_id.to_string()))
    .await?
    .check()?;
    Ok(())
}

/// Create an account from an invite and assign it to the organization.
/// Refuses when the email already has an account, and does not change that password.
/// Returns the new account id.
pub async fn accept_account_invite(
    databases: &crate::databases::Databases,
    db_name: &str,
    email: &str,
    username: Option<&str>,
    display_name: Option<&str>,
    password: &str,
) -> Result<String, OrganizationError> {
    let email = email.trim();
    if !email.contains('@') || email.chars().any(char::is_whitespace) {
        return Err(OrganizationError::MissingUserCredentials);
    }
    let length = password.chars().count();
    if !(8..=128).contains(&length) {
        return Err(OrganizationError::MissingUserCredentials);
    }
    if user_by_email(databases, email).await?.is_some() {
        return Err(OrganizationError::AccountAlreadyExists);
    }
    let base_name = username
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| username_from_email(email));
    if base_name.len() < 3 || base_name.chars().any(char::is_whitespace) {
        return Err(OrganizationError::MissingUserCredentials);
    }
    let db = &*databases.platform().await?;
    let users: Vec<CoreUser> = db.select("users").await?;
    for attempt in 0..20 {
        let candidate = if attempt == 0 {
            base_name.clone()
        } else {
            format!("{base_name}{attempt}")
        };
        if users
            .iter()
            .any(|user| user.username.as_deref() == Some(candidate.as_str()))
        {
            continue;
        }
        let user_id = match create_user(databases, &candidate, email, password).await {
            Ok(user_id) => user_id,
            Err(OrganizationError::UserExists(_)) => {
                return Err(OrganizationError::AccountAlreadyExists);
            }
            Err(error) => return Err(error),
        };
        mark_made_for(databases, db_name, &user_id).await?;
        assign_user(databases, &candidate, db_name).await?;
        if let Some(name) = display_name.map(str::trim).filter(|name| !name.is_empty()) {
            set_org_display_name(databases, db_name, &user_id, name).await?;
        }
        return Ok(user_id);
    }
    Err(OrganizationError::UserExists(base_name))
}

#[cfg(test)]
mod tests {
    use super::{slugify, username_from_email};

    #[test]
    fn slugifies_organization_names() {
        assert_eq!(slugify("Acme Corporation"), "acme_corporation");
    }

    #[test]
    fn collapses_punctuation_and_whitespace() {
        assert_eq!(slugify("Acme  Holdings, Ltd."), "acme_holdings_ltd");
    }

    #[test]
    fn username_from_email_local_part() {
        assert_eq!(username_from_email("Ann.O'Brien@acme.io"), "ann.o_brien");
    }
}
