//! What an approver does: answer, or hand the place over. And the step that follows.

use serde_json::{Value, json};

use crate::access::audit::Actor;
use crate::data_model::rules::ApprovalStep;

use super::open::REMOVED;
use super::{Approving, Case, Event, Refusal, Request, audited, changed, notify, people, stored};

/// How a step's approvers are worked out again.
pub(super) struct Refresh<'a> {
    pub(super) event: &'static str,
    pub(super) actor: &'a Actor,
    /// What people who are asked only now are told.
    pub(super) title: &'a str,
    /// Start the step's deadline over.
    pub(super) clock: bool,
    /// Add the approvers of `on_timeout`.
    pub(super) escalate: bool,
    /// A place that changes hands: `(from, to)`.
    pub(super) handed: Option<(&'a str, &'a str)>,
}

fn waits(request: &Request) -> Result<(), Refusal> {
    match request.state.as_str() {
        "open" => Ok(()),
        "stuck" => Err(Refusal::Conflict("the approval is stuck: an administrator has to recheck it".into())),
        state => Err(Refusal::Conflict(format!("the approval request is already {state}"))),
    }
}

impl Case<'_> {
    /// How many approvals the current step has.
    async fn given(&self, request: &Request) -> Result<usize, Refusal> {
        let mut response = self
            .org
            .query("SELECT VALUE person FROM approval_answers WHERE request = $request AND step = $step AND void = false;")
            .bind(("request", request.id.clone()))
            .bind(("step", request.step))
            .await?
            .check()?;
        let given: Vec<String> = response.take(0)?;
        Ok(given.len())
    }

    /// Whether `user` may answer the current step now: asked when it started, and still one of its approvers.
    async fn may_answer(&self, request: &Request, step: &ApprovalStep, record: &Value, user: &str) -> Result<(), Refusal> {
        if people::answered(&self.org, &request.id).await?.iter().any(|person| person == user) {
            return Err(Refusal::Conflict("you have already answered this request".into()));
        }
        let Some((_, approval)) = self.transition(request) else {
            return Err(Refusal::Conflict(REMOVED.into()));
        };
        let values = self.model.schema.decode(record);
        let now = self.approvers(request, step, approval, &values, &[]).await?;
        if request.approvers.iter().any(|person| person == user) && now.iter().any(|(person, _)| person == user) {
            Ok(())
        } else {
            Err(Refusal::Denied("this approval does not wait on you".into()))
        }
    }

    /// `user` approves or rejects. `None` when someone else's answer came in between: look again.
    async fn answer_once(
        &self,
        request: &Request,
        user: &str,
        approve: bool,
        reason: Option<&str>,
        seen: Option<&str>,
    ) -> Result<Option<()>, Refusal> {
        waits(request)?;
        let Some(((transition, approval), step)) = self.transition(request).zip(request.current()) else {
            return Err(Refusal::Conflict(REMOVED.into()));
        };
        let record = stored(&self.data, &request.record).await?;
        self.may_answer(request, &step, &record, user).await?;
        // The stored version can be behind: the change may still be on its way to this request.
        let version = self.version(&request.record, &record).await?;
        if record.is_null() || version != request.version || seen.is_some_and(|seen| seen != request.version) {
            return Err(Refusal::Conflict("the record changed; look again".into()));
        }

        let given = self.given(request).await?;
        let origin = request.origin(user);
        let own = request.barred.iter().any(|person| person == user);
        let mut binds: Vec<(&'static str, Value)> = vec![
            ("id", json!(request.id)),
            ("person", user.into()),
            ("step", request.step.into()),
            ("version", json!(request.version)),
            ("was", json!(request.approvers)),
            ("given", given.into()),
            ("decision", if approve { "approve" } else { "reject" }.into()),
            ("own", own.into()),
        ];
        const CLOSED: &str = "approvers = [], delegated = [], deadline = NONE, closed_at = time::now()";
        let last = given + 1 >= step.min as usize;
        let set = if !approve {
            format!("state = 'rejected', reason = $reason, {CLOSED}")
        } else if !last {
            binds.push(("left", json!(request.approvers.iter().filter(|person| *person != user).collect::<Vec<_>>())));
            binds.push(("places", json!(request.delegated.iter().filter(|(person, _)| person != user).collect::<Vec<_>>())));
            "approvers = $left, delegated = $places".to_string()
        } else {
            let next = Request {
                step: request.step + 1,
                handed: Vec::new(),
                delegated: Vec::new(),
                escalated: false,
                ..request.clone()
            };
            match next.current() {
                None => format!("state = 'approved', {CLOSED}"),
                Some(following) => {
                    let just = [user.to_string(), origin.unwrap_or(user).to_string()];
                    let (clause, more) = self.start(&next, &following, approval, &record, 0, &just).await?.set();
                    binds.extend(more);
                    format!("step = $step + 1, handed = [], escalated = false, {clause}")
                }
            }
        };
        // Absent is not null: an optional field is only set when there is something.
        let mut optional = String::new();
        for (name, value) in [("reason", reason), ("delegated_from", origin)] {
            if let Some(value) = value {
                optional.push_str(&format!(", {name} = ${name}"));
                binds.push((name, value.into()));
            }
        }
        let detail = json!({
            "request": request.id, "step": step.name, "version": request.version, "person": user, "reason": reason,
            "delegated_from": origin, "self_approved": own && approve,
        });
        let actor = Actor::User(user.to_string());
        let event = Event { name: if approve { "approve" } else { "reject" }, actor: &actor, plugin: &request.plugin, detail };
        // Every answer writes the request, so of two at once one is tried again and finds `$given` no longer true.
        let body = format!(
            "LET $count = array::len((SELECT VALUE id FROM approval_answers WHERE request = $id AND step = $step AND void = false)); \
             LET $rows = IF $count = $given {{ (UPDATE type::record('approval_requests', $id) SET {set} WHERE state = 'open' \
             AND step = $step AND version = $version AND approvers = $was) }} ELSE {{ [] }}; \
             IF array::len($rows) > 0 {{ CREATE approval_answers SET request = $id, step = $step, person = $person, \
             decision = $decision, version = $version, self_approved = ($own AND $decision = 'approve'){optional} RETURN NONE; }};"
        );
        if audited(&self.org, event, &body, &binds).await?.is_empty() {
            return Ok(None);
        }

        let after = super::request(&self.org, &request.id).await?;
        let who = notify::names(self.state, self.org_db, &[user.to_string()]).await.remove(0);
        let because = reason.map(|reason| format!(": {reason}")).unwrap_or_default();
        let did = if approve { "approved" } else { "rejected" };
        self.thread(&after, user, &format!("{who} {did} the step \"{}\"{because}", step.name)).await;
        match after.state.as_str() {
            "approved" => {
                if self.make_move(&after, &transition.to, "approved").await? {
                    let body = format!("{}: approved by everyone it needed", after.named());
                    self.tell_requester(&after, user, "Your request was approved", &body).await;
                }
            }
            "rejected" => self.rejected(&after, user, &format!("rejected by {who}{because}")).await?,
            _ if last => {
                let asked = notify::names(self.state, self.org_db, &[after.requester.clone()]).await.remove(0);
                self.ask(&after, &format!("{asked} asks for your approval"), None).await;
            }
            _ => {}
        }
        changed(self.state, self.org_db, &after);
        Ok(Some(()))
    }

    async fn tell_requester(&self, request: &Request, by: &str, title: &str, body: &str) {
        if request.requester != by {
            notify::tell(self.state, self.org_db, std::slice::from_ref(&request.requester), title, body, request).await;
        }
    }

    /// What follows a rejection that is written: the requester is told and `on_reject` is made.
    pub(super) async fn rejected(&self, request: &Request, by: &str, why: &str) -> Result<(), Refusal> {
        self.tell_requester(request, by, "Your request was rejected", &format!("{}: {why}", request.named())).await;
        let on_reject = self.transition(request).and_then(|(_, approval)| approval.on_reject.as_deref());
        let workflow = self.model.rules.workflow.as_ref();
        let back = on_reject.and_then(|name| workflow?.transitions.iter().find(|transition| transition.name == name));
        if let Some(back) = back {
            self.make_move(request, &back.to, "rejected").await?;
        }
        Ok(())
    }

    /// Work out again who the current step waits on, and tell the ones it did not wait on before. `None` when nothing
    /// changed, or the request moved on meanwhile.
    pub(super) async fn refresh(&self, request: &Request, how: Refresh<'_>) -> Result<Option<Request>, Refusal> {
        let Some(((_, approval), step)) = self.transition(request).zip(request.current()) else {
            return Err(Refusal::Conflict(REMOVED.into()));
        };
        let mut next = request.clone();
        next.escalated |= how.escalate;
        next.handed.extend(how.handed.map(|(from, to)| (from.to_string(), to.to_string())));
        let record = stored(&self.data, &request.record).await?;
        let given = self.given(request).await?;
        let start = self.start(&next, &step, approval, &record, given, &[]).await?;
        if let Some((_, to)) = how.handed {
            let mut places = people::away(&self.org).await?;
            places.extend(next.handed.iter().cloned());
            let end = people::follow(&places, to);
            if request.approvers.contains(&end) || !start.approvers.contains(&end) {
                return Err(Refusal::Invalid(format!(
                    "{end} cannot take this over: they asked for it, worked on the record, answered or were asked already, or may not see it"
                )));
            }
        }
        if !how.clock
            && !how.escalate
            && how.handed.is_none()
            && (start.state, &start.approvers, &start.delegated) == (request.state.as_str(), &request.approvers, &request.delegated)
        {
            return Ok(None);
        }
        let (mut set, mut binds) = start.set();
        if !how.clock && request.state == "open" && start.state == "open" {
            set = "state = $s_state, approvers = $s_approvers, delegated = $s_delegated".into();
        }
        binds.extend([
            ("id", json!(request.id)),
            ("step", request.step.into()),
            ("version", json!(request.version)),
            ("was", json!(request.approvers)),
            ("had", json!(request.handed)),
            ("late", request.escalated.into()),
            ("handed", json!(next.handed)),
            ("escalated", next.escalated.into()),
        ]);
        let detail = json!({
            "request": request.id, "step": step.name, "version": request.version, "person": how.actor.person(),
            "handed": how.handed, "approvers": start.approvers,
        });
        let body = format!(
            "LET $rows = (UPDATE type::record('approval_requests', $id) SET handed = $handed, escalated = $escalated, {set} \
             WHERE state IN ['open', 'stuck'] AND step = $step AND version = $version AND approvers = $was AND handed = $had \
             AND escalated = $late);"
        );
        let event = Event { name: how.event, actor: how.actor, plugin: &request.plugin, detail };
        if audited(&self.org, event, &body, &binds).await?.is_empty() {
            return Ok(None);
        }
        let after = super::request(&self.org, &request.id).await?;
        if after.state == "open" {
            let before: &[String] = if request.state == "open" { &request.approvers } else { &[] };
            let new: Vec<String> = after.approvers.iter().filter(|person| !before.contains(person)).cloned().collect();
            self.ask(&after, how.title, Some(&new)).await;
        } else if request.state == "open" {
            self.ask(&after, how.title, None).await;
        }
        changed(self.state, self.org_db, &after);
        Ok(Some(after))
    }
}

