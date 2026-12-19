//! Roles: what an administrator gives people so that plugins know what they may do.
//!
//! A plugin declares the roles it offers in `plugin.toml` (`[[roles]]`). Installing the plugin
//! in an organization creates them there as `<plugin>.<name>` (`hr.hr_manager`), and an
//! administrator gives them to people (`aether --grant-role hr.hr_manager --username ann
//! --org acme`). When a person calls a plugin, `context::get` tells it their roles, and the
//! plugin refuses what the role does not allow. The kernel's own roles are `org_admin` (every
//! plugin role; held by the owner and appointed admins) and `user_manager` (member and role
//! management without full admin). Ownership is separate (`organizations.owner_user_id`).
//!
//! Roles are plain data (`roles`, `org_user_roles` in the organization's database), so they
//! can be listed, given and taken away at any time, and a call sees the change at once.

use serde::Deserialize;
use serde_json::Value;
use crate::databases::Databases;
use surrealdb::{Surreal, engine::any::Any as Client, types::SurrealValue};
use thiserror::Error;

/// The role of an organization's administrators. It counts as every plugin role.
pub const ORG_ADMIN: &str = "org_admin";

/// Can list and manage members and roles in the organization (not a full admin).
pub const USER_MANAGER: &str = "user_manager";

/// Written on a page or app as `roles="member"`: any signed-in member opens it, with no role. For
/// pages meant for customers, who are members of the organization without a role.
pub const MEMBER: &str = "member";

/// A role for people outside the staff, such as a customer's `company.portal`: its name ends in `.portal`.
pub fn is_external(role: &str) -> bool {
    role.rsplit_once('.').is_some_and(|(_, last)| last == "portal")
}

/// Prefix for organization-defined roles (`custom.shift_lead`).
pub const CUSTOM_PREFIX: &str = "custom.";

