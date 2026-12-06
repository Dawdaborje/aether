//! `mail::thread`: the token that ties mail to one record (see `docs/architecture/inbound_mail.md`).
//!
//! A plugin that sends mail about a record puts the address this answers in `Reply-To`; a reply then comes back
//! to the kernel, which finds the record by the token and appends the reply to its chatter.
//!
//! | Command | Does |
//! |---|---|
//! | `mail::reply { model, record, to, subject, body, alias }` | queue an email whose `Reply-To` is the record's address, so the answer lands in its chatter; `{ sent }` |
//! | `mail::unmatched { limit? }` | the mail that matched no route, newest first |
//! | `mail::thread { model, record, alias? }` | `{ token, reply_to? }`: the record's token, made on first use; `reply_to` when `alias` and the organization's `mail.inbound.domain` are set |
//!
//! Needs `mail::thread` in `capabilities`, and read access to the record (the same checks as `db::get`).

use serde::Deserialize;
use serde_json::{Value as JsonValue, json};

use super::context::PluginHostContext;
use super::db::{db_get, parse_req, require_model};
use super::error::HostError;
use crate::mail::thread;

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
}
