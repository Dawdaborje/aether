//! The organization's mailbox, read by the server: what is new in it goes the same way as mail a provider
//! posts (see [`super::service::accept`]). Read only: nothing on the mail server is changed.
//!
//! The login (`mail.inbox.*`) is read from the organization's **own** settings only, so a global value can
//! never make every organization read the same mailbox. The server's address is the mailbox bridge's
//! (`bridge.imap.*` or `bridge.jmap.*`).

use std::time::Duration;

use aether_kernel::bridges;
use serde_json::Value;

use super::{message, service};
use crate::application::settings::{Scope, get_setting_plain_in};
use crate::state::{AppState, Db};

/// How often each organization's mailbox is looked at.
const EVERY: Duration = Duration::from_secs(60);
/// Longest one look may take.
const TIMEOUT: Duration = Duration::from_secs(120);
/// Messages taken in one look; the rest follow in the next.
const BATCH: usize = 20;

struct Mailbox {
    kind: String,
    username: String,
    password: String,
    auth_server: Option<String>,
}

async fn configured(state: &AppState, org: &str) -> Result<Option<Mailbox>, String> {
    let org_ref = crate::chatter::org_ref(org);
    let get = async |key: &str| {
        get_setting_plain_in(state, key, Scope::Org(&org_ref))
            .await
            .map(|v| v.and_then(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()))
            .map_err(|e| format!("`{key}` could not be read: {e}"))
    };
    let Some(kind) = get("mail.inbox.type").await? else { return Ok(None) };
    let (Some(username), Some(password)) = (get("mail.inbox.username").await?, get("mail.inbox.password").await?) else {
        return Err("`mail.inbox.username` and `mail.inbox.password` are not both set".into());
    };
    Ok(Some(Mailbox { kind: kind.to_ascii_lowercase(), username, password, auth_server: get("mail.inbox.auth_server").await? }))
}

/// Remember where a mailbox was read to, or why it could not be.
async fn remember(db: &Db, mailbox: &str, position: Option<&str>, error: Option<&str>) -> Result<(), String> {
    let set = if position.is_some() { "position = $position, " } else { "" };
    db.query(format!("UPSERT inbound_cursors SET mailbox = $mailbox, {set}error = $error, checked_at = time::now() WHERE mailbox = $mailbox;"))
        .bind(("mailbox", mailbox.to_string()))
        .bind(("position", position.map(str::to_string)))
        .bind(("error", error.map(str::to_string)))
        .await
        .and_then(|r| r.check())
        .map(|_| ())
        .map_err(|e| format!("database error: {e}"))
}

/// One look at `org`'s mailbox; `Ok(0)` when it has none. The number of messages handled.
pub async fn poll(state: &AppState, org: &str, db: &Db) -> Result<usize, String> {
    let Some(mailbox) = configured(state, org).await? else { return Ok(0) };
    let Some((spec, _)) = bridges::find(&mailbox.kind) else {
        return Err(format!("`mail.inbox.type` is `{}`; use imap or jmap", mailbox.kind));
    };
    let values = crate::messaging::resolve_values(state, &crate::chatter::org_ref(org), spec).await.map_err(|e| e.message)?;
    // Another server or login is another mailbox, with its own position.
    let server = values.get("host").or_else(|| values.get("session_url")).map(String::as_str).unwrap_or_default();
    let name = format!("{}:{}@{server}", mailbox.kind, mailbox.username);

    let mut found = db
        // A failed login is not repeated every minute: that locks accounts.
        .query("SELECT position, (error != NONE AND checked_at > time::now() - 15m) AS wait FROM inbound_cursors WHERE mailbox = $mailbox;")
        .bind(("mailbox", name.clone()))
        .await
        .and_then(|r| r.check())
        .map_err(|e| format!("database error: {e}"))?;
    let row = found.take::<Vec<Value>>(0).map_err(|e| format!("database error: {e}"))?.into_iter().next().unwrap_or_default();
    if row["wait"].as_bool() == Some(true) {
        return Ok(0);
    }
    let position = row["position"].as_str();

    let look = bridges::poll_mailbox(&mailbox.kind, &values, &mailbox.username, &mailbox.password, position, BATCH, super::api::MAX_BODY_BYTES);
    let polled = match tokio::time::timeout(TIMEOUT, look).await {
        Ok(Ok(polled)) => polled,
        Ok(Err(error)) => {
            remember(db, &name, None, Some(&error.message)).await?;
            return Err(error.message);
        }
        Err(_) => {
            remember(db, &name, None, Some("the mail server took too long")).await?;
            return Err("the mail server took too long".into());
        }
    };
    if polled.messages.is_empty() {
        remember(db, &name, Some(&polled.position), None).await?;
        return Ok(0);
    }
    let handled = polled.messages.len();
    for mail in polled.messages {
        let mut json = bridges::mailbox_message(&mail, mailbox.auth_server.as_deref());
        if json["message_id"].as_str().is_none_or(str::is_empty) {
            json["message_id"] = format!("{}.{name}", mail.position).into();
        }
        match message::parse("generic", &json) {
            // An error here leaves the position where it is, so the message is read again.
            Ok(parsed) => {
                service::accept(state, org, db, parsed).await?;
            }
            Err(error) => log::warn!("{org}: a message in the mailbox could not be read and was passed over: {error}"),
        }
        remember(db, &name, Some(&mail.position), None).await?;
    }
    Ok(handled)
}

/// Look at every organization's mailbox. Returns the task so shutdown can stop it.
pub fn spawn(state: &AppState) -> tokio::task::JoinHandle<()> {
    let state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            if let Ok(organizations) = crate::access::org_databases::list_cached(&state).await {
                for org in organizations {
                    let Ok(db) = state.org(&org).await else { continue };
                    if let Err(error) = poll(&state, &org, &db).await {
                        log::warn!("{org}: the inbound mailbox could not be read: {error}");
                    }
                }
            }
            tokio::time::sleep(EVERY).await;
        }
    })
}
