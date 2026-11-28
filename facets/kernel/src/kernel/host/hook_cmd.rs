//! `hook::list`, `hook::get`, `hook::preview` (capability `hook::read`) and `hook::save`,
//! `hook::enable`, `hook::disable` (`hook::manage`): a plugin (a setup wizard, a migration tool)
//! keeps the organization's save hooks. The work is [`super::hook_store`]'s, the same as the admin
//! API's. A call acting for a person also needs that person to hold `ui.customize` and
//! `hook.manage`; a system call (a scheduled job) needs only the capability.

use serde_json::Value as JsonValue;

use super::context::PluginHostContext;
use super::error::HostError;
use super::hook_store::{self, Scope, StoreError};
use crate::access::audit::Actor;
use crate::roles::permission::{HOOK_MANAGE, UI_CUSTOMIZE};

fn store_error(error: StoreError) -> HostError {
    match error {
        StoreError::Refused(_) => HostError::InvalidPayload(error.to_string()),
        StoreError::NotFound => HostError::Refused("no such hook".into()),
        StoreError::Db(error) => HostError::Db(error),
    }
}

/// Who the call acts for, refused unless they may keep hooks.
async fn author(ctx: &PluginHostContext) -> Result<String, HostError> {
    let user = match &ctx.audit.actor {
        Actor::System(name) => return Ok(name.clone()),
        Actor::User(user) => user.clone(),
        _ => return Err(HostError::Denied("hooks are kept for a signed-in person or the system".into())),
    };
    let core = ctx
        .services()?
        .core
        .clone()
        .ok_or_else(|| HostError::Message("hooks are not available here".into()))?;
    let mut response = core
        .query("SELECT VALUE is_active = true AND is_super_user = true FROM type::record($user);")
        .bind(("user", user.clone()))
        .await?
        .check()?;
    let developer = response.take::<Vec<bool>>(0)?.first().copied().unwrap_or(false);
    // `has_permission` moves its session between databases: a session of its own.
    let session = surrealdb::Surreal::clone(&core);
    for permission in [UI_CUSTOMIZE, HOOK_MANAGE] {
        let allowed = crate::org_admin::has_permission(&session, &ctx.namespace, &ctx.database, &user, developer, permission)
            .await
            .map_err(|error| HostError::Message(format!("permission check: {error}")))?;
        if !allowed {
            return Err(HostError::Denied(
                "the person this call acts for needs the ui.customize and hook.manage permissions".into(),
            ));
        }
    }
    Ok(user)
}

fn id(payload: &JsonValue) -> Result<&str, HostError> {
    payload
        .get("id")
        .and_then(JsonValue::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| HostError::InvalidPayload("`id` is required".into()))
}

fn parse<T: serde::de::DeserializeOwned>(payload: &JsonValue) -> Result<T, HostError> {
    serde_json::from_value(payload.clone()).map_err(|error| HostError::InvalidPayload(error.to_string()))
}

/// `{}` → `{ hooks, error_limit, capabilities }`.
pub async fn list(ctx: &PluginHostContext, _payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("hook::read")?;
    author(ctx).await?;
    hook_store::list(&ctx.db).await.map_err(store_error)
}

/// `{ id }` → `{ hook, versions, runs }`.
pub async fn get(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("hook::read")?;
    author(ctx).await?;
    hook_store::read(&ctx.db, id(payload)?).await.map_err(store_error)
}

/// `{ event, language, source, record, changes?, is_new?, roles? }` → `{ outcome, result?, message?, ms }`.
pub async fn preview(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("hook::read")?;
    author(ctx).await?;
    hook_store::preview(ctx.db.clone(), &ctx.database, parse(payload)?)
        .await
        .map_err(store_error)
}

/// `{ label, model, event, language, source, capabilities? }` makes a hook (disabled);
/// `{ id, label?, source?, capabilities?, sort?, reason? }` saves a new version of one.
pub async fn save(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("hook::manage")?;
    let author = author(ctx).await?;
    let services = ctx.services()?;
    let scope = Scope { db: &ctx.db, cache: Some(&services.cache), org: &ctx.database, author: &author };
    let answer = match payload.get("id") {
        Some(_) => hook_store::update(&scope, id(payload)?, parse(payload)?).await,
        None => hook_store::create(&scope, parse(payload)?).await,
    };
    answer.map_err(store_error)
}

/// `{ id, reason? }`: switch a hook on or off.
pub async fn switch(ctx: &PluginHostContext, payload: &JsonValue, on: bool) -> Result<JsonValue, HostError> {
    ctx.require_cap("hook::manage")?;
    let author = author(ctx).await?;
    let services = ctx.services()?;
    let scope = Scope { db: &ctx.db, cache: Some(&services.cache), org: &ctx.database, author: &author };
    let reason = payload.get("reason").and_then(JsonValue::as_str).map(str::to_string);
    hook_store::switch(&scope, id(payload)?, on, reason).await.map_err(store_error)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::test_support::dummy_ctx;
    use super::*;

    #[tokio::test]
    async fn each_command_needs_its_capability() {
        let ctx = dummy_ctx(&["hook::read"]);
        for refused in [
            save(&ctx, &json!({})).await.unwrap_err(),
            switch(&ctx, &json!({ "id": "a" }), true).await.unwrap_err(),
        ] {
            assert!(matches!(refused, HostError::Capability(_)), "{refused:?}");
        }
        // With the capability, an anonymous caller is still refused before anything is read.
        let refused = list(&ctx, &json!({})).await.unwrap_err();
        assert!(matches!(refused, HostError::Denied(_)), "{refused:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_system_caller_can_preview() {
        let mut ctx = dummy_ctx(&["hook::read"]);
        ctx.audit.actor = Actor::System("system:setup".into());
        let reply = preview(
            &ctx,
            &json!({ "event": "before_save", "language": "lua", "source": "function before_save(input) fail('no') end", "record": {} }),
        )
        .await
        .unwrap();
        assert_eq!(reply["outcome"], "refused");
        let refused = preview(&ctx, &json!({ "event": "on_delete", "language": "lua", "source": "", "record": {} }))
            .await
            .unwrap_err();
        assert!(matches!(refused, HostError::InvalidPayload(_)), "{refused:?}");
    }
}
