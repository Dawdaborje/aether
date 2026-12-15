//! Reading what is new in a mailbox, for the kernel's inbound mail. Nothing on the server is changed.

use aether_communication::{NewMail, Polled, SendError};
use serde_json::{Value, json};

use crate::{Jmap, Login, Session, answer, client, fill, network, refused};

/// Where an empty inbox starts: everything that arrives later is new.
const BEGINNING: &str = "1970-01-01T00:00:00Z";

impl Jmap {
    /// The messages of the inbox after `position` (`<receivedAt> <id>`). The first time, nothing is returned:
    /// only where the inbox now ends.
    pub async fn poll(&self, username: &str, secret: &str, position: Option<&str>, max_messages: usize, max_bytes: usize) -> Result<Polled, SendError> {
        let login = Login { username: username.into(), secret: secret.into() };
        let http = client()?;
        let session = self.session(&http, &login).await?;
        let acc = session.account.clone();
        let boxes = self.invoke(&http, &login, &session, vec![json!(["Mailbox/get", { "accountId": acc, "properties": ["id", "role"] }, "m"])]).await?;
        let inbox = answer(&boxes, "m")?["list"]
            .as_array()
            .and_then(|l| l.iter().find(|m| m["role"].as_str() == Some("inbox")))
            .and_then(|m| m["id"].as_str().map(str::to_string))
            .ok_or_else(|| SendError::permanent("this mailbox has no inbox"))?;

        let since = position.map(|p| p.split_once(' ').unwrap_or((p, "")));
        let mut filter = json!({ "inMailbox": inbox });
        if let Some((at, _)) = since {
            filter["after"] = json!(at);
        }
        // `after` includes the last message handled, so one more is asked for.
        let limit = if since.is_some() { max_messages + 1 } else { 1 };
        let found = self
            .invoke(&http, &login, &session, vec![
                json!(["Email/query", { "accountId": acc, "filter": filter, "sort": [{ "property": "receivedAt", "isAscending": since.is_some() }], "limit": limit }, "q"]),
                json!(["Email/get", { "accountId": acc, "#ids": { "resultOf": "q", "name": "Email/query", "path": "/ids" }, "properties": ["id", "blobId", "receivedAt", "size", "headers"] }, "g"]),
            ])
            .await?;
        let mut rows: Vec<Value> = answer(&found, "g")?["list"].as_array().cloned().unwrap_or_default();
        let at = |m: &Value| format!("{} {}", m["receivedAt"].as_str().unwrap_or_default(), m["id"].as_str().unwrap_or_default());
        let Some((_, last_id)) = since else {
            return Ok(Polled { position: rows.first().map_or_else(|| BEGINNING.to_string(), at), messages: Vec::new() });
        };
        rows.retain(|m| m["id"].as_str() != Some(last_id));
        rows.sort_by(|a, b| a["receivedAt"].as_str().cmp(&b["receivedAt"].as_str()));
        rows.truncate(max_messages);

        let mut messages = Vec::new();
        for row in rows {
            let complete = row["size"].as_u64().is_some_and(|size| size as usize <= max_bytes);
            let raw = if complete { self.download(&http, &login, &session, &row).await? } else { header_bytes(&row) };
            let received_at = row["receivedAt"].as_str().unwrap_or_default().to_string();
            messages.push(NewMail { position: at(&row), received_at, raw, complete });
        }
        // shortcut: more than `max_messages` mails with the same arrival second would stall here; page by id if it happens.
        Ok(Polled { position: position.unwrap_or(BEGINNING).to_string(), messages })
    }

    /// The whole message as it arrived.
    async fn download(&self, http: &reqwest::Client, login: &Login, session: &Session, row: &Value) -> Result<Vec<u8>, SendError> {
        let blob = row["blobId"].as_str().unwrap_or_default();
        if session.download_url.is_empty() || blob.is_empty() {
            return Err(SendError::permanent("the mail server offers no downloads"));
        }
        let url = fill(&session.download_url, &[("accountId", &session.account), ("blobId", blob), ("name", "message.eml"), ("type", "message/rfc822")]);
        let response = http.get(url).basic_auth(&login.username, Some(&login.secret)).send().await.map_err(network)?;
        if !response.status().is_success() {
            return Err(refused(response.status().as_u16()));
        }
        Ok(response.bytes().await.map_err(network)?.to_vec())
    }
}

/// JMAP's `headers` as the head of a message.
fn header_bytes(row: &Value) -> Vec<u8> {
    let mut out = String::new();
    for header in row["headers"].as_array().into_iter().flatten() {
        out.push_str(&format!("{}:{}\r\n", header["name"].as_str().unwrap_or_default(), header["value"].as_str().unwrap_or_default()));
    }
    out.push_str("\r\n");
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const RAW: &str = "From: Ann <ann@client.test>\r\nTo: support@acme.test\r\nSubject: Printer\r\nMessage-ID: <m2@client.test>\r\n\r\nIt is on fire\r\n";

    /// Inbox with `a` (handled before) and `b` (new).
    async fn server() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let url = base.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                // Headers, then as many body bytes as Content-Length says.
                loop {
                    let Ok(read @ 1..) = stream.read(&mut chunk).await else { break };
                    request.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
                    let Some(end) = text.find("\r\n\r\n") else { continue };
                    let length = text.split("content-length: ").nth(1).and_then(|v| v.split("\r\n").next()?.parse::<usize>().ok()).unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&request).into_owned();
                let body = if text.starts_with("GET /session") {
                    json!({ "apiUrl": format!("{base}/api"), "primaryAccounts": { "urn:ietf:params:jmap:mail": "acc" }, "downloadUrl": format!("{base}/blob/{{accountId}}/{{blobId}}/{{name}}?type={{type}}") }).to_string()
                } else if text.starts_with("GET /blob/acc/B2/") {
                    RAW.to_string()
                } else if text.contains("Mailbox/get") {
                    json!({ "methodResponses": [["Mailbox/get", { "list": [{ "id": "in", "role": "inbox" }] }, "m"]] }).to_string()
                } else {
                    let a = json!({ "id": "a", "blobId": "B1", "receivedAt": "2026-12-13T09:00:00Z", "size": 10 });
                    let b = json!({ "id": "b", "blobId": "B2", "receivedAt": "2026-12-13T10:00:00Z", "size": RAW.len() });
                    let list = if text.contains("\"after\"") { json!([a, b]) } else { json!([b]) };
                    json!({ "methodResponses": [["Email/query", {}, "q"], ["Email/get", { "list": list }, "g"]] }).to_string()
                };
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.write_all(reply.as_bytes()).await.ok();
            }
        });
        format!("{url}/session")
    }

    #[tokio::test]
    async fn only_what_came_after_the_position_is_read() {
        let jmap = Jmap { session_url: server().await };
        let first = jmap.poll("u", "p", None, 10, 1_000_000).await.expect("first look");
        assert_eq!((first.position.as_str(), first.messages.len()), ("2026-12-13T10:00:00Z b", 0));

        let new = jmap.poll("u", "p", Some("2026-12-13T09:00:00Z a"), 10, 1_000_000).await.expect("new mail");
        assert_eq!(new.messages.len(), 1);
        assert_eq!(new.messages[0].position, "2026-12-13T10:00:00Z b");
        assert_eq!(new.messages[0].raw, RAW.as_bytes());
    }
}
