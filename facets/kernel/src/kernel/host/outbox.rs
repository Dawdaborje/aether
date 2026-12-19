//! The automation outbox: what a write of a model with automations adds to its own transaction, so a
//! trigger is never lost and a rolled-back write never leaves one.

use std::collections::HashSet;

use serde_json::Value as JsonValue;

use crate::access::audit::Actor;

use super::context::{ModelGrant, PluginHostContext};
use super::db::Extra;
use super::error::HostError;

/// Whether an installed automation watches the table, or its workflow has an approval. Read once per call.
async fn watched(ctx: &PluginHostContext, grant: &ModelGrant) -> Result<bool, HostError> {
    if !super::guard::approval_targets(grant).is_empty() {
        return Ok(true);
    }
    let tables = ctx
        .automated
        .get_or_try_init(|| async {
            let mut response = ctx
                .db
                .query("SELECT VALUE model_table FROM automation_definitions WHERE active = true;")
                .await?
                .check()?;
            let tables: Vec<String> = response.take(0)?;
            Ok::<_, HostError>(tables.into_iter().collect::<HashSet<_>>())
        })
        .await?;
    Ok(tables.contains(&grant.table))
}

/// Add the outbox row of one written record to the write's statements. Called after every other
/// statement is in place, so the row sees the record as the write leaves it.
pub(super) async fn add(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    operation: &str,
    extra: &mut Extra,
    binds: &mut Vec<(String, JsonValue)>,
) -> Result<(), HostError> {
    if !watched(ctx, grant).await? {
        return Ok(());
    }
    let (depth, chain) = match &ctx.audit.actor {
        Actor::Automation(run) => (run.depth, run.chain.clone()),
        _ => (0, Vec::new()),
    };
    binds.push(("__ob_depth".into(), depth.into()));
    binds.push(("__ob_chain".into(), chain.into()));
    // The shared database holds every organization's rows: each drains its own.
    binds.push(("__ob_org".into(), ctx.database.clone().into()));
    let row = |op: &str, before: &str, after: &str, changed: &str| {
        format!(
            "CREATE automation_outbox SET model = $__table, record = <string> $rows[0].id, op = '{op}', \
             record_before = {before}, record_after = {after}, changed = {changed}, \
             actor = $__audit_actor_id, on_behalf_of = $__audit_on_behalf_of ?? $__audit_actor_id, \
             depth = $__ob_depth, chain = $__ob_chain, org = $__ob_org, request_id = $__audit_request"
        )
    };
    let after = "LET $__ob_a = (SELECT * FROM ONLY $rows[0].id);";
    match operation {
        "create" => {
            extra.history_after.push(after.into());
            extra.history_after.push(format!("{};", row("create", "NONE", "$__ob_a", "[]")));
        }
        "update" => {
            extra
                .history_before
                .push("LET $__ob_b = (SELECT * FROM ONLY type::record($__table, $__key));".into());
            extra.history_after.push(after.into());
            extra.history_after.push(
                "LET $__ob_changed = array::filter(array::complement(array::union(\
                 object::keys($__ob_a ?? {}), object::keys($__ob_b ?? {})), ['id']), \
                 |$k| $__ob_b[$k] != $__ob_a[$k]);"
                    .into(),
            );
            extra.history_after.push(format!(
                "IF array::len($__ob_changed) > 0 {{ {} }};",
                row("update", "$__ob_b", "$__ob_a", "$__ob_changed")
            ));
        }
        "delete" => {
            // The deleted row is the write's own result (`RETURN BEFORE`).
            extra.history_after.push(format!(
                "IF $rows[0] != NONE {{ {} }};",
                row("delete", "$rows[0]", "NONE", "[]")
            ));
        }
        _ => {}
    }
    Ok(())
}
