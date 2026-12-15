//! `mail::thread`: the token that ties mail to one record (see `docs/architecture/inbound_mail.md`).
//!
//! A plugin that sends mail about a record puts the address this answers in `Reply-To`; a reply then comes back
//! to the kernel, which finds the record by the token and appends the reply to its chatter.
//!
//! | Command | Does |
//! |---|---|
//! | `mail::reply { model, record, to, subject, body, alias }` | queue an email whose `Reply-To` is the record's address, so the answer lands in its chatter; `{ sent }` |
//! | `mail::unmatched { limit? }` | the mail that matched no route, newest first |
//! | `mail::routes` | the plugin's own aliases: `{ receiving, routes: [{ alias, function, model, address, last_received_at }] }` |
//! | `mail::assign { key, alias }` | hand a message of the unmatched queue to one of the plugin's **own** aliases; `{ assigned }` |
//! | `mail::thread { model, record, alias? }` | `{ token, reply_to? }`: the record's token, made on first use; `reply_to` when `alias` and the organization's `mail.inbound.domain` are set |
//!
//! Each needs its capability in `capabilities` (`routes` and `assign` share `mail::manage`); `thread` and `reply`
//! also need read access to the record (the same checks as `db::get`).

use serde::Deserialize;
use serde_json::{Value as JsonValue, json};

use super::context::PluginHostContext;
use super::db::{db_get, parse_req, require_model};
use super::error::HostError;
use crate::mail::{handover, thread};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThreadRequest {
    model: String,
    record: String,
    #[serde(default)]
    alias: Option<String>,
}

pub async fn mail_thread(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("mail::thread")?;
    thread_of(ctx, payload).await
}

