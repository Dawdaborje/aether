//! Applying a plugin's record and field rules (`rules/<model>.json`, see
//! [`crate::data_model::rules`]) to the database commands.
//!
//! For each command the guard answers one question: which records may this caller read, change,
//! create or delete? The answer becomes a `WHERE` condition added to the statement, or a check that
//! runs in the same transaction as the write and aborts it, so a refused write changes nothing.
//! Administrators (`org_admin`), the kernel's own jobs and the small `rule_var_*` functions that
//! answer a rule's variables are not held to the rules.

use std::collections::{HashMap, HashSet};

use serde_json::Value as JsonValue;

use super::context::{ModelGrant, PluginHostContext};
use super::error::HostError;
use crate::data_model::query::{Compiled, Unchecked, compile_filter};
use crate::data_model::{Decision, Operation};

/// A function named `rule_var_<name>` answers the variable `$<plugin>.<name>` for the caller.
pub const VARIABLE_PREFIX: &str = "rule_var_";
/// A plugin that provides a scope `name` answers `rule_scope_<name>_allowed` (the keys the caller may see) and
/// `rule_scope_<name>_current` (the key their new records get). Like `rule_var_*`, they run without rules.
pub const SCOPE_PREFIX: &str = "rule_scope_";
/// The hidden column holding the scope key a record of a scoped model was made in.
pub const SCOPE_COLUMN: &str = "_scope";

/// The caller's roles in this organization, read once per call: the ones they hold everywhere, plus the ones given
/// for a scope (`<plugin>.<scope>:<key>`) that is the scope they are working in now, as that scope's provider says.
/// Visitors and the kernel hold none.
pub async fn roles(ctx: &PluginHostContext) -> Result<&Vec<String>, HostError> {
    ctx.roles_cache
        .get_or_try_init(|| async {
            match ctx.audit.actor.id() {
                Some(user) if ctx.audit.actor.kind() == "user" => {
                    let mut names = if let Some(services) = ctx.services.as_ref() {
                        crate::roles::roles_of_cached(&services.cache, &ctx.database, &ctx.db, user)
                            .await
                            .map_err(HostError::Db)?
                    } else {
                        crate::roles::roles_of(&ctx.db, user)
                            .await
                            .map_err(HostError::Db)?
                    };
                    // A provider answering which scope the caller works in must not need that scope to run.
                    if !ctx.bypass_rules {
                        names.extend(scoped_roles(ctx, user).await?);
                        names.sort();
                        names.dedup();
                    }
                    Ok(names)
                }
                _ => Ok(Vec::new()),
            }
        })
        .await
}

/// The roles `user` holds for the scopes they are working in now.
async fn scoped_roles(ctx: &PluginHostContext, user: &str) -> Result<Vec<String>, HostError> {
    let grants = match ctx.services.as_ref() {
        Some(services) => crate::roles::scoped_grants_cached(&services.cache, &ctx.database, &ctx.db, user).await,
        None => crate::roles::scoped_grants(&ctx.db, user).await,
    }
    .map_err(HostError::Db)?;
    let mut working: std::collections::HashMap<String, Option<String>> = std::collections::HashMap::new();
    let mut held = Vec::new();
    for (role, scope) in grants {
        let Some((spec, key)) = crate::roles::split_scope(&scope) else {
            continue;
        };
        if !working.contains_key(spec) {
            // A provider that cannot say (not set up, no caller) means the scoped roles do not count.
            let now = match current_scope(ctx, spec).await {
                Ok(now) => now,
                Err(error) => {
                    log::warn!("{}: roles for scope `{spec}`: {error}", ctx.database);
                    None
                }
            };
            working.insert(spec.to_string(), now);
        }
        if working.get(spec).and_then(|now| now.as_deref()) == Some(key) {
            held.push(role);
        }
    }
    Ok(held)
}

/// The `via:` markers a call trail earns: `via:<plugin>` for each other plugin whose function led to this
/// call (and `via:*` when there is one), and `via:self` when one of the plugin's own functions did. A direct
/// call to the record API, with no function of the plugin in between, earns none of them.
pub fn trail_markers(plugin_name: &str, trail: &[String]) -> Vec<String> {
    let mut held: Vec<String> = Vec::new();
    let mut through_others = false;
    for step in trail {
        let plugin = step.split('.').next().unwrap_or_default();
        if plugin.is_empty() {
            continue;
        }
        let marker = if plugin == plugin_name {
            "via:self".to_string()
        } else {
            through_others = true;
            format!("via:{plugin}")
        };
        if !held.contains(&marker) {
            held.push(marker);
        }
    }
    if through_others {
        held.push("via:*".to_string());
    }
    held
}