/// `user` approves or rejects the request. `seen`: the version they looked at.
pub(super) async fn answer(
    case: &Case<'_>,
    id: &str,
    user: &str,
    approve: bool,
    reason: Option<&str>,
    seen: Option<&str>,
) -> Result<(), Refusal> {
    for _ in 0..8 {
        let request = super::request(&case.org, id).await?;
        if case.answer_once(&request, user, approve, reason, seen).await?.is_some() {
            return Ok(());
        }
    }
    Err(Refusal::Conflict("others are answering at the same moment; try again".into()))
}

/// `user` hands their place in the current step to `to`.
pub(super) async fn delegate(case: &Case<'_>, request: &Request, user: &str, to: &str) -> Result<(), Refusal> {
    waits(request)?;
    let step = request.current().ok_or_else(|| Refusal::Conflict(REMOVED.into()))?;
    let record = stored(&case.data, &request.record).await?;
    case.may_answer(request, &step, &record, user).await?;
    let mut places = people::away(&case.org).await?;
    places.extend(request.handed.iter().cloned());
    if people::leads(&places, to, user) {
        return Err(Refusal::Invalid("that would hand the place back to you".into()));
    }
    let actor = Actor::User(user.to_string());
    let names = notify::names(case.state, case.org_db, &[user.to_string(), to.to_string()]).await;
    let how = Refresh {
        event: "delegate",
        actor: &actor,
        title: &format!("{} handed an approval to you", names[0]),
        clock: false,
        escalate: false,
        handed: Some((user, to)),
    };
    let after = case.refresh(request, how).await?;
    let after = after.ok_or_else(|| Refusal::Conflict("the request changed meanwhile; look again".into()))?;
    case.thread(&after, user, &format!("{} handed their approval to {}", names[0], names[1])).await;
    Ok(())
}

/// Work out the approvers of waiting requests again after someone went away or came back: those `concerns` picks.
pub(super) async fn places_changed(
    state: &crate::state::AppState,
    org_db: &str,
    models: &[Approving],
    actor: &Actor,
    concerns: impl Fn(&Request) -> bool,
) -> Result<(), Refusal> {
    let org = state.org(org_db).await.map_err(|error| Refusal::Failed(error.to_string()))?;
    for request in super::requests(&org, "state IN ['open', 'stuck']", Vec::new()).await?.iter().filter(|request| concerns(request)) {
        let Some(model) = request.model_in(models) else {
            continue;
        };
        let how = Refresh {
            event: "away",
            actor,
            title: "An approval now waits on you",
            clock: false,
            escalate: false,
            handed: None,
        };
        // One that cannot be worked out now does not keep the others from it; Recheck does it later.
        let done = async { Case::of(state, org_db, model, request.scope.clone()).await?.refresh(request, how).await };
        if let Err(error) = done.await {
            log::warn!("{org_db}: approval {}: its approvers could not be worked out again: {error}", request.id);
        }
    }
    Ok(())
}
