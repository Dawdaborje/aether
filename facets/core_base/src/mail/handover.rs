//! Giving an unmatched message to a plugin's alias: the administrator's screen and `mail::assign` both do it here.

use serde_json::{Value, json};

use crate::databases::Db;
use crate::scheduler::queue::{self, NewJob};

/// The person in this organization whose account has `address`, if any.
pub async fn member_with_email(core: Option<&Db>, db: &Db, address: &str) -> Option<String> {
    let mut found = core?
        .query("SELECT VALUE <string> id FROM users WHERE email = $e LIMIT 1;")
        .bind(("e", address.to_string()))
        .await
        .ok()?;
    let id: String = found.take::<Vec<String>>(0).ok()?.into_iter().next()?;
    let mut member = db
        .query("SELECT VALUE core_user_id FROM org_users WHERE core_user_id = $u AND is_active = true AND deleted_at = NONE LIMIT 1;")
        .bind(("u", id.clone()))
        .await
        .ok()?;
    member.take::<Vec<String>>(0).ok()?.into_iter().next().map(|_| id)
}

/// The alias a message is handed to.
pub struct Route<'a> {
    pub plugin: &'a str,
    pub alias: &'a str,
    pub function: &'a str,
    pub model: Option<&'a str>,
}

/// Queue the route's function with the unmatched message `key`, and mark it routed. The caller has checked
/// that the route exists, and wakes the scheduler.
pub async fn hand_over(core: Option<&Db>, db: &Db, key: &str, route: Route<'_>) -> Result<(), String> {
    let fail = |e: surrealdb::Error| format!("database error: {e}");
    let mut found = db
        .query("SELECT * FROM inbound_messages WHERE id = type::record('inbound_messages', $k) AND status = 'unmatched' LIMIT 1;")
        .bind(("k", key.to_string()))
        .await
        .map_err(fail)?
        .check()
        .map_err(fail)?;
    let rows: Vec<Value> = found.take(0).map_err(fail)?;
    let Some(row) = rows.into_iter().next() else {
        return Err("there is no unmatched message with that id".into());
    };
    let mut value = row.get("message").cloned().unwrap_or(Value::Null);
    let sender = value["from"]["address"].as_str().unwrap_or_default().to_string();
    value["event"] = json!("mail.received");
    value["route"] = json!({ "alias": route.alias, "model": route.model });
    value["sender_user"] = json!(member_with_email(core, db, &sender).await);
    value["assigned_by_hand"] = json!(true);
    let mut job = NewJob::new("plugin", "default");
    job.plugin = Some(route.plugin.to_string());
    job.function = Some(route.function.to_string());
    job.payload = Some(value);
    job.enqueued_by = Some("system:mail".into());
    queue::enqueue(db, job).await.map_err(|e| format!("could not queue the message: {e}"))?;
    db.query("UPDATE type::record('inbound_messages', $k) SET status = 'routed', plugin = $p, route_function = $f, reason = NONE, handled_at = time::now();")
        .bind(("k", key.to_string()))
        .bind(("p", route.plugin.to_string()))
        .bind(("f", route.function.to_string()))
        .await
        .map_err(fail)?
        .check()
        .map_err(fail)?;
    Ok(())
}