/// The caller's roles, plus the `via:` markers of the call trail: a rule may trust what another plugin's
/// functions do for a caller (`via:<plugin>`, `via:*`), or insist that a field is only changed by the plugin's
/// own functions (`via:self`), which is how a ledger keeps its counters and closed periods out of reach of
/// the generic record API.
pub async fn held_roles(ctx: &PluginHostContext) -> Result<Vec<String>, HostError> {
    let mut held = roles(ctx).await?.clone();
    for marker in trail_markers(&ctx.plugin_name, &ctx.call_trail) {
        if !held.contains(&marker) {
            held.push(marker);
        }
    }
    Ok(held)
}

/// The roles a read of `grant`'s model is judged by: the caller's own for a `direct` grant, else
/// those plus the `via:` markers of the call trail.
async fn held_for(ctx: &PluginHostContext, grant: &ModelGrant) -> Result<Vec<String>, HostError> {
    if grant.direct {
        Ok(roles(ctx).await?.clone())
    } else {
        held_roles(ctx).await
    }
}

/// Whether rules are set aside for this caller: only a kernel call that bypasses them. `org_admin`
/// is held to a plugin's rules like any other role.
pub(super) async fn exempt(ctx: &PluginHostContext) -> Result<bool, HostError> {
    Ok(ctx.bypass_rules)
}

/// The value of a variable for the caller: `$user` is their account; `$<plugin>.<name>` is the
/// answer of that plugin's `rule_var_<name>` function (a bare `$<name>` asks the plugin itself).
async fn variable(ctx: &PluginHostContext, name: &str) -> Result<JsonValue, HostError> {
    if name == "user" {
        return Ok(ctx
            .audit
            .actor
            .id()
            .map_or(JsonValue::Null, |id| JsonValue::String(id.to_string())));
    }
    let (plugin, short) = match name.split_once('.') {
        Some((plugin, short)) => (plugin.to_string(), short.to_string()),
        None => (ctx.plugin_name.clone(), name.to_string()),
    };
    ask(ctx, &plugin, &format!("{VARIABLE_PREFIX}{short}"), &format!("{plugin}.{short}"), false).await
}

/// The answer of `plugin`'s function `function` for the caller, worked out once per request under `key`. Unless
/// `declared_by_owner`, the plugin must be this one or one of its dependencies. A model's scope is named by the
/// plugin that owns the model, which a plugin reading the model need not depend on.
async fn ask(
    ctx: &PluginHostContext,
    plugin: &str,
    function: &str,
    key: &str,
    declared_by_owner: bool,
) -> Result<JsonValue, HostError> {
    if let Some(cached) = ctx.rule_cache.get(key) {
        return Ok(cached);
    }
    if !declared_by_owner
        && plugin != ctx.plugin_name
        && !ctx.dependencies.iter().any(|dependency| dependency == plugin)
    {
        return Err(HostError::Message(format!(
            "`{key}` is answered by `{plugin}`, which is not one of this plugin's dependencies"
        )));
    }
    let target = format!("{plugin}.{function}");
    if ctx.call_trail.len() >= super::plugin_call::MAX_DEPTH {
        return Err(HostError::Message(
            "plugin calls are nested too deep to work out a rule".into(),
        ));
    }
    let caller = ctx
        .caller
        .as_ref()
        .ok_or_else(|| HostError::Message("this call cannot work out a rule's variable".into()))?;
    let mut trail = ctx.call_trail.clone();
    trail.push(target);
    let value = caller
        .call(plugin, function, serde_json::json!({}), trail)
        .await?;
    ctx.rule_cache.set(key, value.clone());
    Ok(value)
}

/// What the plugin that provides `scope` (`<plugin>.<name>`) answers for the caller: `allowed` or `current`.
async fn scope_answer(ctx: &PluginHostContext, scope: &str, what: &str) -> Result<JsonValue, HostError> {
    let (plugin, name) = scope
        .split_once('.')
        .ok_or_else(|| HostError::Message(format!("`{scope}` is not `<plugin>.<scope>`")))?;
    ask(ctx, plugin, &format!("{SCOPE_PREFIX}{name}_{what}"), &format!("scope.{scope}.{what}"), true).await
}

