//! `webhooks::*`: a plugin manages the subscriptions it made, to its own events only (see
//! `docs/architecture/api_and_webhooks.md`). A webhook sends data out of the organization, so a
//! plugin can send what it emits itself and marks with `webhook` in `[[events]]`, and nothing else.

use serde_json::{Value, json};

use super::context::PluginHostContext;
use super::error::HostError;
use crate::webhooks::{self, MAX_EVENTS_PER_SUBSCRIPTION, NewSubscription, WebhookError};

const CAPABILITY: &str = "webhooks::manage";

fn database(error: surrealdb::Error) -> HostError {
    HostError::Message(format!("database error: {error}"))
}

fn text<'a>(payload: &'a Value, key: &str) -> Result<&'a str, HostError> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| HostError::InvalidPayload(format!("`{key}` is required")))
}

/// The full names of the events asked for, each one an event of this plugin that may leave.
fn own_events(ctx: &PluginHostContext, payload: &Value) -> Result<Vec<String>, HostError> {
    let names = payload
        .get("events")
        .and_then(Value::as_array)
        .filter(|list| !list.is_empty() && list.len() <= MAX_EVENTS_PER_SUBSCRIPTION)
        .ok_or_else(|| HostError::InvalidPayload(format!("name 1 to {MAX_EVENTS_PER_SUBSCRIPTION} events")))?;
    names
        .iter()
        .map(|name| match name.as_str() {
            Some(name) if ctx.webhook_events.contains_key(name) => Ok(format!("{}.{name}", ctx.plugin_name)),
            _ => Err(HostError::InvalidPayload(format!(
                "{name} is not an event of this plugin that webhooks may send (`webhook` in `[[events]]`)"
            ))),
        })
        .collect()
}

pub async fn subscribe(ctx: &PluginHostContext, payload: &Value) -> Result<Value, HostError> {
    ctx.require_cap(CAPABILITY)?;
    let events = own_events(ctx, payload)?;
    let (name, url) = (text(payload, "name")?, text(payload, "url")?);
    let services = ctx.services()?;
    let secrets = services
        .secrets
        .as_ref()
        .ok_or_else(|| HostError::Message("this server has no key for secrets".into()))?;
    let allow_http = webhooks::setting(&ctx.db, services.core.as_ref(), "webhooks.allow_http").await
        == Some(Value::Bool(true));
    let new = NewSubscription {
        name,
        url,
        events: &events,
        conditions: payload.get("conditions"),
        created_by: &format!("plugin:{}", ctx.plugin_name),
        plugin: Some(&ctx.plugin_name),
    };
    let (id, secret) = webhooks::create_subscription(&ctx.db, secrets, allow_http, new)
        .await
        .map_err(|error| match error {
            WebhookError::Invalid(message) => HostError::InvalidPayload(message),
            WebhookError::Database(error) => database(error),
        })?;
    log::info!("{} webhook `{}` made by the plugin {}", ctx.database, name.trim(), ctx.plugin_name);
    Ok(json!({ "id": id, "secret": secret }))
}

/// Remove one of the plugin's own subscriptions; `removed` is false when it has none with this id.
pub async fn unsubscribe(ctx: &PluginHostContext, payload: &Value) -> Result<Value, HostError> {
    ctx.require_cap(CAPABILITY)?;
    let mut response = ctx
        .db
        .query(
            "SELECT VALUE <string> record::id(id) FROM \
             (DELETE type::record('webhook_subscriptions', $id) WHERE plugin = $plugin RETURN BEFORE);",
        )
        .bind(("id", text(payload, "id")?.to_string()))
        .bind(("plugin", ctx.plugin_name.clone()))
        .await
        .and_then(|r| r.check())
        .map_err(database)?;
    let done: Vec<Value> = response.take(0).map_err(database)?;
    Ok(json!({ "removed": !done.is_empty() }))
}

pub async fn list(ctx: &PluginHostContext) -> Result<Value, HostError> {
    ctx.require_cap(CAPABILITY)?;
    let mut response = ctx
        .db
        .query(
            "SELECT *, <string> record::id(id) AS id FROM webhook_subscriptions WHERE plugin = $plugin ORDER BY created_at;",
        )
        .bind(("plugin", ctx.plugin_name.clone()))
        .await
        .and_then(|r| r.check())
        .map_err(database)?;
    let rows: Vec<Value> = response.take(0).map_err(database)?;
    Ok(json!({ "subscriptions": rows.iter().map(webhooks::shown).collect::<Vec<_>>() }))
}

pub async fn deliveries(ctx: &PluginHostContext, payload: &Value) -> Result<Value, HostError> {
    ctx.require_cap(CAPABILITY)?;
    let id = text(payload, "id")?;
    let mut response = ctx
        .db
        .query(
            "SELECT VALUE <string> record::id(id) FROM webhook_subscriptions \
             WHERE id = type::record('webhook_subscriptions', $id) AND plugin = $plugin;",
        )
        .bind(("id", id.to_string()))
        .bind(("plugin", ctx.plugin_name.clone()))
        .await
        .and_then(|r| r.check())
        .map_err(database)?;
    let own: Vec<String> = response.take(0).map_err(database)?;
    if own.is_empty() {
        return Err(HostError::Message("this plugin has no such webhook".into()));
    }
    let limit = payload.get("limit").and_then(Value::as_u64).unwrap_or(50);
    let rows = webhooks::delivery_log(&ctx.db, id, u32::try_from(limit).unwrap_or(u32::MAX))
        .await
        .map_err(database)?;
    Ok(json!({ "deliveries": rows }))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::kernel::host::test_support::dummy_ctx;

    fn ctx() -> PluginHostContext {
        dummy_ctx(&[CAPABILITY]).with_webhook_events(HashMap::from([("lead_won".to_string(), vec!["id".to_string()])]))
    }

    #[test]
    fn only_the_plugins_own_webhook_events_can_be_subscribed() {
        let ctx = ctx();
        let full = own_events(&ctx, &json!({ "events": ["lead_won"] })).expect("its own event");
        assert_eq!(full, [format!("{}.lead_won", ctx.plugin_name)]);
        for events in [
            json!([]),
            json!(["lead_lost"]),
            json!(["other.lead_won"]),
            json!([format!("{}.lead_won", ctx.plugin_name)]),
            json!([1]),
        ] {
            assert!(own_events(&ctx, &json!({ "events": events })).is_err(), "{events}");
        }
    }

    #[tokio::test]
    async fn every_command_needs_the_capability() {
        let plain = dummy_ctx(&[]);
        let none = json!({});
        assert!(matches!(subscribe(&plain, &none).await, Err(HostError::Capability(_))));
        assert!(matches!(unsubscribe(&plain, &none).await, Err(HostError::Capability(_))));
        assert!(matches!(list(&plain).await, Err(HostError::Capability(_))));
        assert!(matches!(deliveries(&plain, &none).await, Err(HostError::Capability(_))));
    }
}