#[derive(Debug, Error)]
pub enum RoleError {
    #[error("database error: {0}")]
    Db(#[from] surrealdb::Error),
    #[error("there is no user `{0}`")]
    UnknownUser(String),
    #[error("`{0}` is not a member of organization `{1}`: assign them first")]
    NotAMember(String, String),
    #[error("there is no role `{role}` here; the roles are: {known}")]
    UnknownRole { role: String, known: String },
    #[error("role name `{0}`: use 1 to 64 lower-case letters, digits or `_`")]
    InvalidSlug(String),
    #[error("a role named `{0}` already exists")]
    AlreadyExists(String),
    #[error("only custom roles (`custom.…`) can be created, edited or deleted this way")]
    NotCustom,
    #[error("system and plugin roles cannot be changed here")]
    SystemRole,
    #[error("enter a label for the role")]
    EmptyLabel,
    #[error("`{0}` is not a permission the kernel knows")]
    UnknownPermission(String),
    #[error("`{0}` is not a model name (write `<plugin>.<model>`)")]
    UnknownModel(String),
    #[error("`{0}` is not an operation (use read, create, write or delete)")]
    UnknownOperation(String),
    #[error("a role can be given for one scope as `<plugin>.<scope>:<key>`, not `{0}`")]
    BadScope(String),
}

#[derive(Debug, Deserialize)]
struct Declared {
    name: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    granted_with: Vec<String>,
}

/// Create (or refresh) the roles a plugin offers in the organization `db` is on. Roles the
/// plugin no longer declares are left alone, so nobody loses a role in an upgrade.
pub async fn sync_roles(
    db: &Surreal<Client>,
    plugin: &str,
    roles: Option<&[Value]>,
) -> Result<(), surrealdb::Error> {
    for value in roles.unwrap_or_default() {
        let Ok(role) = serde_json::from_value::<Declared>(value.clone()) else {
            continue;
        };
        let name = format!("{plugin}.{}", role.name);
        let label = role.label.unwrap_or_else(|| role.name.clone());
        db.query(
            "UPSERT roles SET name = $name, label = $label, description = $description, is_system = true, \
             granted_with = $with WHERE name = $name;",
        )
        .bind(("name", name))
        .bind(("label", label))
        .bind(("description", role.description))
        .bind(("with", role.granted_with))
        .await?
        .check()?;
    }
    Ok(())
}

/// Make sure the kernel's administrator role exists in the organization `db` is on.
pub async fn ensure_org_admin(db: &Surreal<Client>) -> Result<(), surrealdb::Error> {
    db.query("UPSERT roles SET name = $name, label = 'Administrator', description = 'Manages the organization and holds every role', is_system = true WHERE name = $name;")
        .bind(("name", ORG_ADMIN))
        .await?
        .check()?;
    Ok(())
}

/// Make sure the user-manager role exists in the organization `db` is on.
pub async fn ensure_user_manager(db: &Surreal<Client>) -> Result<(), surrealdb::Error> {
    db.query("UPSERT roles SET name = $name, label = 'User manager', description = 'Lists and manages members and roles in this organization', is_system = true WHERE name = $name;")
        .bind(("name", USER_MANAGER))
        .await?
        .check()?;
    Ok(())
}

/// Kernel system roles that every organization should have. Writes only the ones that are
/// missing: this runs on read paths (`/api/auth/me`), and every write to `roles` empties the
/// organization's role caches.
pub async fn ensure_system_roles(db: &Surreal<Client>) -> Result<(), surrealdb::Error> {
    let mut response = db
        .query("SELECT VALUE name FROM roles WHERE name IN $names AND is_system = true;")
        .bind(("names", vec![ORG_ADMIN.to_string(), USER_MANAGER.to_string()]))
        .await?
        .check()?;
    let present: Vec<String> = response.take(0)?;
    if !present.iter().any(|name| name == ORG_ADMIN) {
        ensure_org_admin(db).await?;
    }
    if !present.iter().any(|name| name == USER_MANAGER) {
        ensure_user_manager(db).await?;
    }
    Ok(())
}

/// Give the person `core_user_id` (`users:abc`) a role, in the organization `db` is on. Giving a
/// role twice is harmless.
pub async fn grant_by_id(
    db: &Surreal<Client>,
    core_user_id: &str,
    role: &str,
) -> Result<(), RoleError> {
    grant_in(db, core_user_id, role, "").await
}

async fn grant_in(
    db: &Surreal<Client>,
    core_user_id: &str,
    role: &str,
    scope: &str,
) -> Result<(), RoleError> {
    if role == ORG_ADMIN || role == USER_MANAGER {
        if !scope.is_empty() {
            return Err(RoleError::BadScope(format!("`{role}` is an organization-wide role")));
        }
    }
    if role == ORG_ADMIN {
        ensure_org_admin(db).await?;
    } else if role == USER_MANAGER {
        ensure_user_manager(db).await?;
    }
    let mut response = db
        .query(
            "SELECT VALUE id FROM roles WHERE name = $role LIMIT 1; \
             SELECT VALUE id FROM org_users WHERE core_user_id = $user AND deleted_at = NONE LIMIT 1;",
        )
        .bind(("role", role.to_string()))
        .bind(("user", core_user_id.to_string()))
        .await?
        .check()?;
    let role_ids: Vec<surrealdb::types::RecordId> = response.take(0)?;
    let user_ids: Vec<surrealdb::types::RecordId> = response.take(1)?;
    let Some(role_id) = role_ids.into_iter().next() else {
        return Err(RoleError::UnknownRole {
            role: role.to_string(),
            known: known_roles(db).await?,
        });
    };
    let Some(user_id) = user_ids.into_iter().next() else {
        return Err(RoleError::NotAMember(
            core_user_id.to_string(),
            "this organization".into(),
        ));
    };
    db.query(
        "UPSERT org_user_roles SET org_user = $user, role = $role, scope = $scope, deleted_at = NONE, deleted_by = NONE \
         WHERE org_user = $user AND role = $role AND scope = $scope;",
    )
        .bind(("user", user_id))
        .bind(("role", role_id))
        .bind(("scope", scope.to_string()))
        .await?
        .check()?;
    Ok(())
}

/// Give the person a role in one scope only (`<plugin>.<scope>:<key>`, for example `company.company:abc`): it counts
/// while that scope is the one they work in, and never as an organization-wide right.
pub async fn grant_scoped(db: &Surreal<Client>, core_user_id: &str, role: &str, scope: &str) -> Result<(), RoleError> {
    check_scope(scope)?;
    grant_in(db, core_user_id, role, scope).await
}

/// Take a role given for one scope away again.
pub async fn revoke_scoped(db: &Surreal<Client>, core_user_id: &str, role: &str, scope: &str) -> Result<(), RoleError> {
    check_scope(scope)?;
    revoke_in(db, core_user_id, role, scope).await
}

/// `<plugin>.<scope>:<key>`: the scope the provider plugin names and the key within it.
pub fn split_scope(scope: &str) -> Option<(&str, &str)> {
    let (spec, key) = scope.split_once(':')?;
    let (plugin, name) = spec.split_once('.')?;
    let plain = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    (plain(plugin) && plain(name) && !key.is_empty() && key.len() <= 128 && !key.chars().any(char::is_whitespace)).then_some((spec, key))
}

fn check_scope(scope: &str) -> Result<(), RoleError> {
    split_scope(scope).map(|_| ()).ok_or_else(|| RoleError::BadScope(scope.to_string()))
}

/// A person's grants limited to a scope, as `(role, scope)`, served from the warm set when present.
pub async fn scoped_grants_cached(
    cache: &crate::cache::Cache,
    org: &str,
    db: &Surreal<Client>,
    core_user_id: &str,
) -> Result<Vec<(String, String)>, surrealdb::Error> {
    let key = format!("{org}#scoped");
    let pack = |rows: &[(String, String)]| rows.iter().map(|(role, scope)| format!("{role}\t{scope}")).collect::<Vec<_>>();
    if let Ok(Some(rows)) = cache.warm_get_roles(&key, core_user_id) {
        return Ok(rows.iter().filter_map(|row| row.split_once('\t')).map(|(r, s)| (r.to_string(), s.to_string())).collect());
    }
    let rows = scoped_grants(db, core_user_id).await?;
    let _ = cache.warm_set_roles(&key, core_user_id, &pack(&rows));
    Ok(rows)
}

/// Forget a person's cached scoped grants (after one was given or taken away).
pub fn forget_scoped(cache: &crate::cache::Cache, org: &str, core_user_id: &str) {
    let _ = cache.warm_invalidate_roles(&format!("{org}#scoped"), core_user_id);
}

/// A person's grants limited to a scope, as `(role, scope)`.
pub async fn scoped_grants(db: &Surreal<Client>, core_user_id: &str) -> Result<Vec<(String, String)>, surrealdb::Error> {
    #[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
    struct Row {
        role: String,
        scope: String,
    }
    let mut response = db
        .query(
            "SELECT role.name AS role, scope FROM org_user_roles \
             WHERE org_user.core_user_id = $user AND deleted_at = NONE AND org_user.deleted_at = NONE AND scope != '';",
        )
        .bind(("user", core_user_id.to_string()))
        .await?
        .check()?;
    let rows: Vec<Row> = response.take(0)?;
    let mut grants: Vec<(String, String)> = rows.into_iter().map(|row| (row.role, row.scope)).collect();
    // A role given for one scope brings the roles that come with it, for that scope.
    for (role, scope) in grants.clone() {
        for with in granted_with(db, std::slice::from_ref(&role)).await? {
            if !grants.iter().any(|(r, s)| r == &with && s == &scope) {
                grants.push((with, scope.clone()));
            }
        }
    }
    Ok(grants)
}

/// Take a role away (soft-delete). Taking a role the person does not have is harmless.
pub async fn revoke_by_id(
    db: &Surreal<Client>,
    core_user_id: &str,
    role: &str,
) -> Result<(), RoleError> {
    revoke_in(db, core_user_id, role, "").await
}

async fn revoke_in(
    db: &Surreal<Client>,
    core_user_id: &str,
    role: &str,
    scope: &str,
) -> Result<(), RoleError> {
    db.query(
        "LET $r = (SELECT VALUE id FROM roles WHERE name = $role LIMIT 1)[0]; \
         LET $u = (SELECT VALUE id FROM org_users WHERE core_user_id = $user AND deleted_at = NONE LIMIT 1)[0]; \
         UPDATE org_user_roles SET deleted_at = time::now() \
         WHERE role = $r AND org_user = $u AND scope = $scope AND deleted_at = NONE;",
    )
    .bind(("role", role.to_string()))
    .bind(("user", core_user_id.to_string()))
    .bind(("scope", scope.to_string()))
    .await?
    .check()?;
    Ok(())
}

async fn known_roles(db: &Surreal<Client>) -> Result<String, surrealdb::Error> {
    let mut response = db
        .query("SELECT VALUE name FROM roles ORDER BY name;")
        .await?
        .check()?;
    let names: Vec<String> = response.take(0)?;
    Ok(if names.is_empty() {
        "none yet: install a plugin that offers some".into()
    } else {
        names.join(", ")
    })
}

/// Qualify a role written on a page or `[app]`: short names become `<plugin>.<name>`.
/// Already-qualified names (`hr.hr_user`) and kernel roles stay as written.
pub fn qualify_role(plugin: &str, role: &str) -> String {
    let role = role.trim();
    if role.is_empty() {
        return String::new();
    }
    if role.contains('.') || role == ORG_ADMIN || role == USER_MANAGER || role == MEMBER {
        role.to_string()
    } else {
        format!("{plugin}.{role}")
    }
}

/// Parse a comma-separated `roles` attribute into trimmed non-empty names.
pub fn parse_roles_list(raw: &str) -> Vec<String> {
    raw.split([',', ' '])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// Like [`allows`], but a page or app that names no roles is not open to every member.
///
/// It then needs at least one role of its own plugin (a role named `<plugin>.…`, as offered by the
/// plugin's `[[roles]]`). A plugin that offers no roles (shared master data such as parties or
/// units) has nothing of its own to gate on, so it is open to anyone holding at least one role;
/// a member with no roles at all sees nothing.
/// `org_roles` is every role defined in the organization.
pub fn allows_in_plugin(
    user_roles: &[String],
    required: &[String],
    plugin: &str,
    org_roles: &[String],
) -> bool {
    if !required.is_empty() {
        return allows(user_roles, required);
    }
    // Someone who holds only external roles (a customer) opens what names a role or `member`, and nothing by default.
    if !user_roles.is_empty() && user_roles.iter().all(|role| is_external(role)) {
        return false;
    }
    let prefix = format!("{plugin}.");
    let offered: Vec<&String> = org_roles.iter().filter(|r| r.starts_with(&prefix)).collect();
    if offered.is_empty() {
        return !user_roles.is_empty();
    }
    // `org_admin` manages the organization, not plugin data: it needs the plugin's roles too.
    user_roles.iter().any(|role| offered.contains(&role))
}

/// The names of every role defined in the organization `db` is on.
pub async fn all_names(db: &Surreal<Client>) -> Result<Vec<String>, surrealdb::Error> {
    let mut response = db.query("SELECT VALUE name FROM roles;").await?.check()?;
    let names: Vec<String> = response.take(0)?;
    Ok(names)
}

/// True when the page/app has no required roles or the caller holds at least one of them
/// (`org_admin` included: it is not a stand-in for plugin roles).
pub fn allows(user_roles: &[String], required: &[String]) -> bool {
    if required.is_empty() {
        return true;
    }
    if required.iter().any(|need| need == MEMBER) {
        return true;
    }
    required
        .iter()
        .any(|need| user_roles.iter().any(|have| have == need))
}

#[cfg(test)]
mod external_role_tests {
    use super::*;

    #[test]
    fn a_customer_sees_only_what_names_a_role_of_theirs_or_member() {
        let customer = vec!["company.portal".to_string()];
        let staff = vec!["hr.manager".to_string()];
        let none: Vec<String> = Vec::new();
        // A page with no roles in a plugin with no roles: open to staff, not to a customer.
        assert!(allows_in_plugin(&staff, &none, "calendar", &[]));
        assert!(!allows_in_plugin(&customer, &none, "calendar", &[]));
        // Not even the plugin that gave them the role, unless the page names it.
        assert!(!allows_in_plugin(&customer, &none, "company", &["company.portal".into()]));
        assert!(allows_in_plugin(&customer, &["company.portal".to_string()], "company", &[]));
        // Pages written for customers keep working.
        assert!(allows_in_plugin(&customer, &[MEMBER.to_string()], "helpdesk_portal", &[]));
        // A person with a portal role and a staff role is staff.
        let both = vec!["company.portal".to_string(), "hr.manager".to_string()];
        assert!(allows_in_plugin(&both, &none, "calendar", &[]));
        assert!(is_external("company.portal") && !is_external("custom.portal_admin") && !is_external("portal"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn system_roles_hold_their_permissions_by_definition() {
        assert_eq!(builtin_permissions(ORG_ADMIN).len(), permission::CATALOG.len());
        assert!(builtin_permissions(USER_MANAGER).contains(&permission::ROLES_MANAGE));
        assert!(!builtin_permissions(USER_MANAGER).contains(&permission::ORG_SETTINGS));
        assert!(builtin_permissions("custom.shift_lead").is_empty());
        assert!(builtin_permissions("hr.hr_manager").is_empty());
    }

    #[test]
    fn permission_keys_map_to_record_ids() {
        assert_eq!(permission::record_key("roles.manage"), "roles_manage");
        assert!(permission::is_known("members.manage"));
        assert!(!permission::is_known("members.delete"));
    }

    use super::*;

    #[test]
    fn qualifies_short_role_names() {
        assert_eq!(qualify_role("hr", "hr_user"), "hr.hr_user");
        assert_eq!(qualify_role("hr", "hr.hr_manager"), "hr.hr_manager");
        assert_eq!(qualify_role("hr", ORG_ADMIN), ORG_ADMIN);
    }

    #[test]
    fn unroled_page_needs_a_role_of_its_plugin() {
        let org = vec!["erp_inventory.stock_reader".to_string(), "hr.hr_user".to_string()];
        let none: Vec<String> = vec![];
        // The plugin offers roles and the user has none of them: hidden.
        assert!(!allows_in_plugin(&none, &[], "erp_inventory", &org));
        assert!(!allows_in_plugin(&["hr.hr_user".to_string()], &[], "erp_inventory", &org));
        // Holding one of the plugin's roles opens it.
        assert!(allows_in_plugin(&["erp_inventory.stock_reader".to_string()], &[], "erp_inventory", &org));
        // org_admin does not stand in for a plugin's roles.
        assert!(!allows_in_plugin(&[ORG_ADMIN.to_string()], &[], "erp_inventory", &org));
        // A plugin with no roles of its own is open to anyone who holds some role, but not to a member with none.
        assert!(allows_in_plugin(&["hr.hr_user".to_string()], &[], "party", &org));
        assert!(!allows_in_plugin(&none, &[], "party", &org));
        // Declared roles still decide, as before.
        assert!(!allows_in_plugin(&none, &["hr.hr_user".to_string()], "hr", &org));
        // `roles="member"` is open to a member who holds no role at all.
        assert_eq!(qualify_role("helpdesk_portal", "member"), MEMBER);
        assert!(allows_in_plugin(&none, &[MEMBER.to_string()], "helpdesk", &org));
    }

    #[test]
    fn allows_empty_required_or_matching_role() {
        assert!(allows(&[], &[]));
        assert!(allows(&["hr.hr_user".into()], &[]));
        assert!(allows(&["hr.hr_user".into()], &["hr.hr_user".into()]));
        assert!(!allows(&[ORG_ADMIN.into()], &["hr.hr_user".into()]), "org_admin needs the plugin's role");
        assert!(!allows(
            &["hr.hr_user".into()],
            &["hr_leave.leave_admin".into()]
        ));
    }

    #[test]
    fn custom_role_names() {
        assert_eq!(custom_role_name("shift_lead").unwrap(), "custom.shift_lead");
        assert_eq!(
            custom_role_name("custom.shift_lead").unwrap(),
            "custom.shift_lead"
        );
        assert!(custom_role_name("Shift Lead").is_err());
        assert!(custom_role_name("hr.manager").is_err());
        assert!(is_custom_role("custom.shift_lead"));
        assert!(!is_custom_role("hr.hr_manager"));
        assert!(!is_custom_role("custom."));
    }
}

/// The names of the roles the person `core_user_id` holds in the organization `db` is on.
pub async fn roles_of(
    db: &Surreal<Client>,
    core_user_id: &str,
) -> Result<Vec<String>, surrealdb::Error> {
    roles_of_uncached(db, core_user_id).await
}

async fn roles_of_uncached(
    db: &Surreal<Client>,
    core_user_id: &str,
) -> Result<Vec<String>, surrealdb::Error> {
    let mut response = db
        .query(
            "SELECT VALUE role.name FROM org_user_roles \
             WHERE org_user.core_user_id = $user AND deleted_at = NONE \
               AND org_user.deleted_at = NONE AND scope = '';",
        )
        .bind(("user", core_user_id.to_string()))
        .await?
        .check()?;
    let mut names: Vec<String> = response.take(0)?;
    names.extend(granted_with(db, &names).await?);
    names.sort();
    names.dedup();
    Ok(names)
}

/// The roles that come with `held` (a role's `granted_with`). One step: a role that comes with another is not
/// followed further.
async fn granted_with(db: &Surreal<Client>, held: &[String]) -> Result<Vec<String>, surrealdb::Error> {
    if held.is_empty() {
        return Ok(Vec::new());
    }
    let mut response = db
        .query("SELECT VALUE name FROM roles WHERE granted_with CONTAINSANY $held;")
        .bind(("held", held.to_vec()))
        .await?
        .check()?;
    response.take(0)
}

/// Like [`roles_of`], but serves from Mantle warm-set when present.
pub async fn roles_of_cached(
    cache: &crate::cache::Cache,
    org: &str,
    db: &Surreal<Client>,
    core_user_id: &str,
) -> Result<Vec<String>, surrealdb::Error> {
    if let Ok(Some(roles)) = cache.warm_get_roles(org, core_user_id) {
        return Ok(roles);
    }
    let roles = roles_of_uncached(db, core_user_id).await?;
    let _ = cache.warm_set_roles(org, core_user_id, &roles);
    Ok(roles)
}

/// The kernel's own permissions: what a role may do to the organization itself, as opposed to the
/// record rights plugins give it. A role holds a set of them, kept in `role_permissions`. The system roles
/// also hold some by definition (see [`builtin_permissions`]); those cannot be taken away.
pub mod permission {
    /// List, invite, edit and deactivate members.
    pub const MEMBERS_MANAGE: &str = "members.manage";
    /// Create, edit and delete custom roles, set what they may do and give or take roles away.
    pub const ROLES_MANAGE: &str = "roles.manage";
    /// Change the organization's settings.
    pub const ORG_SETTINGS: &str = "org.settings";
    /// Change how the interface looks and is laid out for the organization (theme edits, shared
    /// views, overlays). See docs/architecture/customization.md.
    pub const UI_CUSTOMIZE: &str = "ui.customize";

    /// Write, enable and disable save hooks: scripts that run when the organization's records are
    /// saved. Needs `ui.customize` as well. See docs/architecture/customization.md, "Hooks".
    pub const HOOK_MANAGE: &str = "hook.manage";

    /// Every kernel permission with its label and what it lets a person do.
    pub const CATALOG: &[(&str, &str, &str)] = &[
        (MEMBERS_MANAGE, "Manage members", "List, invite, edit and deactivate the organization's members."),
        (ROLES_MANAGE, "Manage roles", "Create, edit and delete custom roles, choose what they may do, and give or take roles away from members."),
        (ORG_SETTINGS, "Manage organization settings", "Change the organization's settings."),
        (UI_CUSTOMIZE, "Customize the interface", "Adjust the organization's theme colours, type and spacing, and publish or revert those changes."),
        (HOOK_MANAGE, "Manage save hooks", "Write, review, enable and disable the scripts that run when the organization's records are saved."),
    ];

    pub fn is_known(key: &str) -> bool {
        CATALOG.iter().any(|(known, _, _)| *known == key)
    }

    /// The record id of a permission in the `permissions` table (`members.manage` → `members_manage`).
    pub fn record_key(key: &str) -> String {
        key.replace('.', "_")
    }
}

/// The permissions a role has by definition: `org_admin` holds all of them, `user_manager` the member
/// and role ones. Any other role holds only what an administrator gave it.
pub fn builtin_permissions(role: &str) -> &'static [&'static str] {
    match role {
        ORG_ADMIN => &[
            permission::MEMBERS_MANAGE,
            permission::ROLES_MANAGE,
            permission::ORG_SETTINGS,
            permission::UI_CUSTOMIZE,
            permission::HOOK_MANAGE,
        ],
        USER_MANAGER => &[permission::MEMBERS_MANAGE, permission::ROLES_MANAGE],
        _ => &[],
    }
}

/// What the roles in `roles` allow, from the built-in definitions and from `role_permissions`.
pub async fn permissions_of(
    db: &Surreal<Client>,
    roles: &[String],
) -> Result<Vec<String>, surrealdb::Error> {
    let mut keys: Vec<String> = roles
        .iter()
        .flat_map(|role| builtin_permissions(role).iter().map(|key| key.to_string()))
        .collect();
    let others: Vec<String> = roles
        .iter()
        .filter(|role| builtin_permissions(role).len() < permission::CATALOG.len())
        .cloned()
        .collect();
    if !others.is_empty() {
        let mut response = db
            .query("SELECT VALUE permission.s_key FROM role_permissions WHERE role.name IN $roles;")
            .bind(("roles", others))
            .await?
            .check()?;
        let granted: Vec<String> = response.take(0)?;
        keys.extend(granted.into_iter().filter(|key| permission::is_known(key)));
    }
    keys.sort();
    keys.dedup();
    Ok(keys)
}

/// The permissions an administrator gave one role (not counting what a system role holds by definition).
pub async fn granted_permissions(
    db: &Surreal<Client>,
    role: &str,
) -> Result<Vec<String>, surrealdb::Error> {
    let mut response = db
        .query("SELECT VALUE permission.s_key FROM role_permissions WHERE role.name = $role;")
        .bind(("role", role.to_string()))
        .await?
        .check()?;
    let granted: Vec<String> = response.take(0)?;
    Ok(granted.into_iter().filter(|key| permission::is_known(key)).collect())
}

/// Make `keys` exactly the permissions of the custom role `role`. Unknown keys are refused.
pub async fn set_role_permissions(
    db: &Surreal<Client>,
    role: &str,
    keys: &[String],
) -> Result<(), RoleError> {
    let name = role.trim();
    if !is_custom_role(name) {
        return Err(RoleError::NotCustom);
    }
    if let Some(unknown) = keys.iter().find(|key| !permission::is_known(key)) {
        return Err(RoleError::UnknownPermission(unknown.clone()));
    }
    let mut response = db
        .query("SELECT VALUE id FROM roles WHERE name = $name AND is_system = false LIMIT 1;")
        .bind(("name", name.to_string()))
        .await?
        .check()?;
    let ids: Vec<surrealdb::types::RecordId> = response.take(0)?;
    let Some(role_id) = ids.into_iter().next() else {
        return Err(RoleError::UnknownRole {
            role: name.to_string(),
            known: known_roles(db).await?,
        });
    };
    for (key, label, description) in permission::CATALOG {
        db.query(
            "UPSERT type::record('permissions', $id) SET s_key = $key, label = $label, description = $description;",
        )
        .bind(("id", permission::record_key(key)))
        .bind(("key", key.to_string()))
        .bind(("label", label.to_string()))
        .bind(("description", description.to_string()))
        .await?
        .check()?;
    }
    db.query("DELETE role_permissions WHERE role = $role;")
        .bind(("role", role_id.clone()))
        .await?
        .check()?;
    for key in keys {
        db.query(
            "CREATE role_permissions SET role = $role, permission = type::record('permissions', $id);",
        )
        .bind(("role", role_id.clone()))
        .bind(("id", permission::record_key(key)))
        .await?
        .check()?;
    }
    Ok(())
}

/// Record access an administrator gave a custom role on one model, on top of what the plugin's rules grant.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize, SurrealValue)]
pub struct RoleGrant {
    pub role: String,
    /// `<plugin>.<model>`, as the plugin's rule file names the model.
    pub model: String,
    /// Any of `read`, `create`, `write`, `delete`.
    pub operations: Vec<String>,
}

const GRANT_OPERATIONS: [&str; 4] = ["read", "create", "write", "delete"];

/// The grants of the custom roles in `roles` (system and plugin roles carry none).
pub async fn grants_for_roles(
    db: &Surreal<Client>,
    roles: &[String],
) -> Result<Vec<RoleGrant>, surrealdb::Error> {
    let custom: Vec<String> = roles.iter().filter(|role| is_custom_role(role)).cloned().collect();
    if custom.is_empty() {
        return Ok(Vec::new());
    }
    let mut response = db
        .query("SELECT role, model, operations FROM role_grants WHERE role IN $roles;")
        .bind(("roles", custom))
        .await?
        .check()?;
    response.take(0)
}

/// Make `grants` exactly the record access of the custom role `role`. A model with no operations is dropped.
pub async fn set_role_grants(
    db: &Surreal<Client>,
    role: &str,
    grants: &[(String, Vec<String>)],
) -> Result<(), RoleError> {
    let name = role.trim();
    if !is_custom_role(name) {
        return Err(RoleError::NotCustom);
    }
    for (model, operations) in grants {
        let valid_model = model.split_once('.').is_some_and(|(plugin, model)| {
            !plugin.is_empty() && !model.is_empty() && !model.contains('.')
        });
        if !valid_model {
            return Err(RoleError::UnknownModel(model.clone()));
        }
        if let Some(op) = operations.iter().find(|op| !GRANT_OPERATIONS.contains(&op.as_str())) {
            return Err(RoleError::UnknownOperation(op.clone()));
        }
    }
    let mut response = db
        .query("SELECT VALUE id FROM roles WHERE name = $name AND is_system = false LIMIT 1;")
        .bind(("name", name.to_string()))
        .await?
        .check()?;
    let ids: Vec<surrealdb::types::RecordId> = response.take(0)?;
    if ids.is_empty() {
        return Err(RoleError::UnknownRole {
            role: name.to_string(),
            known: known_roles(db).await?,
        });
    }
    db.query("DELETE role_grants WHERE role = $role;")
        .bind(("role", name.to_string()))
        .await?
        .check()?;
    for (model, operations) in grants {
        let mut operations: Vec<String> = operations.clone();
        operations.sort();
        operations.dedup();
        if operations.is_empty() {
            continue;
        }
        db.query("CREATE role_grants SET role = $role, model = $model, operations = $operations;")
            .bind(("role", name.to_string()))
            .bind(("model", model.clone()))
            .bind(("operations", operations))
            .await?
            .check()?;
    }
    Ok(())
}

/// Someone who holds a role.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RoleHolder {
    pub user_id: String,
    pub display_name: String,
}

/// Someone who holds a role for one scope only (`<plugin>.<scope>:<key>`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ScopedHolder {
    pub user_id: String,
    pub display_name: String,
    pub scope: String,
}

/// A role with the people who hold it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RoleSummary {
    pub name: String,
    pub label: String,
    pub description: Option<String>,
    pub is_system: bool,
    /// Who holds it everywhere in the organization.
    pub holders: Vec<RoleHolder>,
    /// Who holds it for one scope only (one company).
    pub scoped_holders: Vec<ScopedHolder>,
    /// The roles it comes with (`granted_with`): whoever holds one of them holds this one too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_with: Vec<String>,
}

/// True when `name` is an organization-defined custom role.
pub fn is_custom_role(name: &str) -> bool {
    name.starts_with(CUSTOM_PREFIX) && name.len() > CUSTOM_PREFIX.len()
}

/// Normalize a slug or full name into `custom.<slug>`.
pub fn custom_role_name(slug_or_name: &str) -> Result<String, RoleError> {
    let raw = slug_or_name.trim();
    let slug = raw.strip_prefix(CUSTOM_PREFIX).unwrap_or(raw).trim();
    if slug.is_empty()
        || slug.len() > 64
        || !slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(RoleError::InvalidSlug(slug_or_name.to_string()));
    }
    Ok(format!("{CUSTOM_PREFIX}{slug}"))
}

