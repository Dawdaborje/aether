//! Organization membership commands plugins may call.
//!
//! `org::members` lists login accounts. `org::create_member` creates one with a generated
//! password, or adds an existing account. `org::invite` emails a link so a new person sets
//! their own password. Both write only the organization this call is already serving.
//! Plugins never choose a password and never mint `auth.*` links themselves.

use serde_json::{Value as JsonValue, json};
use surrealdb::types::SurrealValue;

use crate::magic_link::{self, CreateMagicLink, PURPOSE_ACCOUNT_INVITE};
use crate::member_mail::{self, MailResult};
use crate::messaging::Message;
use crate::org_admin::{self, OrganizationError};
use crate::scheduler::queue::{self, NewJob, QueueError};

use super::context::PluginHostContext;
use super::error::HostError;

#[derive(Debug, SurrealValue)]
struct MemberRow {
    core_user_id: String,
    display_name: Option<String>,
}

/// The role names whose holders `org::members` may list for `plugin`: the plugin's own role
/// (`hr_payroll.payroll_approver`) only; `org_admin` does not stand in for plugin roles. A plugin cannot ask about another plugin's roles or the kernel's, so the filter reveals
/// only who may do what the asking plugin itself guards.
fn holders_of(plugin: &str, role: &str) -> Result<Vec<String>, HostError> {
    let own = role
        .strip_prefix(plugin)
        .is_some_and(|rest| rest.starts_with('.') && rest.len() > 1);
    if !own {
        return Err(HostError::InvalidPayload(format!(
            "`role` must be one of this plugin's own roles (`{plugin}.<name>`), not `{role}`"
        )));
    }
    Ok(vec![role.to_string()])
}

/// The plugins installed and enabled here (`{ name, label, scope, dependencies }`), for a plugin that decides which
/// of them a scope has.
pub async fn plugins(ctx: &PluginHostContext) -> Result<JsonValue, HostError> {
    ctx.require_cap("org::plugins")?;
    let list = match &ctx.caller {
        Some(caller) => caller.installed().await,
        None => Vec::new(),
    };
    Ok(JsonValue::Array(list))
}

/// Give a person one of the calling plugin's own roles for one key of a scope the plugin provides (or take it away with
/// `"give": false`): `{ user, role: "<plugin>.<name>", scope: "<scope>", key, give? }`. The role then counts only while
/// the person works in that key. A plugin can touch only its own roles and its own scopes.
pub async fn scoped_role(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("org::scoped_role")?;
    let text = |name: &str| {
        payload
            .get(name)
            .and_then(JsonValue::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| HostError::InvalidPayload(format!("`{name}` is required")))
    };
    let (user, role, scope, key) = (text("user")?, text("role")?, text("scope")?, text("key")?);
    holders_of(&ctx.plugin_name, role)?;
    let spec = format!("{}.{scope}:{key}", ctx.plugin_name);
    let give = payload.get("give").and_then(JsonValue::as_bool).unwrap_or(true);
    let done = if give {
        crate::roles::grant_scoped(&ctx.db, user, role, &spec).await
    } else {
        crate::roles::revoke_scoped(&ctx.db, user, role, &spec).await
    };
    done.map_err(|error| HostError::Message(error.to_string()))?;
    if let Some(services) = ctx.services.as_ref() {
        crate::roles::forget_scoped(&services.cache, &ctx.database, user);
    }
    Ok(serde_json::json!({ "ok": true }))
}