/// The key new records of a model kept in `scope` get: the caller's current one. `None` when the provider has none
/// (not set up, or the caller has no scope), and the record is then left unmarked, which every scope sees.
pub async fn current_scope(ctx: &PluginHostContext, scope: &str) -> Result<Option<String>, HostError> {
    Ok(match scope_answer(ctx, scope, "current").await? {
        JsonValue::String(key) if !key.is_empty() => Some(key),
        _ => None,
    })
}

/// The key records made before their model was scoped belong to, when the provider names one.
pub async fn default_scope(ctx: &PluginHostContext, scope: &str) -> Result<Option<String>, HostError> {
    Ok(match scope_answer(ctx, scope, "default").await? {
        JsonValue::String(key) if !key.is_empty() => Some(key),
        _ => None,
    })
}

/// The condition keeping a scoped model's records to the scopes the caller may see: those made in one of their
/// scopes, or made before the model was scoped (unmarked). Empty for a model that is not scoped, or a caller the
/// rules do not hold, and when the provider has no list to give (it is not set up).
async fn scope_condition(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    prefix: &str,
) -> Result<Scope, HostError> {
    let open = Scope { sql: String::new(), binds: Vec::new() };
    let Some(scope) = grant.schema.as_ref().and_then(|schema| schema.scope.as_deref()) else {
        return Ok(open);
    };
    // Records from before the model was scoped are claimed once (the column exists from here on).
    super::db::ensure_scope_column(ctx, &grant.table, scope).await?;
    if exempt(ctx).await? {
        return Ok(open);
    }
    let allowed = scope_answer(ctx, scope, "allowed").await?;
    if !allowed.is_array() {
        return Ok(open);
    }
    let name = format!("{prefix}sc");
    Ok(Scope {
        sql: format!("(`{SCOPE_COLUMN}` IS NONE OR `{SCOPE_COLUMN}` IN ${name})"),
        binds: vec![(name, allowed)],
    })
}

/// The rules of `grant`'s model with the record access an administrator gave the caller's custom roles added.
///
/// Those grants only ever add access: they join the plugin's own `access` rows for the operation, so they matter
/// only where the plugin already restricts it (a model that is open for an operation stays open), and the
/// `restrict` rows still narrow them.
async fn effective_rules(
    ctx: &PluginHostContext,
    rules: &std::sync::Arc<crate::data_model::RuleSet>,
    owner: &str,
    op: Operation,
) -> Result<std::sync::Arc<crate::data_model::RuleSet>, HostError> {
    if !rules.access.iter().any(|rule| rule.operations.contains(&op)) {
        return Ok(rules.clone());
    }
    let grants = ctx
        .role_grants_cache
        .get_or_try_init(|| async {
            let held = roles(ctx).await?;
            crate::roles::grants_for_roles(&ctx.db, held)
                .await
                .map_err(HostError::Db)
        })
        .await?;
    let model = format!("{owner}.{}", rules.model);
    let extra: Vec<_> = grants
        .iter()
        .filter(|grant| grant.model == model && grant.operations.iter().any(|o| o == op.as_str()))
        .collect();
    if extra.is_empty() {
        return Ok(rules.clone());
    }
    let mut merged = (**rules).clone();
    for grant in extra {
        merged.access.push(crate::data_model::rules::AccessRule {
            name: format!("granted:{}", grant.role),
            roles: vec![grant.role.clone()],
            operations: vec![op],
            when: None,
        });
    }
    Ok(std::sync::Arc::new(merged))
}

/// What the rules allow the caller to do to `grant`'s model with `op`.
pub async fn decide(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    op: Operation,
) -> Result<Decision, HostError> {
    let Some(rules) = &grant.rules else {
        return Ok(Decision::Open);
    };
    if !rules.limits(op) || exempt(ctx).await? {
        return Ok(Decision::Open);
    }
    let owner = grant.rule_owner(&ctx.plugin_name);
    let held = &held_for(ctx, grant).await?;
    let rules = &effective_rules(ctx, rules, owner, op).await?;
    let mut values = HashMap::new();
    for name in rules.variables_needed(owner, op, held) {
        let value = variable(ctx, &name).await?;
        values.insert(name, value);
    }
    Ok(rules.decide(owner, op, held, &values)?)
}

/// A condition to add to a statement, or nothing when the caller may not touch any record.
pub struct Scope {
    /// Empty when every record is allowed.
    pub sql: String,
    pub binds: Vec<(String, JsonValue)>,
}

