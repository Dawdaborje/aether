//! A request from the write that asks for it to its end: opened, started again when the record changed, closed.

use serde_json::{Value, json};

use crate::access::audit::Actor;
use crate::automation::{OutboxRow, dispatch::holds, variables};
use crate::data_model::rules::{Approval, ApprovalStep, Transition, collect_variables, parse_duration};

use super::{Approving, Case, Event, Refusal, Request, audited, changed, kernel, notify, people, requests, stored};

/// What a step starts with.
pub(super) struct Start {
    pub(super) state: &'static str,
    pub(super) approvers: Vec<String>,
    pub(super) delegated: Vec<(String, String)>,
    deadline: Option<String>,
}

impl Start {
    /// The `SET` clause of a step that starts, and what it names.
    pub(super) fn set(&self) -> (String, Vec<(&'static str, Value)>) {
        let deadline = if self.deadline.is_some() { "<datetime> $s_deadline" } else { "NONE" };
        (
            format!(
                "state = $s_state, approvers = $s_approvers, delegated = $s_delegated, step_started = time::now(), \
                 deadline = {deadline}, reminded = NONE"
            ),
            vec![
                ("s_state", self.state.into()),
                ("s_approvers", json!(self.approvers)),
                ("s_delegated", json!(self.delegated)),
                ("s_deadline", json!(self.deadline)),
            ],
        )
    }
}

/// When a step that starts now is late.
fn deadline_from(approval: &Approval, now: chrono::DateTime<chrono::Utc>) -> Option<String> {
    let timeout = parse_duration(approval.timeout.as_deref()?)?;
    Some((now + timeout).to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

impl Case<'_> {
    pub(super) fn transition(&self, request: &Request) -> Option<(&Transition, &Approval)> {
        self.model.transition(&request.transition)
    }

    /// Whether the record as stored matches `when`. `unknown` is the answer when it names a variable nobody can give.
    pub(super) async fn matches(
        &self,
        when: &Option<serde_json::Map<String, Value>>,
        stored: &Value,
        requester: &str,
        unknown: bool,
    ) -> Result<bool, Refusal> {
        let Some(when) = when else {
            return Ok(true);
        };
        let mut known = variables(&self.model.schema, None, Some(stored), Some(requester));
        known.insert("user".into(), requester.into());
        let mut named = Default::default();
        collect_variables(&Value::Object(when.clone()), &mut named);
        if named.iter().any(|name| known.get(name).is_none_or(Value::is_null)) {
            return Ok(unknown);
        }
        holds(&self.data, &self.model.schema, when, &known, stored.clone()).await.map_err(Refusal::Failed)
    }

    /// The steps the record as it is calls for. One whose condition cannot be answered applies: never skipped in doubt.
    async fn steps(&self, approval: &Approval, stored: &Value, requester: &str) -> Result<Vec<Value>, Refusal> {
        let mut steps = Vec::new();
        for step in &approval.steps {
            if self.matches(&step.when, stored, requester, true).await? {
                steps.push(json!(step));
            }
        }
        Ok(steps)
    }

    /// Work out who the request's current step waits on. `given`: approvals the step already has;
    /// `just`: people whose answer is being written.
    pub(super) async fn start(
        &self,
        request: &Request,
        step: &ApprovalStep,
        approval: &Approval,
        stored: &Value,
        given: usize,
        just: &[String],
    ) -> Result<Start, Refusal> {
        let values = self.model.schema.decode(stored);
        let found = self.approvers(request, step, approval, &values, just).await?;
        let enough = found.len() + given >= step.min as usize;
        Ok(Start {
            state: if enough { "open" } else { "stuck" },
            deadline: deadline_from(approval, self.now).filter(|_| enough),
            approvers: found.iter().map(|(person, _)| person.clone()).collect(),
            delegated: found.into_iter().filter(|(person, origin)| person != origin).collect(),
        })
    }

    /// Open a request; `None` when one is open already. With no step to wait for, the move is made at once.
    pub(super) async fn open(
        &self,
        id: &str,
        transition: &Transition,
        record: &str,
        stored: &Value,
        requester: &str,
        opening: Option<&str>,
        actor: &Actor,
    ) -> Result<Option<Request>, Refusal> {
        let Some(approval) = &transition.approval else {
            return Ok(None);
        };
        let schema = &self.model.schema;
        let title = schema.title_column.as_ref().and_then(|column| stored.get(column)).and_then(Value::as_str);
        let steps = self.steps(approval, stored, requester).await?;
        let mut request = Request {
            id: id.to_string(),
            plugin: self.model.plugin.clone(),
            model: self.model.model.clone(),
            model_table: schema.table.clone(),
            record: record.to_string(),
            title: title.map(str::to_string),
            transition: transition.name.clone(),
            requester: requester.to_string(),
            version: self.version(record, stored).await?,
            steps,
            step: 0,
            step_started: String::new(),
            deadline: None,
            state: "approved".into(),
            reason: None,
            scope: self.scope.clone(),
            barred: people::barred(&self.data, &schema.table, record, requester, opening).await?,
            approvers: Vec::new(),
            handed: Vec::new(),
            delegated: Vec::new(),
            escalated: false,
            created_at: String::new(),
            closed_at: None,
        };
        let mut binds: Vec<(&'static str, Value)> = vec![
            ("id", id.into()),
            ("plugin", json!(request.plugin)),
            ("model", json!(request.model)),
            ("model_table", json!(request.model_table)),
            ("record", record.into()),
            ("transition", json!(request.transition)),
            ("requester", requester.into()),
            ("version", json!(request.version)),
            ("steps", json!(request.steps)),
            ("barred", json!(request.barred)),
        ];
        let mut set = String::from("state = 'approved', closed_at = time::now()");
        if let Some(step) = request.current() {
            let start = self.start(&request, &step, approval, stored, 0, &[]).await?;
            request.state = start.state.into();
            let (clause, more) = start.set();
            set = clause;
            binds.extend(more);
        }
        // Absent is not null: an optional field is only set when there is something.
        for (name, value) in [("title", &request.title), ("scope", &request.scope)] {
            if let Some(value) = value {
                set.push_str(&format!(", {name} = ${name}"));
                binds.push((name, value.as_str().into()));
            }
        }
        let detail = json!({ "request": id, "record": record, "transition": transition.name, "version": request.version, "person": requester });
        let event = Event { name: "request", actor, plugin: &request.plugin, detail };
        let body = format!(
            "LET $there = (SELECT VALUE id FROM approval_requests WHERE (record = $record AND transition = $transition \
             AND state IN ['open', 'stuck']) OR id = type::record('approval_requests', $id)); \
             LET $rows = IF array::len($there) = 0 {{ (CREATE type::record('approval_requests', $id) SET plugin = $plugin, \
             model = $model, model_table = $model_table, record = $record, transition = $transition, requester = $requester, \
             version = $version, steps = $steps, barred = $barred, {set}) }} ELSE {{ [] }};"
        );
        match audited(&self.org, event, &body, &binds).await {
            Ok(rows) if rows.is_empty() => return Ok(None),
            Ok(_) => {}
            // Asked twice at the same moment: the other one is it.
            Err(Refusal::Failed(error)) if error.contains("approval_requests_live") => return Ok(None),
            Err(error) => return Err(error),
        }
        let request = super::request(&self.org, id).await?;
        let who = notify::names(self.state, self.org_db, &[requester.to_string()]).await.remove(0);
        let what = transition.label.as_deref().unwrap_or(&transition.name);
        self.thread(&request, requester, &format!("{who} asked for approval: {what}")).await;
        if request.state == "approved" {
            self.make_move(&request, &transition.to, "approved").await?;
        } else {
            self.ask(&request, &format!("{who} asks for your approval"), None).await;
        }
        changed(self.state, self.org_db, &request);
        Ok(Some(request))
    }

    pub(super) async fn thread(&self, request: &Request, author: &str, line: &str) {
        notify::thread(self.state, self.org_db, self.model, request, author, line).await;
    }

    /// Tell whoever the current step waits on (`only` these of them, when given); when it is stuck, who can help.
    pub(super) async fn ask(&self, request: &Request, title: &str, only: Option<&[String]>) {
        let step = request.current().map(|step| step.name).unwrap_or_default();
        if request.state == "stuck" {
            let mut people = crate::access::chain_service::administrators(&self.org).await.unwrap_or_default();
            people.push(request.requester.clone());
            let body = format!("{}: the step \"{step}\" has too few people who may approve it. An administrator can fix the roles and recheck it.", request.named());
            notify::tell(self.state, self.org_db, &people, "An approval is stuck", &body, request).await;
            self.thread(request, "approval", &format!("The approval is stuck: too few people may approve the step \"{step}\"")).await;
            return;
        }
        let people: Vec<String> =
            request.approvers.iter().filter(|person| only.is_none_or(|only| only.contains(person))).cloned().collect();
        notify::tell(self.state, self.org_db, &people, title, &format!("{} (step \"{step}\")", request.named()), request).await;
    }

    /// Close a request that waits. False when it was closed already.
    pub(super) async fn close(&self, request: &Request, end: &'static str, reason: &str, actor: &Actor) -> Result<bool, Refusal> {
        close(self.state, self.org_db, Some(self.model), request, end, reason, actor).await
    }

    /// The record changed: what was answered no longer counts, and the first step that applies now starts over.
    pub(super) async fn restart(&self, request: &Request, stored: &Value, version: &str, what: &str) -> Result<(), Refusal> {
        let Some((transition, approval)) = self.transition(request) else {
            return Ok(());
        };
        if !self.matches(&transition.when, stored, &request.requester, false).await? {
            self.close(request, "withdrawn", "the record no longer meets the condition of this move", &kernel()).await?;
            return Ok(());
        }
        let schema = &self.model.schema;
        let mut next = request.clone();
        next.barred = people::barred(&self.data, &schema.table, &request.record, &request.requester, None).await?;
        next.steps = self.steps(approval, stored, &request.requester).await?;
        (next.step, next.escalated, next.handed) = (0, false, Vec::new());
        let mut binds: Vec<(&'static str, Value)> = vec![
            ("id", json!(request.id)),
            ("old", json!(request.version)),
            ("version", version.into()),
            ("barred", json!(next.barred)),
            ("steps", json!(next.steps)),
        ];
        // Voided in the same breath, so that nobody who answered counts as having answered.
        let void = "UPDATE approval_answers SET void = true WHERE request = $id AND void = false RETURN NONE;";
        let mut set = String::from("state = 'approved', approvers = [], closed_at = time::now(), deadline = NONE");
        if let Some(step) = next.current() {
            // The answers are still there while this is worked out: ask as a request nobody answered.
            let fresh = Request { id: String::new(), ..next.clone() };
            let (clause, more) = self.start(&fresh, &step, approval, stored, 0, &[]).await?.set();
            set = clause;
            binds.extend(more);
        }
        let detail = json!({ "request": request.id, "version": version, "was": request.version, "changed": what });
        let rows = audited(
            &self.org,
            Event { name: "void", actor: &kernel(), plugin: &request.plugin, detail },
            &format!(
                "LET $rows = (UPDATE type::record('approval_requests', $id) SET version = $version, barred = $barred, \
                 steps = $steps, step = 0, handed = [], escalated = false, {set} \
                 WHERE state IN ['open', 'stuck'] AND version = $old); IF array::len($rows) > 0 {{ {void} }};"
            ),
            &binds,
        )
        .await?;
        if rows.is_empty() {
            return Ok(());
        }
        let request = super::request(&self.org, &request.id).await?;
        self.thread(&request, "approval", &format!("The record changed ({what}): the answers so far are void and approval starts again")).await;
        if request.state == "approved" {
            self.make_move(&request, &transition.to, "approved").await?;
        } else {
            self.ask(&request, "A record you were asked to approve changed", None).await;
        }
        changed(self.state, self.org_db, &request);
        Ok(())
    }

    /// The values the record must still hold for the move: the ones that were approved. Checked by the kernel in the
    /// write itself, so an edit after the last answer is never approved along with it.
    async fn as_approved(&self, request: &Request) -> Result<Value, Refusal> {
        let record = stored(&self.data, &request.record).await?;
        if self.version(&request.record, &record).await? != request.version {
            return Err(Refusal::Conflict("the record changed after it was approved; ask again".into()));
        }
        let schema = &self.model.schema;
        let values = schema.decode(&record);
        let mut expect = serde_json::Map::new();
        for field in schema.fields() {
            let Ok(column) = schema.column_id(&field.name) else { continue };
            let value = values.get(&field.name).cloned().unwrap_or_default();
            let was = record.get(column).filter(|value| !value.is_null());
            let one = serde_json::Map::from_iter([(field.name.clone(), value)]);
            // One that cannot be written back as it is (calculated, or no longer valid) has only the check above.
            if schema.encode_update(&one).is_ok_and(|(set, _)| set.get(column) == was) {
                expect.extend(one);
            }
        }
        Ok(Value::Object(expect))
    }

    /// Make a move of the request's workflow as the approval; a refused one closes the request as `failed`.
    pub(super) async fn make_move(&self, request: &Request, to: &str, end: &str) -> Result<bool, Refusal> {
        let moved = async {
            let (_, host) = crate::plugin_manager::api::host_for_approval(
                self.state,
                self.org_db,
                &request.plugin,
                &format!("approval-{}", request.id),
            )
            .await
            .map_err(|error| error.message)?;
            if let Some(company) =
                crate::automation::place::Company::of(self.state, self.org_db, &self.model.schema, self.scope.as_deref()).await
            {
                company.enter(&host);
            }
            let data = json!({ self.model.field(): to });
            let mut payload = json!({ "model": request.model, "id": request.record, "data": data });
            if end == "approved" {
                payload["expect"] = self.as_approved(request).await.map_err(|error| error.to_string())?;
            }
            // Boxed: a write goes through hooks and checks, which is deep.
            Box::pin(crate::kernel::kernel_command(
                &host,
                "db::update",
                payload,
            ))
            .await
            .map_err(|error| error.to_string())
        };
        let Err(why) = moved.await else {
            return Ok(true);
        };
        let reason = format!("the move to `{to}` was refused: {why}");
        audited(
            &self.org,
            Event { name: "failed", actor: &kernel(), plugin: &request.plugin, detail: json!({ "request": request.id, "reason": reason }) },
            "LET $rows = (UPDATE type::record('approval_requests', $id) SET state = 'failed', reason = $reason WHERE state = $end);",
            &[("id", json!(request.id)), ("reason", json!(reason)), ("end", end.into())],
        )
        .await?;
        let mut people = crate::access::chain_service::administrators(&self.org).await.unwrap_or_default();
        people.push(request.requester.clone());
        notify::tell(self.state, self.org_db, &people, "An approved move could not be made", &format!("{}: {reason}", request.named()), request).await;
        self.thread(request, "approval", &format!("The approval ended, but {reason}")).await;
        Ok(false)
    }
}

/// [`Case::close`], also for a request whose model no longer has an approval (no `model`: nothing in the thread).
pub(super) async fn close(
    state: &crate::state::AppState,
    org_db: &str,
    model: Option<&Approving>,
    request: &Request,
    end: &'static str,
    reason: &str,
    actor: &Actor,
) -> Result<bool, Refusal> {
    let org = state.org(org_db).await.map_err(|error| Refusal::Failed(error.to_string()))?;
    let detail = json!({ "request": request.id, "step": request.step, "version": request.version, "reason": reason });
    let rows = audited(
        &org,
        Event { name: end, actor, plugin: &request.plugin, detail },
        "LET $rows = (UPDATE type::record('approval_requests', $id) SET state = $end, reason = $reason, deadline = NONE, \
         closed_at = time::now() WHERE state IN ['open', 'stuck']);",
        &[("id", json!(request.id)), ("end", end.into()), ("reason", reason.into())],
    )
    .await?;
    if rows.is_empty() {
        return Ok(false);
    }
    let mut people = request.approvers.clone();
    people.push(request.requester.clone());
    people.retain(|person| Some(person.as_str()) != actor.person());
    let body = format!("{}: {reason}", request.named());
    notify::tell(state, org_db, &people, &format!("An approval request was {end}"), &body, request).await;
    if let Some(model) = model {
        let line = format!("The approval request was {end}: {reason}");
        notify::thread(state, org_db, model, request, actor.person().unwrap_or("approval"), &line).await;
    }
    changed(state, org_db, request);
    Ok(true)
}

/// One write of a model with an approval, from the outbox. Everything is worked out from the record as it is now, so
/// doing it again changes nothing.
pub(crate) async fn on_write(
    state: &crate::state::AppState,
    org_db: &str,
    model: &Approving,
    row: &OutboxRow,
) -> Result<(), String> {
    written(state, org_db, model, row).await.map_err(|error| error.to_string())
}

async fn written(state: &crate::state::AppState, org_db: &str, model: &Approving, row: &OutboxRow) -> Result<(), Refusal> {
    if !matches!(row.op.as_str(), "create" | "update" | "delete") {
        return Ok(());
    }
    let case = Case::of(state, org_db, model, row.scope.clone()).await?;
    let record = stored(&case.data, &row.record).await?;
    let column = model.schema.column_id(model.field()).map_err(|error| Refusal::Failed(error.to_string()))?;
    let at = record.get(column).and_then(Value::as_str).unwrap_or_default().to_string();

    let waiting = requests(&case.org, "record = $record AND state IN ['open', 'stuck']", vec![("record", row.record.clone().into())]).await?;
    for request in &waiting {
        let Some((transition, _)) = model.transition(&request.transition) else {
            case.close(request, "withdrawn", REMOVED, &kernel()).await?;
            continue;
        };
        if record.is_null() {
            case.close(request, "withdrawn", "the record was deleted", &kernel()).await?;
        } else if !transition.from.contains(&at) {
            case.close(request, "withdrawn", &format!("the record moved to `{at}`"), &kernel()).await?;
        } else {
            let version = case.version(&request.record, &record).await?;
            if version != request.version {
                case.restart(request, &record, &version, &fields(model, &row.changed)).await?;
            }
        }
    }

    // Only a write that brought the record here asks: one whose request was rejected is not asked for again by an edit.
    let arrived = row.op == "create" || (row.op == "update" && row.changed.iter().any(|changed| changed == column));
    if !arrived || record.is_null() || row.record_after.as_ref().and_then(|after| after.get(column)) != record.get(column) {
        return Ok(());
    }
    let mut requester = row.on_behalf_of.clone().or_else(|| row.actor.clone()).unwrap_or_default();
    // One approval led to the next: the person who asked first is still the one asking.
    if row.actor.as_deref() == Some(crate::kernel::host::guard::APPROVAL_ACTOR) {
        let before = requests(&case.org, "record = $record ORDER BY created_at DESC LIMIT 1", vec![("record", row.record.clone().into())]).await?;
        if let Some(before) = before.into_iter().next() {
            requester = before.requester;
        }
    }
    for transition in model.rules.approvals_from(&at) {
        if case.matches(&transition.when, &record, &requester, false).await? {
            let id = format!("{}-{}", row.key, transition.name);
            case.open(&id, transition, &row.record, &record, &requester, row.request_id.as_deref(), &asker(&requester)).await?;
        }
    }
    Ok(())
}

/// Why a request of a transition that lost its `approval` is withdrawn.
pub(super) const REMOVED: &str = "the approval was removed";

fn asker(requester: &str) -> Actor {
    if requester.starts_with("users:") { Actor::User(requester.to_string()) } else { Actor::System(requester.to_string()) }
}

/// The names of changed columns, for people.
fn fields(model: &Approving, changed: &[String]) -> String {
    let names: Vec<&str> = model
        .schema
        .fields()
        .filter(|field| model.schema.column_id(&field.name).is_ok_and(|column| changed.iter().any(|c| c == column)))
        .map(|field| field.name.as_str())
        .collect();
    if names.is_empty() { "a field".into() } else { names.join(", ") }
}