/// Active members of the caller's organization. Each row is `{ id, display_name }` where `id`
/// is the account id (`users:…`) stored on an employee, plus `avatar_url` for a member who has
/// uploaded a profile photo. With `{ "role": "<plugin>.<name>" }` only the members who hold that
/// role of the calling plugin (or are organization admins) are listed.
pub async fn members(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("org::members")?;
    let holders = match payload.get("role").filter(|role| !role.is_null()) {
        Some(role) => {
            let role = role.as_str().ok_or_else(|| {
                HostError::InvalidPayload("`role` must be a role name".into())
            })?;
            Some(holders_of(&ctx.plugin_name, role)?)
        }
        None => None,
    };
    let query = match holders {
        Some(_) => {
            "SELECT core_user_id, display_name FROM org_users \
             WHERE is_active = true AND deleted_at = NONE \
             AND id IN (SELECT VALUE org_user FROM org_user_roles WHERE deleted_at = NONE AND scope = '' \
                        AND role IN (SELECT VALUE id FROM roles WHERE name IN $role_names)) \
             LIMIT 500;"
        }
        None => {
            "SELECT core_user_id, display_name FROM org_users \
             WHERE is_active = true AND deleted_at = NONE LIMIT 500;"
        }
    };
    let mut query = ctx.db.query(query);
    if let Some(names) = holders {
        query = query.bind(("role_names", names));
    }
    let mut response = query
        .await
        .map_err(HostError::Db)?
        .check()
        .map_err(HostError::Db)?;
    let rows: Vec<MemberRow> = response.take(0).map_err(HostError::Db)?;
    let rows: Vec<MemberRow> = rows
        .into_iter()
        .filter(|row| !row.core_user_id.trim().is_empty())
        .collect();
    let with_photo = members_with_photo(ctx, &rows).await;
    let data: Vec<JsonValue> = rows
        .into_iter()
        .map(|row| {
            let id = row.core_user_id;
            let display_name = row
                .display_name
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| id.clone());
            let mut member = json!({ "id": id, "display_name": display_name });
            if with_photo.contains(&id) {
                let key = id.strip_prefix("users:").unwrap_or(&id);
                member["avatar_url"] = json!(format!("/api/auth/users/{key}/avatar"));
            }
            member
        })
        .collect();
    Ok(json!({ "ok": true, "data": data }))
}

#[derive(Debug, SurrealValue)]
struct PhotoRow {
    id: String,
}

/// Which of the members have a profile photo. A failure only means nobody shows one.
async fn members_with_photo(
    ctx: &PluginHostContext,
    rows: &[MemberRow],
) -> std::collections::HashSet<String> {
    let Ok(session) = open_session(ctx) else {
        return Default::default();
    };
    let ids: Vec<String> = rows.iter().map(|row| row.core_user_id.clone()).collect();
    let found = async {
        session.use_ns(&ctx.namespace).await?;
        session.use_db("core").await?;
        let mut response = session
            .query(
                "LET $records = array::map($ids, |$i| type::record($i)); \
                 SELECT <string> id AS id FROM users \
                 WHERE id IN $records AND avatar_file != NONE AND avatar_file != '';",
            )
            .bind(("ids", ids))
            .await?
            .check()?;
        response.take::<Vec<PhotoRow>>(1)
    }
    .await;
    match found {
        Ok(photos) => photos.into_iter().map(|row| row.id).collect(),
        Err(error) => {
            log::warn!("org::members: profile photos: {error}");
            Default::default()
        }
    }
}

/// Create a login in this organization, or add an existing account. The password is generated.
pub async fn create_member(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("org::create_member")?;
    refuse_password(payload)?;
    let email = require_email(payload)?;
    let username = optional_text(payload, "username");
    let display_name = optional_display_name(payload)?;
    let session = open_session(ctx)?;
    let (login, temporary_password) = org_admin::invite_member(
        &session,
        &ctx.namespace,
        &ctx.database,
        &email,
        username.as_deref(),
    )
    .await
    .map_err(map_org)?;
    let (user_id, username) = org_admin::user_by_email(&session, &ctx.namespace, &email)
        .await
        .map_err(map_org)?
        .unwrap_or((String::new(), login));
    if let Some(name) = display_name.as_deref() {
        org_admin::set_org_display_name(&session, &ctx.namespace, &ctx.database, &user_id, name)
            .await
            .map_err(map_org)?;
    }
    bust_membership(ctx, &user_id);
    let created = !temporary_password.is_empty();
    let mut email_sent = false;
    let mut email_error = None;
    if created {
        let org_name = org_label(&session, ctx).await;
        let login_url = format!("{}/login", site_base(ctx));
        let (subject, plain, html) =
            member_mail::invite_bodies(&org_name, &username, &temporary_password, &login_url);
        let mail = queue_email(ctx, &email, &subject, &plain, &html).await;
        member_mail::log_mail("org::create_member", &mail);
        email_sent = mail.email_sent;
        email_error = mail.email_error;
    }
    Ok(json!({
        "ok": true,
        "data": {
            "user_id": user_id,
            "username": username,
            "created": created,
            "temporary_password": temporary_password,
            "email_sent": email_sent,
            "email_error": email_error,
        }
    }))
}