/// The condition for `op` on `grant`'s model, with bind names starting with `prefix`; `None` when
/// the rules allow the caller none of the records.
pub async fn scope(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    op: Operation,
    prefix: &str,
) -> Result<Option<Scope>, HostError> {
    let rules = match decide(ctx, grant, op).await? {
        Decision::Deny => return Ok(None),
        Decision::Open => Scope {
            sql: String::new(),
            binds: Vec::new(),
        },
        Decision::Only(filter) => {
            let Compiled { sql, binds } = match &grant.schema {
                Some(schema) => compile_filter(&filter, schema.as_ref(), prefix)?,
                None => compile_filter(&filter, &Unchecked, prefix)?,
            };
            Scope { sql, binds }
        }
    };
    let provided = scope_condition(ctx, grant, prefix).await?;
    Ok(Some(match (rules.sql.is_empty(), provided.sql.is_empty()) {
        (_, true) => rules,
        (true, false) => provided,
        (false, false) => Scope {
            sql: format!("({}) AND ({})", rules.sql, provided.sql),
            binds: rules.binds.into_iter().chain(provided.binds).collect(),
        },
    }))
}

/// What the workflow of `grant`'s model allows the caller to do when a write sets the workflow
/// field to `to`. `None`: no transition into `to` is open to them. An empty condition: nothing
/// limits it (no workflow, or the caller is exempt). Otherwise the condition the record must meet
/// before the write: already in `to`, or in a state a transition they may make leaves.
pub async fn workflow_scope(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    to: &str,
    prefix: &str,
) -> Result<Option<Scope>, HostError> {
    let free = || {
        Ok(Some(Scope {
            sql: String::new(),
            binds: Vec::new(),
        }))
    };
    let Some(rules) = &grant.rules else {
        return free();
    };
    if rules.workflow.is_none() || exempt(ctx).await? {
        return free();
    }
    let held = &held_roles(ctx).await?;
    let mut values = HashMap::new();
    for name in rules.workflow_variables(&ctx.plugin_name, held) {
        let value = variable(ctx, &name).await?;
        values.insert(name, value);
    }
    match rules.move_to(&ctx.plugin_name, to, held, &values)? {
        Decision::Deny => Ok(None),
        Decision::Open => free(),
        Decision::Only(filter) => {
            let Compiled { sql, binds } = match &grant.schema {
                Some(schema) => compile_filter(&filter, schema.as_ref(), prefix)?,
                None => compile_filter(&filter, &Unchecked, prefix)?,
            };
            Ok(Some(Scope { sql, binds }))
        }
    }
}

/// The workflow field of the model and the states a new record may start in, when the caller is
/// held to the workflow. `None` when they are not.
pub async fn workflow_initial(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
) -> Result<Option<(String, Vec<String>)>, HostError> {
    let Some(rules) = &grant.rules else {
        return Ok(None);
    };
    let Some(workflow) = &rules.workflow else {
        return Ok(None);
    };
    if exempt(ctx).await? {
        return Ok(None);
    }
    let states = if workflow.initial.is_empty() {
        grant
            .schema
            .as_ref()
            .and_then(|schema| schema.default_text(&workflow.field))
            .into_iter()
            .collect()
    } else {
        workflow.initial.clone()
    };
    Ok(Some((workflow.field.clone(), states)))
}

/// A move the caller may make, with the condition a record must meet (SurrealQL over the model's
/// columns).
pub struct Move {
    pub name: String,
    pub label: Option<String>,
    pub from: Vec<String>,
    pub to: String,
    pub sql: String,
    pub binds: Vec<(String, JsonValue)>,
}

