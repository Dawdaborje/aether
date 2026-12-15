//! A saved report as a scheduler job: a background run, or an email due. Both happen **as the person**
//! the job names, through `aether_kernel::kernel::host::report_jobs`.

use serde_json::{Value, json};

use crate::kernel::HostError;
use crate::kernel::host::context::PluginHostContext;
use crate::kernel::host::{report_jobs, report_saved};
use crate::messaging::Message;
use crate::notifications::{Audience, Level, NewNotification};
use crate::scheduler::queue::{self, Job, NewJob};
use crate::state::AppState;

pub use report_jobs::KIND;

/// The message, and whether trying again cannot help.
pub type Failure = (String, bool);

fn host_failure(error: HostError) -> Failure {
    let permanent = !matches!(error, HostError::Db(_));
    (error.to_string(), permanent)
}

pub async fn run(state: &AppState, org_db: &str, job: &Job) -> Result<(), Failure> {
    let payload = job.payload.clone().unwrap_or(Value::Null);
    let field = |name: &str| payload[name].as_str().unwrap_or_default().to_string();
    let (user, saved, token) = (field("user"), field("saved"), field("token"));
    let plugin = job.plugin.clone().ok_or(("the job names no plugin".to_string(), true))?;
    let (_, host) = crate::plugin_manager::api::host_for_user(state, org_db, &user, &plugin, &format!("report:{saved}"), &format!("job-{}", job.key))
        .await
        .map_err(|e| (e.message, e.permanent))?;
    if payload["do"] == "snapshot" {
        let made = report_saved::snapshot(&host, &json!({ "saved": saved })).await.map_err(host_failure);
        match &made {
            Ok(_) => tell(state, org_db, &user, Level::Info, "Your report is ready", "Open it and pick the snapshot under Figures.").await,
            Err((message, permanent)) if *permanent || job.attempts >= job.max_attempts => {
                tell(state, org_db, &user, Level::Error, "Your report failed", message).await;
            }
            Err(_) => {}
        }
        return made.map(|_| ());
    }
    mail(state, org_db, &host, &saved, &user, &token).await
}

/// Send one due email and queue the next. A subscription that was changed or removed ends here.
async fn mail(state: &AppState, org_db: &str, host: &PluginHostContext, saved: &str, user: &str, token: &str) -> Result<(), Failure> {
    let Some(every) = report_jobs::wanted(host, saved, user, token).await.map_err(host_failure)? else {
        return Ok(());
    };
    // Queued first, so a report that fails today is still tried next time.
    report_jobs::queue_mail(host, saved, user, &every, token).await.map_err(host_failure)?;
    let report = report_saved::stored(host, saved).await.map_err(host_failure)?;
    let answer = report_saved::run(host, &json!({ "saved": saved })).await.map_err(host_failure)?;
    let core = state.core().await.map_err(|e| (format!("the database: {e}"), false))?;
    let Some(to) = crate::member_mail::email_for_user(&core, user).await else {
        return Err(("the subscriber has no email address".into(), true));
    };
    let title = report["title"].as_str().unwrap_or("Report");
    let message = Message::Email {
        to,
        reply_to: None,
        subject: title.chars().filter(|c| !c.is_control()).collect(),
        text: Some(report_jobs::as_text(&report["query"], &answer["data"])),
        html: None,
    };
    let db = state.org(org_db).await.map_err(|e| (format!("the database: {e}"), false))?;
    let mut send = NewJob::new("communication", message.queue());
    send.plugin = Some(host.plugin_name.clone());
    send.payload = Some(message.to_payload());
    send.max_attempts = 3;
    send.enqueued_by = Some(user.to_string());
    queue::enqueue(&db, send).await.map_err(|e| (format!("the email could not be queued: {e}"), false))?;
    state.scheduler.wake(org_db);
    Ok(())
}

async fn tell(state: &AppState, org_db: &str, user: &str, level: Level, title: &str, body: &str) {
    let new = NewNotification {
        source: "kernel".into(),
        level,
        title: title.into(),
        body: Some(body.into()),
        link: None,
        payload: None,
        audience: Audience::Actors { actors: vec![user.to_string()] },
        expires_in_secs: Some(7 * 86_400),
    };
    if let Err(error) = state.notify(org_db, new).await {
        log::warn!("{org_db}: the report notification for {user} could not be sent: {error}");
    }
}