/// Create an organization-defined role (`custom.<slug>`).
pub async fn create_custom(
    db: &Surreal<Client>,
    slug: &str,
    label: &str,
    description: Option<&str>,
) -> Result<RoleSummary, RoleError> {
    let name = custom_role_name(slug)?;
    let label = label.trim();
    if label.is_empty() {
        return Err(RoleError::EmptyLabel);
    }
    let mut response = db
        .query("SELECT VALUE name FROM roles WHERE name = $name LIMIT 1;")
        .bind(("name", name.clone()))
        .await?
        .check()?;
    let existing: Vec<String> = response.take(0)?;
    if existing.into_iter().next().is_some() {
        return Err(RoleError::AlreadyExists(name));
    }
    let description = description
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    db.query(
        "CREATE roles SET name = $name, label = $label, description = $description, is_system = false;",
    )
    .bind(("name", name.clone()))
    .bind(("label", label.to_string()))
    .bind(("description", description.clone()))
    .await?
    .check()?;
    Ok(RoleSummary {
        name,
        label: label.to_string(),
        description,
        is_system: false,
        holders: Vec::new(),
        scoped_holders: Vec::new(),
        granted_with: Vec::new(),
    })
}

/// Update label/description of a custom role.
pub async fn update_custom(
    db: &Surreal<Client>,
    role: &str,
    label: Option<&str>,
    description: Option<Option<&str>>,
) -> Result<(), RoleError> {
    let name = role.trim();
    if !is_custom_role(name) {
        return Err(RoleError::NotCustom);
    }
    let mut response = db
        .query("SELECT name, is_system FROM roles WHERE name = $name LIMIT 1;")
        .bind(("name", name.to_string()))
        .await?
        .check()?;
    #[derive(Deserialize)]
    struct Row {
        is_system: Option<bool>,
    }
    let rows: Vec<serde_json::Value> = response.take(0)?;
    let Some(row) = rows
        .into_iter()
        .next()
        .and_then(|v| serde_json::from_value::<Row>(v).ok())
    else {
        return Err(RoleError::UnknownRole {
            role: name.to_string(),
            known: known_roles(db).await?,
        });
    };
    if row.is_system.unwrap_or(false) {
        return Err(RoleError::SystemRole);
    }
    if let Some(label) = label {
        let label = label.trim();
        if label.is_empty() {
            return Err(RoleError::EmptyLabel);
        }
        db.query("UPDATE roles SET label = $label WHERE name = $name;")
            .bind(("name", name.to_string()))
            .bind(("label", label.to_string()))
            .await?
            .check()?;
    }
    if let Some(description) = description {
        let description = description
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        db.query("UPDATE roles SET description = $description WHERE name = $name;")
            .bind(("name", name.to_string()))
            .bind(("description", description))
            .await?
            .check()?;
    }
    Ok(())
}

