//! `overlay::get`, `overlay::apply` and `overlay::revert`: a plugin (a migration tool, a setup
//! wizard) reads and publishes the organization's overlays. The work is the editor's own
//! ([`super::context::OverlayHandle`]): the same checks, versions, audit and cache drops.

use serde_json::Value as JsonValue;

use super::context::PluginHostContext;
use super::error::HostError;

const MAX_REASON: usize = 200;

fn text<'a>(payload: &'a JsonValue, key: &str) -> Result<&'a str, HostError> {
    payload
        .get(key)
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| HostError::InvalidPayload(format!("`{key}` is required")))
}

fn reason(payload: &JsonValue) -> Option<String> {
    payload
        .get("reason")
        .and_then(JsonValue::as_str)
        .map(|reason| reason.trim().chars().take(MAX_REASON).collect::<String>())
        .filter(|reason| !reason.is_empty())
}

fn handle(
    ctx: &PluginHostContext,
) -> Result<std::sync::Arc<dyn super::context::OverlayHandle>, HostError> {
    ctx.services()?
        .overlays
        .clone()
        .ok_or_else(|| HostError::Message("overlays are not available here".into()))
}

/// `{ page }` → `{ overlays: [{ id, roles, sort, version, document }] }`.
pub async fn get(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("overlay::read")?;
    let page = text(payload, "page")?;
    handle(ctx)?
        .get(&ctx.database, page)
        .await
        .map_err(HostError::Message)
}

/// `{ overlay, document?, reason? }`: publish `document`, or the overlay's draft when it is absent.
pub async fn apply(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("overlay::manage")?;
    let overlay = text(payload, "overlay")?;
    let document = payload.get("document").filter(|value| !value.is_null()).cloned();
    handle(ctx)?
        .apply(
            &ctx.database,
            &ctx.audit.actor,
            &ctx.audit.request_id,
            overlay,
            document,
            reason(payload),
        )
        .await
        .map_err(HostError::Message)
}

/// `{ overlay, version, reason? }`: publish an earlier version again (0 is "no changes").
pub async fn revert(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("overlay::manage")?;
    let overlay = text(payload, "overlay")?;
    let version = payload
        .get("version")
        .and_then(JsonValue::as_i64)
        .filter(|version| *version >= 0)
        .ok_or_else(|| HostError::InvalidPayload("`version` is a number, 0 or more".into()))?;
    handle(ctx)?
        .revert(
            &ctx.database,
            &ctx.audit.actor,
            &ctx.audit.request_id,
            overlay,
            version,
            reason(payload),
        )
        .await
        .map_err(HostError::Message)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::super::context::OverlayHandle;
    use super::super::test_support::{dummy_ctx, in_memory_media, with_services};
    use super::*;
    use crate::access::audit::Actor;

    /// Records what the commands hand over.
    #[derive(Default)]
    struct Recorder {
        calls: Mutex<Vec<JsonValue>>,
    }

    #[async_trait::async_trait]
    impl OverlayHandle for Recorder {
        async fn get(&self, org: &str, page: &str) -> Result<JsonValue, String> {
            self.calls.lock().unwrap().push(json!({ "get": [org, page] }));
            Ok(json!({ "overlays": [] }))
        }
        async fn apply(
            &self,
            org: &str,
            actor: &Actor,
            _request_id: &str,
            overlay: &str,
            document: Option<JsonValue>,
            reason: Option<String>,
        ) -> Result<JsonValue, String> {
            self.calls.lock().unwrap().push(
                json!({ "apply": [org, actor.kind(), overlay, document, reason] }),
            );
            Ok(json!({ "ok": true, "version": 2 }))
        }
        async fn revert(
            &self,
            _org: &str,
            _actor: &Actor,
            _request_id: &str,
            overlay: &str,
            version: i64,
            _reason: Option<String>,
        ) -> Result<JsonValue, String> {
            self.calls.lock().unwrap().push(json!({ "revert": [overlay, version] }));
            Err("no such version".into())
        }
    }

    fn ctx_with(caps: &[&str], recorder: Arc<Recorder>) -> PluginHostContext {
        let mut ctx = with_services(dummy_ctx(caps), in_memory_media());
        ctx.services.as_mut().unwrap().overlays = Some(recorder);
        ctx
    }

    #[tokio::test]
    async fn each_command_needs_its_capability() {
        let recorder = Arc::new(Recorder::default());
        let ctx = ctx_with(&["overlay::read"], recorder.clone());
        assert!(get(&ctx, &json!({ "page": "/crm/deals" })).await.is_ok());
        let refused = apply(&ctx, &json!({ "overlay": "a" })).await.unwrap_err();
        assert!(matches!(refused, HostError::Capability(_)), "{refused:?}");
        let refused = revert(&ctx, &json!({ "overlay": "a", "version": 1 })).await.unwrap_err();
        assert!(matches!(refused, HostError::Capability(_)), "{refused:?}");
        assert_eq!(recorder.calls.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn payloads_are_checked_and_passed_on() {
        let recorder = Arc::new(Recorder::default());
        let ctx = ctx_with(&["overlay::read", "overlay::manage"], recorder.clone());
        assert!(matches!(get(&ctx, &json!({})).await, Err(HostError::InvalidPayload(_))));
        assert!(matches!(
            revert(&ctx, &json!({ "overlay": "a", "version": -1 })).await,
            Err(HostError::InvalidPayload(_))
        ));
        let document = json!({ "schema_version": 1, "ops": [] });
        let reply = apply(
            &ctx,
            &json!({ "overlay": "deals", "document": document, "reason": "  setup  " }),
        )
        .await
        .unwrap();
        assert_eq!(reply["version"], 2);
        // A refusal from the editor's code comes back as the command's error.
        let refused = revert(&ctx, &json!({ "overlay": "deals", "version": 3 })).await.unwrap_err();
        assert!(refused.to_string().contains("no such version"), "{refused}");
        let calls = recorder.calls.lock().unwrap();
        assert_eq!(
            calls[0],
            json!({ "apply": ["core", "anonymous", "deals", { "schema_version": 1, "ops": [] }, "setup"] })
        );
        assert_eq!(calls[1], json!({ "revert": ["deals", 3] }));
    }

    #[tokio::test]
    async fn without_the_http_layer_the_commands_say_so() {
        let ctx = with_services(dummy_ctx(&["overlay::read"]), in_memory_media());
        let refused = get(&ctx, &json!({ "page": "/x" })).await.unwrap_err();
        assert!(refused.to_string().contains("not available"), "{refused}");
    }
}
