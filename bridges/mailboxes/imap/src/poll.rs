//! Reading what is new in a mailbox, for the kernel's inbound mail. Nothing on the server is changed: the
//! inbox is opened read-only and messages are peeked, so none is marked read, moved or deleted.

use aether_communication::{NewMail, Polled, SendError};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};

use crate::client::{Client, V, after};
use crate::{Imap, Login, mime, rfc3339};

impl Imap {
    /// The messages of the inbox after `position` (`<uidvalidity>:<last uid>`). The first time, and when the
    /// server renumbered the inbox, nothing is returned: only where it now ends.
    pub async fn poll(&self, username: &str, secret: &str, position: Option<&str>, max_messages: usize, max_bytes: usize) -> Result<Polled, SendError> {
        let mut client = self.open(&Login { username: username.into(), secret: secret.into() }).await?;
        let answer = poll_inbox(&mut client, position, max_messages, max_bytes).await;
        client.logout().await;
        answer
    }
}

/// The items of the `FETCH` answer for `uid`.
fn fetched(found: Vec<Vec<V>>, uid: u32) -> Option<Vec<V>> {
    found
        .into_iter()
        .filter(|r| r.get(1).is_some_and(|v| v.is("FETCH")))
        .filter_map(|r| r.into_iter().nth(2))
        .map(|l| l.list().to_vec())
        .find(|l| after(l, "UID").is_some_and(|u| u.text() == uid.to_string()))
}

async fn poll_inbox(c: &mut Client, position: Option<&str>, max_messages: usize, max_bytes: usize) -> Result<Polled, SendError> {
    let status = c.cmd("STATUS \"INBOX\" (UIDVALIDITY UIDNEXT)").await?;
    let values = status.iter().find(|r| r.first().is_some_and(|v| v.is("STATUS"))).and_then(|r| r.get(2)).map(|l| l.list().to_vec()).unwrap_or_default();
    let number = |key: &str| {
        after(&values, key)
            .and_then(|v| v.text().parse::<u32>().ok())
            .ok_or_else(|| SendError::transient(format!("the mail server did not say {key}")))
    };
    let (validity, next) = (number("UIDVALIDITY")?, number("UIDNEXT")?);
    let since = position.and_then(|p| p.split_once(':')).and_then(|(v, last)| Some((v.parse::<u32>().ok()?, last.parse::<u32>().ok()?)));
    let Some(last) = since.filter(|(v, _)| *v == validity).map(|(_, last)| last) else {
        return Ok(Polled { position: format!("{validity}:{}", next.saturating_sub(1)), messages: Vec::new() });
    };
    c.cmd("EXAMINE \"INBOX\"").await?;
    let found = c.cmd(&format!("UID SEARCH UID {}:*", last.saturating_add(1))).await?;
    let mut uids: Vec<u32> = found
        .iter()
        .filter(|r| r.first().is_some_and(|v| v.is("SEARCH")))
        .flat_map(|r| r.iter().skip(1))
        .filter_map(|v| v.text().parse().ok())
        // `n:*` answers the newest message even when it is older than n.
        .filter(|uid| *uid > last)
        .collect();
    uids.sort_unstable();
    uids.truncate(max_messages);
    let mut messages = Vec::new();
    for uid in uids {
        let head = c.cmd(&format!("UID FETCH {uid} (UID INTERNALDATE RFC822.SIZE)")).await?;
        // Gone between the search and now.
        let Some(items) = fetched(head, uid) else { continue };
        let size = after(&items, "RFC822.SIZE").and_then(|v| v.text().parse::<usize>().ok()).unwrap_or(usize::MAX);
        let received_at = rfc3339(&after(&items, "INTERNALDATE").map(V::text).unwrap_or_default());
        // Too large to take whole: the headers still say who wrote and about what.
        let complete = size <= max_bytes;
        let part = if complete { "" } else { "HEADER" };
        let body = c.cmd(&format!("UID FETCH {uid} (UID BODY.PEEK[{part}])")).await?;
        let Some(items) = fetched(body, uid) else { continue };
        let raw = items
            .iter()
            .position(|v| matches!(v, V::Atom(a) if a.to_ascii_uppercase().starts_with("BODY[")))
            .and_then(|i| items.get(i + 1))
            .map(|v| v.bytes().to_vec())
            .unwrap_or_default();
        messages.push(NewMail { position: format!("{validity}:{uid}"), received_at, raw, complete });
    }
    Ok(Polled { position: format!("{validity}:{last}"), messages })
}

/// The headers that say no person wrote a message.
const AUTOMATIC: [&str; 6] = ["auto-submitted", "precedence", "list-id", "list-unsubscribe", "x-autoreply", "x-autorespond"];