/// Soft-revoke every holder, then delete a custom role row.
pub async fn delete_custom(db: &Surreal<Client>, role: &str) -> Result<(), RoleError> {
    let name = role.trim();
    if !is_custom_role(name) {
        return Err(RoleError::NotCustom);
    }
    let mut response = db
        .query("SELECT VALUE id FROM roles WHERE name = $name AND is_system = false LIMIT 1;")
        .bind(("name", name.to_string()))
        .await?
        .check()?;
    let ids: Vec<surrealdb::types::RecordId> = response.take(0)?;
    let Some(role_id) = ids.into_iter().next() else {
        // Either missing or is_system — distinguish.
        let mut check = db
            .query("SELECT VALUE is_system FROM roles WHERE name = $name LIMIT 1;")
            .bind(("name", name.to_string()))
            .await?
            .check()?;
        let flags: Vec<bool> = check.take(0)?;
        return match flags.into_iter().next() {
            Some(true) => Err(RoleError::SystemRole),
            Some(false) => Err(RoleError::UnknownRole {
                role: name.to_string(),
                known: known_roles(db).await?,
            }),
            None => Err(RoleError::UnknownRole {
                role: name.to_string(),
                known: known_roles(db).await?,
            }),
        };
    };
    db.query(
        "UPDATE org_user_roles SET deleted_at = time::now() \
         WHERE role = $role AND deleted_at = NONE; \
         DELETE role_permissions WHERE role = $role; \
         DELETE role_grants WHERE role = $name; \
         DELETE $role;",
    )
    .bind(("role", role_id))
    .bind(("name", name.to_string()))
    .await?
    .check()?;
    Ok(())
}

