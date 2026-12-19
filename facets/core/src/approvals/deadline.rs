//! What time does to requests: steps past their deadline, people who are back, and approvals that no longer exist.

use chrono::{DateTime, Utc};
use serde_json::json;

use crate::data_model::rules::{OnTimeout, parse_duration};
use crate::plugin_manager::installed;
use crate::state::AppState;

use super::answer::{Refresh, places_changed};
use super::open::{REMOVED, close};
use super::{Approving, Case, Event, Refusal, Request, approving, audited, changed, kernel, notify, requests};

/// Deal with what is due at `now`. Safe to run twice at once. Answers how many requests it did something to.
pub async fn sweep(state: &AppState, org_db: &str, now: DateTime<Utc>) -> Result<usize, String> {
    swept(state, org_db, now).await.map_err(|error| error.to_string())
}

// shortcut: reads every waiting request on each pass, ask for the due ones only when an organization has thousands.
async fn swept(state: &AppState, org_db: &str, now: DateTime<Utc>) -> Result<usize, Refusal> {
    let org = state.org(org_db).await.map_err(|error| Refusal::Failed(error.to_string()))?;
    let waiting = requests(&org, "state IN ['open', 'stuck']", Vec::new()).await?;
    if waiting.is_empty() {
        return Ok(0);
    }
    let models = approving(state, org_db).await.map_err(Refusal::Failed)?;

    // Back at the date they gave: the places others had for them are theirs again.
    let mut response = org.query("SELECT VALUE person FROM approval_away WHERE until <= time::now();").await?.check()?;
    let back: Vec<String> = response.take(0)?;
    if !back.is_empty() {
        places_changed(state, org_db, &models, &kernel(), |request| request.state == "stuck" || !request.delegated.is_empty()).await?;
        org.query("DELETE approval_away WHERE person IN $back AND until <= time::now();").bind(("back", back)).await?.check()?;
    }

    let mut done = 0;
    for request in requests(&org, "state IN ['open', 'stuck']", Vec::new()).await? {
        let acted = match request.model_in(&models) {
            Some(model) => due(state, org_db, model, &request, now).await,
            None => removed(state, org_db, &request).await,
        };
        match acted {
            Ok(acted) => done += usize::from(acted),
            // The others are not held up by it.
            Err(error) => log::warn!("{org_db}: approval {} could not be swept: {error}", request.id),
        }
    }
    Ok(done)
}

/// Withdraw a request whose plugin is gone or no longer asks for this approval. One that is off, or cannot be read
/// now, may come back: its requests wait.
async fn removed(state: &AppState, org_db: &str, request: &Request) -> Result<bool, Refusal> {
    let failed = |error: String| Refusal::Failed(error);
    let org = state.org(org_db).await.map_err(|error| failed(error.to_string()))?;
    let rows = installed::list_cached(&state.cache, org_db, &org).await.map_err(|error| failed(error.to_string()))?;
    if let Some(row) = rows.iter().find(|row| row.plugin_name == request.plugin) {
        let core = state.core().await.map_err(|error| failed(error.to_string()))?;
        if !row.is_enabled || state.plugin_runtime.declared_cached(&core, &row.plugin_name, &row.version).await.is_err() {
            return Ok(false);
        }
    }
    close(state, org_db, None, request, "withdrawn", REMOVED, &kernel()).await
}

async fn due(state: &AppState, org_db: &str, model: &Approving, request: &Request, now: DateTime<Utc>) -> Result<bool, Refusal> {
    let Some((_, approval)) = model.transition(&request.transition) else {
        return Ok(false);
    };
    let late = request
        .deadline
        .as_deref()
        .and_then(|deadline| DateTime::parse_from_rfc3339(deadline).ok())
        .is_some_and(|deadline| deadline <= now);
    let (true, "open", Some(timeout)) = (late, request.state.as_str(), approval.timeout.as_deref().and_then(parse_duration)) else {
        return Ok(false);
    };
    let mut case = Case::of(state, org_db, model, request.scope.clone()).await?;
    case.now = now;
    let step = request.current().map(|step| step.name).unwrap_or_default();
    let detail = json!({ "request": request.id, "step": step, "version": request.version });
    let by = kernel();
    match &approval.on_timeout {
        OnTimeout::Escalate(_) if !request.escalated => {
            let how = Refresh {
                event: "escalate",
                actor: &by,
                title: "A late approval now waits on you too",
                clock: true,
                escalate: true,
                handed: None,
            };
            let Some(after) = case.refresh(request, how).await? else {
                return Ok(false);
            };
            case.thread(&after, "approval", &format!("The step \"{step}\" is late: more people were asked")).await;
        }
        OnTimeout::Reject => {
            let rows = audited(
                &case.org,
                Event { name: "reject", actor: &by, plugin: &request.plugin, detail },
                "LET $rows = (UPDATE type::record('approval_requests', $id) SET state = 'rejected', reason = $reason, approvers = [], \
                 delegated = [], deadline = NONE, closed_at = time::now() WHERE state = 'open' AND step = $step AND deadline <= <datetime> $now);",
                &[("id", json!(request.id)), ("step", request.step.into()), ("now", json!(now.to_rfc3339())), ("reason", LATE.into())],
            )
            .await?;
            if rows.is_empty() {
                return Ok(false);
            }
            let after = super::request(&case.org, &request.id).await?;
            case.thread(&after, "approval", &format!("The approval was rejected: {LATE}")).await;
            case.rejected(&after, "approval", LATE).await?;
            changed(state, org_db, &after);
        }
        // Escalated once already, or never: the people it waits on hear of it again, once in each period.
        OnTimeout::Remind | OnTimeout::Escalate(_) => {
            let rows = audited(
                &case.org,
                Event { name: "remind", actor: &by, plugin: &request.plugin, detail },
                "LET $rows = (UPDATE type::record('approval_requests', $id) SET reminded = <datetime> $now WHERE state = 'open' \
                 AND step = $step AND deadline <= <datetime> $now AND (reminded = NONE OR reminded <= <datetime> $before));",
                &[
                    ("id", json!(request.id)),
                    ("step", request.step.into()),
                    ("now", json!(now.to_rfc3339())),
                    ("before", json!((now - timeout).to_rfc3339())),
                ],
            )
            .await?;
            if rows.is_empty() {
                return Ok(false);
            }
            let body = format!("{} (step \"{step}\")", request.named());
            notify::tell(state, org_db, &request.approvers, "An approval is late and waits on you", &body, request).await;
        }
    }
    Ok(true)
}

/// Why a request was rejected by nobody.
const LATE: &str = "the deadline passed";