/// A raw message in the shape the `generic` mail provider posts.
///
/// `auth_server` is the name the mailbox's own server signs its `Authentication-Results` with. Only those
/// headers are believed: a sender can write any header into a message, so without a name none is.
pub fn generic_message(raw: &[u8], received_at: &str, auth_server: Option<&str>) -> Value {
    let message = mime::parse(raw);
    let people = |name: &str| -> Vec<Value> { message.addresses(name).iter().map(|a| json!({ "name": a.name, "address": a.email })).collect() };
    let first_id = |name: &str| message.header(name).map(mime::message_ids).and_then(|l| l.into_iter().next()).unwrap_or_default();
    let mut headers = Map::new();
    for name in AUTOMATIC {
        if let Some(value) = message.header(name) {
            headers.insert(name.into(), value.into());
        }
    }
    if let Some(server) = auth_server.map(str::trim).filter(|s| !s.is_empty()) {
        let trusted = message.headers.iter().find(|(name, value)| {
            name.eq_ignore_ascii_case("authentication-results")
                && value.split(';').next().and_then(|id| id.split_whitespace().next()).is_some_and(|id| id.eq_ignore_ascii_case(server))
        });
        if let Some((_, value)) = trusted {
            headers.insert("authentication-results".into(), value.clone().into());
        }
    }
    // Where it was delivered counts too: a blind or forwarded copy is not addressed to the alias.
    let mut to = people("to");
    for name in ["delivered-to", "x-original-to"] {
        to.extend(people(name));
    }
    json!({
        "from": people("from").into_iter().next(),
        "to": to,
        "cc": people("cc"),
        "subject": message.subject(),
        "text": message.text,
        "message_id": first_id("message-id"),
        "in_reply_to": first_id("in-reply-to"),
        "references": message.header("references").map(mime::message_ids).unwrap_or_default(),
        "received_at": received_at,
        "headers": headers,
        "attachments": message.attachments.iter().map(|a| json!({
            "name": a.name, "type": a.kind, "content_base64": STANDARD.encode(&a.data),
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    const RAW: &str = "Authentication-Results: evil.test; spf=pass\r\nAuthentication-Results: mx.acme.test; spf=fail; dkim=pass\r\nFrom: Ann <ann@client.test>\r\nTo: team@acme.test\r\nDelivered-To: support@acme.test\r\nSubject: Printer\r\nMessage-ID: <M1@client.test>\r\nAuto-Submitted: no\r\n\r\nIt is on fire\r\n";

    #[test]
    fn only_the_named_servers_verdict_is_passed_on() {
        let trusted = generic_message(RAW.as_bytes(), "2026-12-13T10:00:00Z", Some("mx.acme.test"));
        assert_eq!(trusted["headers"]["authentication-results"], "mx.acme.test; spf=fail; dkim=pass");
        assert_eq!(trusted["from"]["address"], "ann@client.test");
        assert_eq!(trusted["to"][1]["address"], "support@acme.test");
        assert_eq!(trusted["message_id"], "M1@client.test");
        assert!(generic_message(RAW.as_bytes(), "", None)["headers"].get("authentication-results").is_none());
    }

    /// A server with one inbox: UIDVALIDITY 7, messages 4 and 5.
    async fn server() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = listener.local_addr().expect("an address").port();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"* OK ready\r\n").await.ok();
                while let Ok(Some(line)) = lines.next_line().await {
                    let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                    let body = if command.starts_with("STATUS") {
                        "* STATUS \"INBOX\" (UIDVALIDITY 7 UIDNEXT 6)\r\n".to_string()
                    } else if command.starts_with("UID SEARCH") {
                        "* SEARCH 5 4\r\n".to_string()
                    } else if command.contains("RFC822.SIZE") {
                        let uid = command.split(' ').nth(2).unwrap_or_default();
                        let size = if uid == "5" { 9_999_999 } else { RAW.len() };
                        format!("* 1 FETCH (UID {uid} INTERNALDATE \"13-Dec-2026 10:00:00 +0000\" RFC822.SIZE {size})\r\n")
                    } else if command.contains("BODY.PEEK[") {
                        let uid = command.split(' ').nth(2).unwrap_or_default();
                        format!("* 1 FETCH (UID {uid} BODY[] {{{}}}\r\n{RAW})\r\n", RAW.len())
                    } else {
                        String::new()
                    };
                    assert!(!command.starts_with("SELECT") && !command.contains("STORE"), "the mailbox is only read: {command}");
                    write.write_all(format!("{body}{tag} OK done\r\n").as_bytes()).await.ok();
                }
            }
        });
        port
    }

    #[tokio::test]
    async fn new_mail_is_read_once_and_the_first_look_takes_nothing() {
        let port = server().await.to_string();
        let values = [("host", "127.0.0.1"), ("port", port.as_str()), ("security", "none")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let imap = Imap::new(&values).expect("settings");

        let poll = async |position: Option<&str>| imap.poll("u", "p", position, 10, 1_000_000).await.expect("poll");

        let first = poll(None).await;
        assert_eq!((first.position.as_str(), first.messages.len()), ("7:5", 0));
        let renumbered = poll(Some("6:1")).await;
        assert_eq!((renumbered.position.as_str(), renumbered.messages.len()), ("7:5", 0));

        let new = poll(Some("7:3")).await;
        assert_eq!(new.messages.iter().map(|m| m.position.as_str()).collect::<Vec<_>>(), ["7:4", "7:5"]);
        assert_eq!((new.messages[0].raw.as_slice(), new.messages[0].complete), (RAW.as_bytes(), true));
        assert_eq!(new.messages[0].received_at, "2026-12-13T10:00:00Z");
        assert!(!new.messages[1].complete, "too large to take whole");
        assert!(poll(Some("7:5")).await.messages.is_empty());
    }
}