/// Every role of the organization `db` is on, with who holds it.
pub async fn list(db: &Surreal<Client>) -> Result<Vec<RoleSummary>, surrealdb::Error> {
    ensure_system_roles(db).await?;
    #[derive(Deserialize)]
    struct Row {
        name: String,
        label: Option<String>,
        description: Option<String>,
        #[serde(default)]
        is_system: Option<bool>,
        #[serde(default)]
        granted_with: Option<Vec<String>>,
    }
    #[derive(Deserialize)]
    struct Held {
        role: String,
        user_id: Option<String>,
        who: Option<String>,
        #[serde(default)]
        scope: Option<String>,
    }
    let mut response = db
        .query(
            "SELECT name, label, description, is_system, granted_with FROM roles ORDER BY name; \
             SELECT role.name AS role, org_user.core_user_id AS user_id, \
                    org_user.display_name AS who, scope \
             FROM org_user_roles \
             WHERE deleted_at = NONE AND org_user.deleted_at = NONE;",
        )
        .await?
        .check()?;
    let roles: Vec<serde_json::Value> = response.take(0)?;
    let held: Vec<serde_json::Value> = response.take(1)?;
    let held: Vec<Held> = held
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect();
    Ok(roles
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Row>(v).ok())
        .map(|row| {
            let is_system = row.is_system.unwrap_or_else(|| {
                row.name == ORG_ADMIN
                    || row.name == USER_MANAGER
                    || (row.name.contains('.') && !is_custom_role(&row.name))
            });
            RoleSummary {
                scoped_holders: held
                    .iter()
                    .filter(|h| h.role == row.name && h.scope.as_deref().is_some_and(|scope| !scope.is_empty()))
                    .filter_map(|h| {
                        let user_id = h.user_id.clone()?;
                        Some(ScopedHolder {
                            display_name: h.who.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| user_id.clone()),
                            scope: h.scope.clone().unwrap_or_default(),
                            user_id,
                        })
                    })
                    .collect(),
                holders: held
                    .iter()
                    .filter(|h| h.role == row.name && h.scope.as_deref().unwrap_or_default().is_empty())
                    .filter_map(|h| {
                        let user_id = h.user_id.clone()?;
                        Some(RoleHolder {
                            display_name: h
                                .who
                                .clone()
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| user_id.clone()),
                            user_id,
                        })
                    })
                    .collect(),
                label: row.label.unwrap_or_else(|| row.name.clone()),
                description: row.description,
                is_system,
                granted_with: row.granted_with.unwrap_or_default(),
                name: row.name,
            }
        })
        .collect())
}

