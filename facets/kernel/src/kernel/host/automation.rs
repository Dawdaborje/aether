//! The context an automation's actions run in.

use std::collections::HashSet;
use std::sync::Arc;

use tokio::sync::OnceCell;

use crate::access::audit::{Actor, AutomationActor};
use crate::data_model::automations::AutomationDef;
use crate::data_model::rules::qualify;

use super::context::PluginHostContext;
use super::error::HostError;

/// The plugin's grants and capabilities, but acting as the automation under its declared role only.
pub async fn automation_context(
    base: &PluginHostContext,
    def: &AutomationDef,
    on_behalf_of: Option<String>,
    depth: u32,
    chain: Vec<String>,
) -> Result<PluginHostContext, HostError> {
    automation_context_for(base, &base.plugin_name, def, on_behalf_of, depth, chain).await
}

/// The same for a `call` into another plugin: `base` is the called plugin, `owner` the one whose
/// automation this is (its role, identity and narrowing).
pub async fn automation_context_for(
    base: &PluginHostContext,
    owner: &str,
    def: &AutomationDef,
    on_behalf_of: Option<String>,
    depth: u32,
    chain: Vec<String>,
) -> Result<PluginHostContext, HostError> {
    let role = qualify(owner, &def.act_as);
    // An administrator may take the role away from one automation; nothing can give it another.
    let mut response = base
        .db
        .query("SELECT VALUE role_narrowing FROM type::record('automation_state', [$plugin, $name]);")
        .bind(("plugin", owner.to_string()))
        .bind(("name", def.name.clone()))
        .await?
        .check()?;
    let narrowing: Vec<Option<Vec<String>>> = response.take(0)?;
    let kept = narrowing.into_iter().next().flatten().is_none_or(|kept| kept.contains(&role));
    let roles = if kept { vec![role] } else { Vec::new() };

    let mut ctx = base.clone();
    // `plugins::call` would run as the base context's identity: whoever makes runs gives one of its own.
    ctx.caller = None;
    // A saved automation reads its creator's roles as they are now; a plugin's own has its one role.
    ctx.roles_cache = Arc::new(match def.creator {
        Some(_) => OnceCell::new(),
        None => OnceCell::new_with(Some(roles)),
    });
    // Nothing remembered for the person whose call this context came from.
    ctx.role_grants_cache = Default::default();
    ctx.rule_cache = Default::default();
    ctx.bypass_rules = false;
    ctx.mfa_at_unix = None;
    ctx.has_factor = false;
    ctx.audit.actor = Actor::Automation(AutomationActor {
        id: format!("{owner}.{}@{}", def.name, def.version),
        on_behalf_of,
        depth,
        chain,
        creator: def.creator.clone(),
    });
    Ok(ctx)
}

/// The fields of `model` the context's person may not read.
pub async fn hidden_fields(ctx: &PluginHostContext, model: &str) -> Result<HashSet<String>, HostError> {
    let grant = ctx
        .models
        .get(model)
        .ok_or_else(|| HostError::Message(format!("there is no model `{model}`")))?;
    Ok(super::guard::field_limits(ctx, grant).await?.0)
}