/// Invite a new person to choose a password, or add someone who already has an account.
pub async fn invite(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("org::invite")?;
    refuse_password(payload)?;
    let email = require_email(payload)?;
    let username = optional_text(payload, "username");
    let display_name = optional_display_name(payload)?;
    // Opaque to the kernel: handed to the plugins that listen to `aether.member_added` once the person has joined.
    let extra = payload.get("extra").cloned().filter(JsonValue::is_object).unwrap_or(JsonValue::Null);
    let session = open_session(ctx)?;
    if let Some((user_id, login)) = org_admin::user_by_email(&session, &ctx.namespace, &email)
        .await
        .map_err(map_org)?
    {
        org_admin::assign_user(&session, &ctx.namespace, &email, &ctx.database)
            .await
            .map_err(map_org)?;
        if let Some(name) = display_name.as_deref() {
            org_admin::set_org_display_name(
                &session,
                &ctx.namespace,
                &ctx.database,
                &user_id,
                name,
            )
            .await
            .map_err(map_org)?;
        }
        bust_membership(ctx, &user_id);
        let by = invited_by(ctx).await;
        crate::plugin_events::member_added(
            &ctx.db,
            &ctx.database,
            &user_id,
            &email,
            &extra,
            by.as_ref().map(|(id, roles)| (id.as_str(), roles.as_slice())),
        )
        .await;
        let org_name = org_label(&session, ctx).await;
        let login_url = format!("{}/login", site_base(ctx));
        let (subject, plain, html) = member_mail::joined_bodies(&org_name, &login_url);
        let mail = queue_email(ctx, &email, &subject, &plain, &html).await;
        member_mail::log_mail("org::invite joined", &mail);
        return Ok(json!({
            "ok": true,
            "data": {
                "status": "joined",
                "user_id": user_id,
                "username": login,
                "email_sent": mail.email_sent,
                "email_error": mail.email_error,
            }
        }));
    }

    session
        .use_ns(&ctx.namespace)
        .use_db("core")
        .await
        .map_err(HostError::Db)?;
    session
        .query(
            "UPDATE magic_links SET revoked_at = time::now() \
             WHERE purpose = $purpose AND email = $email AND org_db = $org \
               AND used_at = NONE AND revoked_at = NONE;",
        )
        .bind(("purpose", PURPOSE_ACCOUNT_INVITE.to_string()))
        .bind(("email", email.clone()))
        .bind(("org", ctx.database.clone()))
        .await
        .map_err(HostError::Db)?
        .check()
        .map_err(HostError::Db)?;

    let mut link_payload = serde_json::Map::new();
    link_payload.insert("email".into(), json!(email));
    link_payload.insert("org_db".into(), json!(ctx.database));
    link_payload.insert("invited_by_plugin".into(), json!(ctx.plugin_name));
    if !extra.is_null() {
        link_payload.insert("extra".into(), extra);
    }
    if let Some((id, roles)) = invited_by(ctx).await {
        link_payload.insert("invited_by".into(), json!(id));
        link_payload.insert("invited_by_roles".into(), json!(roles));
    }
    if let Some(username) = username.as_deref() {
        link_payload.insert("username".into(), json!(username));
    }
    if let Some(name) = display_name.as_deref() {
        link_payload.insert("display_name".into(), json!(name));
    }
    let created = magic_link::create(
        &session,
        &ctx.namespace,
        CreateMagicLink {
            purpose: PURPOSE_ACCOUNT_INVITE.to_string(),
            user_id: None,
            email: Some(email.clone()),
            payload: Some(JsonValue::Object(link_payload)),
            plugin: None,
            org_db: Some(ctx.database.clone()),
            path: Some("/login/magic".into()),
            ttl_secs: None,
            single_use: true,
            supersede: false,
            created_by: ctx.audit.actor.id().map(str::to_string),
            public_base: site_base(ctx),
        },
    )
    .await
    .map_err(|error| HostError::Message(error.to_string()))?;

    let org_name = org_label(&session, ctx).await;
    let (subject, plain, html) =
        member_mail::account_invite_bodies(&org_name, &created.url, "This link expires in 7 days.");
    let mail = queue_email(ctx, &email, &subject, &plain, &html).await;
    member_mail::log_mail("org::invite", &mail);
    Ok(json!({
        "ok": true,
        "data": {
            "status": "invited",
            "expires_at": created.expires_at,
            "email_sent": mail.email_sent,
            "email_error": mail.email_error,
            "url": created.url,
        }
    }))
}