/// The transitions of the model's workflow the caller may make. An exempt caller may make any
/// from its states. Bind names start with `prefix`.
pub async fn workflow_moves(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    prefix: &str,
) -> Result<Vec<Move>, HostError> {
    let Some(rules) = &grant.rules else {
        return Ok(Vec::new());
    };
    let Some(workflow) = &rules.workflow else {
        return Ok(Vec::new());
    };
    let compile =
        |filter: &crate::data_model::Filter, prefix: &str| -> Result<Compiled, HostError> {
            Ok(match &grant.schema {
                Some(schema) => compile_filter(filter, schema.as_ref(), prefix)?,
                None => compile_filter(filter, &Unchecked, prefix)?,
            })
        };
    let mut out = Vec::new();
    if exempt(ctx).await? {
        for (index, transition) in workflow.transitions.iter().enumerate() {
            let from = crate::data_model::Filter::Cmp {
                field: workflow.field.clone(),
                op: crate::data_model::query::Op::In,
                value: JsonValue::Array(
                    transition
                        .from
                        .iter()
                        .cloned()
                        .map(JsonValue::String)
                        .collect(),
                ),
            };
            let Compiled { sql, binds } = compile(&from, &format!("{prefix}{index}x"))?;
            out.push(Move {
                name: transition.name.clone(),
                label: transition.label.clone(),
                from: transition.from.clone(),
                to: transition.to.clone(),
                sql,
                binds,
            });
        }
        return Ok(out);
    }
    let held = &held_roles(ctx).await?;
    let mut values = HashMap::new();
    for name in rules.workflow_variables(&ctx.plugin_name, held) {
        let value = variable(ctx, &name).await?;
        values.insert(name, value);
    }
    for (index, (transition, filter)) in rules
        .available_moves(&ctx.plugin_name, held, &values)?
        .into_iter()
        .enumerate()
    {
        let Compiled { sql, binds } = compile(&filter, &format!("{prefix}{index}x"))?;
        out.push(Move {
            name: transition.name.clone(),
            label: transition.label.clone(),
            from: transition.from.clone(),
            to: transition.to.clone(),
            sql,
            binds,
        });
    }
    Ok(out)
}

/// The fields the caller may not read and may not set, by field name.
pub async fn field_limits(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
) -> Result<(HashSet<String>, HashSet<String>), HostError> {
    let Some(rules) = &grant.rules else {
        return Ok(Default::default());
    };
    if exempt(ctx).await? {
        return Ok(Default::default());
    }
    let owner = grant.rule_owner(&ctx.plugin_name);
    let held = &held_for(ctx, grant).await?;
    Ok((
        rules
            .hidden_fields(owner, held)
            .into_iter()
            .map(str::to_string)
            .collect(),
        rules
            .locked_fields(owner, held)
            .into_iter()
            .map(str::to_string)
            .collect(),
    ))
}

/// Refuse a write that sets a field the caller's roles do not allow them to set.
pub fn check_locked<'a>(
    locked: &HashSet<String>,
    fields: impl IntoIterator<Item = &'a String>,
    model: &str,
) -> Result<(), HostError> {
    let mut refused: Vec<&String> = fields
        .into_iter()
        .filter(|field| locked.contains(*field))
        .collect();
    refused.sort();
    match refused.first() {
        Some(field) => Err(HostError::Denied(format!(
            "you cannot set `{model}.{field}`"
        ))),
        None => Ok(()),
    }
}

/// Refuse a search or summary that looks at a field the caller may not read: it would show what
/// the field holds even though the field itself is hidden.
pub fn check_unreadable<'a>(
    hidden: &HashSet<String>,
    fields: impl IntoIterator<Item = &'a str>,
    model: &str,
) -> Result<(), HostError> {
    match fields.into_iter().find(|field| hidden.contains(*field)) {
        Some(field) => Err(HostError::Denied(format!(
            "you cannot search or summarise `{model}.{field}`"
        ))),
        None => Ok(()),
    }
}

/// A record without the fields the caller may not read.
pub fn strip(hidden: &HashSet<String>, mut record: JsonValue) -> JsonValue {
    if hidden.is_empty() {
        return record;
    }
    if let Some(map) = record.as_object_mut() {
        map.retain(|key, _| !hidden.contains(key));
    }
    record
}

pub fn denied(model: &str, what: &str) -> HostError {
    HostError::Denied(format!("you may not {what} `{model}` records here"))
}

#[cfg(test)]
mod trail_tests {
    use super::trail_markers;

    fn trail(steps: &[&str]) -> Vec<String> {
        steps.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_direct_call_earns_no_marker() {
        assert!(trail_markers("gl", &[]).is_empty());
    }

    #[test]
    fn the_plugins_own_function_earns_via_self_only() {
        assert_eq!(
            trail_markers("gl", &trail(&["gl.post_entry"])),
            vec!["via:self"]
        );
    }

    #[test]
    fn another_plugin_in_the_chain_earns_its_marker_and_the_wildcard() {
        let held = trail_markers("hr", &trail(&["hr_onboarding.start", "hr.hire", "hr.hire"]));
        assert_eq!(held, vec!["via:hr_onboarding", "via:self", "via:*"]);
    }
}