/// The id (`users:abc`) of the account called `login` (a username or an email), looked up in the
/// core database.
pub async fn core_user_id(databases: &Databases, login: &str) -> Result<String, RoleError> {
    let core = databases.platform().await?;
    let mut response = core
        .query("SELECT VALUE <string> id FROM users WHERE username = $login OR email = $login LIMIT 1;")
        .bind(("login", login.to_string()))
        .await?
        .check()?;
    let found: Vec<String> = response.take(0)?;
    found
        .into_iter()
        .next()
        .ok_or_else(|| RoleError::UnknownUser(login.to_string()))
}

/// Give the user `login` a role in the organization whose database is `organization`.
pub async fn grant(
    databases: &Databases,
    organization: &str,
    login: &str,
    role: &str,
) -> Result<(), RoleError> {
    let user = core_user_id(databases, login).await?;
    let db = databases.org(organization).await?;
    match grant_by_id(&db, &user, role).await {
        Err(RoleError::NotAMember(_, _)) => Err(RoleError::NotAMember(
            login.to_string(),
            organization.to_string(),
        )),
        other => other,
    }
}

/// Take a role away from the user `login`.
pub async fn revoke(
    databases: &Databases,
    organization: &str,
    login: &str,
    role: &str,
) -> Result<(), RoleError> {
    let user = core_user_id(databases, login).await?;
    let db = databases.org(organization).await?;
    revoke_by_id(&db, &user, role).await
}

/// The roles of the organization whose database is `organization`.
pub async fn list_in(
    databases: &Databases,
    organization: &str,
) -> Result<Vec<RoleSummary>, RoleError> {
    let db = databases.org(organization).await?;
    Ok(list(&db).await?)
}