/// Who is inviting (a person) and the roles they hold everywhere; none when the kernel or a job is.
async fn invited_by(ctx: &PluginHostContext) -> Option<(String, Vec<String>)> {
    let id = ctx.audit.actor.id().filter(|_| ctx.audit.actor.kind() == "user")?.to_string();
    let roles = match ctx.services.as_ref() {
        Some(services) => crate::roles::roles_of_cached(&services.cache, &ctx.database, &ctx.db, &id).await,
        None => crate::roles::roles_of(&ctx.db, &id).await,
    }
    .unwrap_or_default();
    Some((id, roles))
}

fn refuse_password(payload: &JsonValue) -> Result<(), HostError> {
    if payload.get("password").is_some() || payload.get("new_password").is_some() {
        return Err(HostError::InvalidPayload(
            "this command does not accept a password".into(),
        ));
    }
    Ok(())
}

fn require_email(payload: &JsonValue) -> Result<String, HostError> {
    let email = optional_text(payload, "email")
        .ok_or_else(|| HostError::InvalidPayload("email is required".into()))?;
    if !email.contains('@') || email.chars().any(char::is_whitespace) {
        return Err(HostError::InvalidPayload(
            "enter a valid email address".into(),
        ));
    }
    Ok(email)
}

fn optional_text(payload: &JsonValue, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn optional_display_name(payload: &JsonValue) -> Result<Option<String>, HostError> {
    let Some(name) = optional_text(payload, "display_name") else {
        return Ok(None);
    };
    if name.chars().count() > 120 {
        return Err(HostError::InvalidPayload(
            "display_name must be at most 120 characters".into(),
        ));
    }
    Ok(Some(name))
}

fn open_session(
    ctx: &PluginHostContext,
) -> Result<surrealdb::Surreal<surrealdb::engine::remote::ws::Client>, HostError> {
    let open = ctx
        .services()?
        .open_session
        .as_ref()
        .ok_or_else(|| HostError::Message("creating accounts is not available here".into()))?;
    Ok(open())
}

fn site_base(ctx: &PluginHostContext) -> String {
    ctx.services
        .as_ref()
        .map(|services| {
            services
                .public_base
                .trim()
                .trim_end_matches('/')
                .to_string()
        })
        .filter(|base| !base.is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:7890".into())
}

async fn org_label(
    session: &surrealdb::Surreal<surrealdb::engine::remote::ws::Client>,
    ctx: &PluginHostContext,
) -> String {
    match org_admin::get_profile(session, &ctx.namespace, &ctx.database).await {
        Ok(profile) => profile.name,
        Err(_) => ctx.database.clone(),
    }
}

fn bust_membership(ctx: &PluginHostContext, user_id: &str) {
    let Some(services) = ctx.services.as_ref() else {
        return;
    };
    let _ = services.cache.warm_invalidate_memberships(user_id);
    let _ = services.cache.warm_invalidate_roles(&ctx.database, user_id);
}

async fn queue_email(
    ctx: &PluginHostContext,
    to: &str,
    subject: &str,
    plain: &str,
    html: &str,
) -> MailResult {
    queue_email_with(ctx, to, None, subject, plain, html).await
}

/// Queue one email, with a `Reply-To` when given (`mail::reply` uses it).
pub(super) async fn queue_email_with(
    ctx: &PluginHostContext,
    to: &str,
    reply_to: Option<String>,
    subject: &str,
    plain: &str,
    html: &str,
) -> MailResult {
    let Some(scheduler) = ctx
        .services
        .as_ref()
        .and_then(|services| services.scheduler.as_ref())
    else {
        return MailResult {
            email_sent: false,
            email_error: Some("sending messages is not available here".into()),
        };
    };
    if let Err(error) = scheduler.check_messaging(&ctx.database, "email").await {
        return MailResult {
            email_sent: false,
            email_error: Some(error),
        };
    }
    let message = Message::Email {
        to: to.to_string(),
        reply_to,
        subject: subject.to_string(),
        text: Some(plain.to_string()),
        html: Some(html.to_string()),
    };
    let mut job = NewJob::new("communication", message.queue());
    job.plugin = Some(ctx.plugin_name.clone());
    job.payload = Some(message.to_payload());
    job.enqueued_by = ctx.audit.actor.id().map(str::to_string);
    job.request_id = Some(ctx.audit.request_id.clone());
    match queue::enqueue(&ctx.db, job).await {
        Ok(_) => {
            scheduler.wake(&ctx.database);
            MailResult {
                email_sent: true,
                email_error: None,
            }
        }
        Err(QueueError::Refused(message)) => MailResult {
            email_sent: false,
            email_error: Some(message),
        },
        Err(QueueError::Db(error)) => MailResult {
            email_sent: false,
            email_error: Some(error.to_string()),
        },
    }
}

fn map_org(error: OrganizationError) -> HostError {
    match error {
        OrganizationError::Surreal(error) => HostError::Db(error),
        OrganizationError::MissingUserCredentials => HostError::InvalidPayload(
            "email, and a username of at least 3 characters when given, are required".into(),
        ),
        other => HostError::Message(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::dummy_ctx;
    use super::*;

    #[test]
    fn a_plugin_may_list_holders_of_its_own_roles_only() {
        let names = holders_of("hr_payroll", "hr_payroll.payroll_approver").unwrap();
        assert_eq!(names, ["hr_payroll.payroll_approver"], "admins do not stand in for plugin roles");
        for refused in [
            "hr.hr_manager",
            "org_admin",
            "user_manager",
            "hr_payroll",
            "hr_payroll.",
            "hr_payrollx.payroll_approver",
            "",
        ] {
            assert!(
                matches!(holders_of("hr_payroll", refused), Err(HostError::InvalidPayload(_))),
                "`{refused}` must be refused"
            );
        }
    }

    #[tokio::test]
    async fn members_refuses_another_plugins_role_before_reading_anything() {
        let ctx = dummy_ctx(&["org::members"]);
        let other = format!("{}_other.some_role", ctx.plugin_name);
        for role in [json!(other), json!("org_admin"), json!(7)] {
            let error = members(&ctx, &json!({ "role": role })).await.unwrap_err();
            assert!(matches!(error, HostError::InvalidPayload(_)), "{error}");
        }
    }

    #[tokio::test]
    async fn create_member_refuses_a_password() {
        let ctx = dummy_ctx(&["org::create_member"]);
        let error = create_member(
            &ctx,
            &json!({ "email": "ada@acme.io", "password": "correct horse" }),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, HostError::InvalidPayload(_)), "{error}");
    }

    #[tokio::test]
    async fn invite_refuses_a_password() {
        let ctx = dummy_ctx(&["org::invite"]);
        let error = invite(
            &ctx,
            &json!({ "email": "ada@acme.io", "new_password": "correct horse" }),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, HostError::InvalidPayload(_)), "{error}");
    }

    #[tokio::test]
    async fn a_plugin_can_give_only_its_own_roles() {
        let ctx = dummy_ctx(&["org::scoped_role"]);
        let someone_elses = json!({ "user": "users:a", "role": "hr.manager", "scope": "company", "key": "k" });
        let error = scoped_role(&ctx, &someone_elses).await.unwrap_err();
        assert!(matches!(error, HostError::InvalidPayload(_)), "{error}");
        let no_key = json!({ "user": "users:a", "role": format!("{}.portal", ctx.plugin_name), "scope": "company" });
        let error = scoped_role(&ctx, &no_key).await.unwrap_err();
        assert!(matches!(error, HostError::InvalidPayload(_)), "{error}");
        let none = dummy_ctx(&[]);
        assert!(scoped_role(&none, &json!({})).await.is_err(), "needs the capability");
    }
}