async fn thread_of(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    let req: ThreadRequest = parse_req(payload)?;
    let grant = require_model(ctx, &req.model, false)?;
    // The id as the chatter keeps it: without the table.
    let key = req.record.rsplit(':').next().unwrap_or_default().to_string();
    if key.is_empty() {
        return Err(HostError::InvalidPayload("`record` is the id of a record".into()));
    }
    // Whoever may not read the record gets the same answer as for one that does not exist.
    let found = db_get(ctx, &json!({ "model": req.model, "id": req.record })).await?;
    if found.is_null() || found.get("data").is_some_and(JsonValue::is_null) {
        return Err(HostError::Message("that record does not exist".into()));
    }
    let token = thread::ensure(&ctx.db, &ctx.plugin_name, &grant.table, &key).await?;
    let mut answer = json!({ "token": token });
    if let Some(alias) = req.alias.filter(|a| !a.is_empty()) {
        if !alias.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' || c == '.') {
            return Err(HostError::InvalidPayload("`alias` is lower-case letters, digits, `.`, `_` and `-`".into()));
        }
        let settings = super::settings_read::effective_settings(ctx, &["mail.inbound.domain"]).await;
        if let Some(domain) = settings.get("mail.inbound.domain").and_then(JsonValue::as_str).map(str::trim).filter(|d| !d.is_empty()) {
            answer["reply_to"] = json!(thread::reply_address(&alias, &token, &domain.to_ascii_lowercase()));
        }
    }
    Ok(answer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyRequest {
    model: String,
    record: String,
    to: String,
    subject: String,
    body: String,
    alias: String,
}

/// `mail::reply`: send `body` to `to` with a `Reply-To` that brings the answer back to the record.
pub async fn mail_reply(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("mail::reply")?;
    let req: ReplyRequest = parse_req(payload)?;
    let to = req.to.trim().to_string();
    if !to.contains('@') || to.chars().any(char::is_whitespace) || req.subject.trim().is_empty() || req.body.trim().is_empty() {
        return Err(HostError::InvalidPayload("`to` is an address, `subject` and `body` are not empty".into()));
    }
    let thread = thread_of(ctx, &json!({ "model": req.model, "record": req.record, "alias": req.alias })).await?;
    let Some(reply_to) = thread.get("reply_to").and_then(JsonValue::as_str).map(str::to_string) else {
        return Err(HostError::Message("the organization has no inbound mail domain (`mail.inbound.domain`)".into()));
    };
    let html = format!("<p>{}</p>", req.body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>"));
    let sent = super::org::queue_email_with(ctx, &to, Some(reply_to), req.subject.trim(), &req.body, &html).await;
    match sent.email_error {
        Some(error) => Err(HostError::Message(error)),
        None => Ok(json!({ "sent": sent.email_sent })),
    }
}

/// `mail::unmatched { limit? }`: mail that matched no route, newest first (an administrator's queue).
pub async fn mail_unmatched(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("mail::unmatched")?;
    let limit = payload.get("limit").and_then(JsonValue::as_u64).unwrap_or(50).clamp(1, 200);
    let mut response = ctx
        .db
        .query(format!(
            "SELECT meta::id(id) AS key, message_id, sender, subject, reason, received_at, \
             string::slice(message.text ?? '', 0, 300) AS preview \
             FROM inbound_messages WHERE status = 'unmatched' ORDER BY received_at DESC LIMIT {limit};"
        ))
        .await
        .map_err(|e| HostError::Message(e.to_string()))?
        .check()
        .map_err(|e| HostError::Message(e.to_string()))?;
    let rows: Vec<JsonValue> = response.take(0).map_err(|e| HostError::Message(e.to_string()))?;
    Ok(json!({ "messages": rows }))
}

fn database(error: surrealdb::Error) -> HostError {
    HostError::Message(error.to_string())
}

/// `mail::routes`: what the calling plugin's `[[mail_routes]]` amount to for this organization.
pub async fn mail_routes(ctx: &PluginHostContext) -> Result<JsonValue, HostError> {
    ctx.require_cap("mail::manage")?;
    let settings = super::settings_read::effective_settings(ctx, &["mail.inbound.domain"]).await;
    let domain = settings.get("mail.inbound.domain").and_then(JsonValue::as_str).map(str::trim).filter(|d| !d.is_empty()).map(str::to_ascii_lowercase);
    // Mail arrives from a provider (the intake is on) or from the mailbox the server reads.
    let mut found = ctx
        .db
        .query("SELECT VALUE enabled FROM mail_inbox WHERE secret != NONE LIMIT 1; SELECT VALUE s_value FROM settings_items WHERE s_key = 'mail.inbox.type' LIMIT 1;")
        .await
        .map_err(database)?
        .check()
        .map_err(database)?;
    let intake: Vec<bool> = found.take(0).map_err(database)?;
    let mailbox: Vec<JsonValue> = found.take(1).map_err(database)?;
    let receiving = intake.first() == Some(&true) || mailbox.first().and_then(JsonValue::as_str).is_some_and(|kind| !kind.trim().is_empty());
    let mut routes = Vec::new();
    for route in &ctx.mail_routes {
        let mut last = ctx
            .db
            .query("SELECT received_at FROM inbound_messages WHERE plugin = $p AND alias = $a ORDER BY received_at DESC LIMIT 1;")
            .bind(("p", ctx.plugin_name.clone()))
            .bind(("a", route.alias.clone()))
            .await
            .map_err(database)?
            .check()
            .map_err(database)?;
        let rows: Vec<JsonValue> = last.take(0).map_err(database)?;
        routes.push(json!({
            "alias": route.alias,
            "function": route.function,
            "model": route.model,
            "address": domain.as_ref().map(|domain| format!("{}@{domain}", route.alias)),
            "last_received_at": rows.first().and_then(|row| row.get("received_at")),
        }));
    }
    Ok(json!({ "receiving": receiving, "routes": routes }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignRequest {
    key: String,
    alias: String,
}

/// `mail::assign`: hand an unmatched message to one of the calling plugin's aliases.
pub async fn mail_assign(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("mail::manage")?;
    let req: AssignRequest = parse_req(payload)?;
    if req.key.is_empty() || !req.key.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(HostError::InvalidPayload("`key` is a message's key from `mail::unmatched`".into()));
    }
    let Some(route) = ctx.mail_routes.iter().find(|route| route.alias == req.alias) else {
        return Err(HostError::InvalidPayload(format!("this plugin declares no `{}` alias", req.alias)));
    };
    if ctx.dry_run {
        return Ok(json!({ "assigned": true }));
    }
    let services = ctx.services.as_ref();
    let to = handover::Route { plugin: &ctx.plugin_name, alias: &route.alias, function: &route.function, model: route.model.as_deref() };
    handover::hand_over(services.and_then(|s| s.core.as_ref()), &ctx.db, &req.key, to).await.map_err(HostError::Message)?;
    if let Some(scheduler) = services.and_then(|s| s.scheduler.as_ref()) {
        scheduler.wake(&ctx.database);
    }
    Ok(json!({ "assigned": true }))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::dummy_ctx;
    use super::*;

    #[tokio::test]
    async fn a_reply_needs_its_capability_and_a_real_message() {
        let body = json!({ "model": "t", "record": "t:1", "to": "ada@acme.io", "subject": "Re", "body": "Hi", "alias": "support" });
        assert!(mail_reply(&dummy_ctx(&[]), &body).await.is_err(), "no capability");
        for bad in [json!({ "to": "nobody" }), json!({ "subject": " " }), json!({ "body": "" })] {
            let mut request = body.clone();
            request.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
            let error = mail_reply(&dummy_ctx(&["mail::reply"]), &request).await.unwrap_err();
            assert!(matches!(error, HostError::InvalidPayload(_)), "{error}");
        }
        assert!(mail_unmatched(&dummy_ctx(&[]), &json!({})).await.is_err(), "no capability");
    }

    #[tokio::test]
    async fn routes_and_assign_need_mail_manage_and_an_alias_of_ones_own() {
        let body = json!({ "key": "abc123", "alias": "support" });
        assert!(mail_routes(&dummy_ctx(&[])).await.is_err(), "no capability");
        assert!(mail_assign(&dummy_ctx(&[]), &body).await.is_err(), "no capability");
        let error = mail_assign(&dummy_ctx(&["mail::manage"]), &body).await.unwrap_err();
        assert!(matches!(error, HostError::InvalidPayload(_)), "another plugin's alias: {error}");
        let error = mail_assign(&dummy_ctx(&["mail::manage"]), &json!({ "key": "a b", "alias": "support" })).await.unwrap_err();
        assert!(matches!(error, HostError::InvalidPayload(_)), "{error}");
    }
}
