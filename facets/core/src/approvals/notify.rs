//! Telling people about a request: in the app, by email when the organization wants it, and in the record's thread.

use std::sync::Arc;

use serde_json::json;

use crate::chatter::store::{self, Kind, NewMessage};
use crate::notifications::{Audience, HubMessage, Level, NewNotification, UiEvent};
use crate::scheduler::worker::bool_setting;
use crate::state::AppState;
use crate::tenancy::OrgRef;

use super::{Approving, Request};

pub(super) async fn flag(state: &AppState, org_db: &str, key: &str) -> bool {
    let org = OrgRef { slug: org_db.to_string(), db_name: org_db.to_string() };
    bool_setting(state, &org, key, false).await
}

/// Names for people, falling back to their ids.
pub(super) async fn names(state: &AppState, org_db: &str, people: &[String]) -> Vec<String> {
    let Ok(org) = state.org(org_db).await else {
        return people.to_vec();
    };
    let known = crate::chatter::api::names(state, &org, people).await;
    people.iter().map(|person| known.get(person).cloned().unwrap_or_else(|| person.clone())).collect()
}

/// Tell `people`; a message that cannot be sent is logged and never undoes the approval.
pub(super) async fn tell(state: &AppState, org_db: &str, people: &[String], title: &str, body: &str, request: &Request) {
    let mut actors: Vec<String> = people.iter().filter(|person| person.starts_with("users:")).cloned().collect();
    actors.sort();
    actors.dedup();
    if actors.is_empty() {
        return;
    }
    let notice = NewNotification {
        source: "kernel".into(),
        level: Level::Info,
        title: title.to_string(),
        body: Some(body.to_string()),
        link: Some("/approvals".into()),
        payload: Some(json!({ "approval": request.id })),
        audience: Audience::Actors { actors: actors.clone() },
        expires_in_secs: None,
    };
    if let Err(error) = state.notify(org_db, notice).await {
        log::warn!("{org_db}: approval {}: nobody was told `{title}`: {error}", request.id);
    }
    if !flag(state, org_db, "approval.email").await {
        return;
    }
    let Ok(core) = state.core().await else {
        return;
    };
    let link = format!("{}/web/approvals", crate::member_mail::public_base_for(state, org_db).await.trim_end_matches('/'));
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    for actor in &actors {
        let Some(address) = crate::member_mail::email_for_user(&core, actor).await else {
            continue;
        };
        let html = format!("<p>{}</p><p><a href=\"{}\">{}</a></p>", escape(body), escape(&link), escape(&link));
        let sent =
            crate::member_mail::queue_email(state, org_db, &address, title, &format!("{body}\n\n{link}"), &html, None).await;
        if let Some(error) = sent.email_error {
            log::warn!("{org_db}: approval {}: no email: {error}", request.id);
        }
    }
}

/// Add a line to the record's thread when the model has chatter.
pub(super) async fn thread(state: &AppState, org_db: &str, model: &Approving, request: &Request, author: &str, line: &str) {
    if !model.schema.chatter.as_ref().is_some_and(|chatter| chatter.enabled) {
        return;
    }
    let added = async {
        let data = crate::automation::place::database(state, org_db, &model.schema, request.scope.as_deref())
            .await
            .map_err(|error| error.to_string())?;
        let message = NewMessage {
            model_id: request.model_table.clone(),
            record_key: request.key().to_string(),
            kind: Kind::System,
            author: author.to_string(),
            author_name: None,
            body: Some(line.to_string()),
            mentions: Vec::new(),
            link: None,
            plugin: Some(request.plugin.clone()),
        };
        store::insert(&data, &message).await.map(|_| ()).map_err(|error| error.to_string())
    };
    if let Err(error) = added.await {
        log::warn!("{org_db}: approval {}: no line in the thread: {error}", request.id);
        return;
    }
    state.notifications.publish(
        org_db,
        HubMessage::Event(Arc::new(UiEvent {
            plugin: "chatter".into(),
            event: "chatter".into(),
            payload: json!({ "plugin": request.plugin, "model": request.model, "key": request.key() }),
        })),
    );
}
