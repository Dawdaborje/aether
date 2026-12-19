//! `approval::*`: what people do with requests, from a plugin's function or the web app. Always as the person.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use surrealdb::types::SurrealValue;

use crate::access::audit::{Actor, new_request_id};
use crate::data_model::Operation;
use crate::data_model::rules::{Transition, qualify};
use crate::databases::Db;
use crate::kernel::host::guard;
use crate::kernel::{PluginHostContext, kernel_command};
use crate::plugin_manager::{installed, surface};
use crate::state::AppState;

use super::answer::{self, Refresh, places_changed};
use super::open::REMOVED;
use super::{Approving, Case, Refusal, Request, approving, notify, people, request, requests, stored};

pub async fn command(state: &AppState, org_db: &str, user: &str, command: &str, payload: &Value) -> Result<Value, Refusal> {
    let org = state.org(org_db).await.map_err(|error| Refusal::Failed(error.to_string()))?;
    let me = Me { state, org_db, org, user };
    match command {
        "approval::pending" => me.pending(payload).await,
        "approval::of" => me.of(payload).await,
        "approval::answer" => me.answer(payload).await,
        "approval::delegate" => me.delegate(payload).await,
        "approval::withdraw" => me.withdraw(payload).await,
        "approval::recheck" => me.recheck(payload).await,
        "approval::request" => me.request(payload).await,
        "approval::away" => me.away(payload).await,
        "approval::back" => me.back().await,
        other => Err(Refusal::NotFound(format!("there is no command `{other}`"))),
    }
}

fn optional<'a>(payload: &'a Value, key: &str) -> Option<&'a str> {
    payload.get(key).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty())
}

fn text<'a>(payload: &'a Value, key: &str) -> Result<&'a str, Refusal> {
    optional(payload, key).ok_or_else(|| Refusal::Invalid(format!("`{key}` is required")))
}

#[derive(Debug, Deserialize, SurrealValue)]
struct Answer {
    request: String,
    step: i64,
    person: String,
    decision: String,
    reason: Option<String>,
    delegated_from: Option<String>,
    self_approved: bool,
    void: bool,
    at: String,
}

/// A record the person may read, where they are working.
struct Place<'a> {
    case: Case<'a>,
    person: PluginHostContext,
    /// `table:key`.
    record: String,
}

struct Me<'a> {
    state: &'a AppState,
    org_db: &'a str,
    org: Db,
    user: &'a str,
}

impl Me<'_> {
    async fn admin(&self) -> Result<bool, Refusal> {
        Ok(self.roles().await?.iter().any(|role| role == crate::roles::ORG_ADMIN))
    }

    async fn roles(&self) -> Result<Vec<String>, Refusal> {
        crate::roles::roles_of(&self.org, self.user).await.map_err(|error| Refusal::Failed(error.to_string()))
    }

    async fn models(&self) -> Result<Vec<Approving>, Refusal> {
        approving(self.state, self.org_db).await.map_err(Refusal::Failed)
    }

    /// The request, and the model it is about.
    async fn asked<'m>(&self, id: &str, models: &'m [Approving]) -> Result<(Request, &'m Approving), Refusal> {
        let request = request(&self.org, id).await?;
        let model = request.model_in(models).ok_or_else(|| Refusal::Conflict(REMOVED.into()))?;
        Ok((request, model))
    }

    async fn pending(&self, payload: &Value) -> Result<Value, Refusal> {
        let mine = payload.get("mine").and_then(Value::as_bool).unwrap_or(false);
        let filter = if mine {
            "requester = $user ORDER BY created_at DESC LIMIT 100"
        } else {
            "approvers CONTAINS $user AND state = 'open' ORDER BY created_at LIMIT 500"
        };
        let found = requests(&self.org, filter, vec![("user", self.user.into())]).await?;
        if payload.get("count").and_then(Value::as_bool).unwrap_or(false) {
            return Ok(json!({ "count": found.len() }));
        }
        let models = self.models().await?;
        Ok(json!({ "requests": self.views(&found, &models).await? }))
    }

    /// Requests as people see them, with who answered what.
    async fn views(&self, found: &[Request], models: &[Approving]) -> Result<Vec<Value>, Refusal> {
        let ids: Vec<&str> = found.iter().map(|request| request.id.as_str()).collect();
        let mut response = self
            .org
            .query(
                "SELECT request, step, person, decision, reason, delegated_from, self_approved, void, <string> at AS at \
                 FROM approval_answers WHERE request IN $ids ORDER BY at;",
            )
            .bind(("ids", json!(ids)))
            .await?
            .check()?;
        let answers: Vec<Answer> = response.take(0)?;
        let people: BTreeSet<String> = found
            .iter()
            .flat_map(|request| request.approvers.iter().chain([&request.requester]))
            .chain(answers.iter().flat_map(|answer| [&answer.person].into_iter().chain(&answer.delegated_from)))
            .cloned()
            .collect();
        let people: Vec<String> = people.into_iter().collect();
        let known = notify::names(self.state, self.org_db, &people).await;
        let names: HashMap<String, String> = people.into_iter().zip(known).collect();
        let person = |id: &str| json!({ "id": id, "name": names.get(id).map_or(id, String::as_str) });
        let admin = self.admin().await?;
        let routes = self.routes().await?;
        Ok(found
            .iter()
            .map(|request| {
                let transition = request.model_in(models).and_then(|model| model.transition(&request.transition)).map(|(t, _)| t);
                let label = transition.and_then(|t| t.label.as_deref()).unwrap_or(&request.transition);
                let steps: Vec<Value> = request
                    .steps
                    .iter()
                    .enumerate()
                    .map(|(index, step)| {
                        let given: Vec<Value> = answers
                            .iter()
                            .filter(|answer| answer.request == request.id && answer.step == index as i64)
                            .map(|answer| {
                                json!({
                                    "person": person(&answer.person), "decision": answer.decision, "reason": answer.reason,
                                    "delegated_from": answer.delegated_from.as_deref().map(person),
                                    "self_approved": answer.self_approved, "void": answer.void, "at": answer.at,
                                })
                            })
                            .collect();
                        json!({ "name": step["name"], "min": step["min"], "answers": given })
                    })
                    .collect();
                let waits = matches!(request.state.as_str(), "open" | "stuck");
                let approver = request.state == "open" && request.approvers.iter().any(|who| who == self.user);
                json!({
                    "id": request.id, "plugin": request.plugin, "model": request.model, "record": request.record,
                    "title": request.title, "transition": request.transition, "label": label,
                    "link": routes.get(&(request.plugin.clone(), request.model.clone())).map(|route| route.replace("{id}", request.key())),
                    "requester": person(&request.requester), "state": request.state, "reason": request.reason,
                    "version": request.version, "step": request.step, "steps": steps,
                    "waiting_on": request.approvers.iter().map(|who| person(who)).collect::<Vec<_>>(),
                    "step_started": request.step_started, "deadline": request.deadline,
                    "created_at": request.created_at, "closed_at": request.closed_at,
                    "can": {
                        "answer": approver, "delegate": approver,
                        "withdraw": waits && (admin || request.requester == self.user), "recheck": waits && admin,
                    },
                })
            })
            .collect())
    }

    /// The page of one record (`/orders/{id}`) of each model that has one, by plugin and model.
    async fn routes(&self) -> Result<HashMap<(String, String), String>, Refusal> {
        let core = self.state.core().await?;
        let mut routes = HashMap::new();
        for plugin in installed::list_cached(&self.state.cache, self.org_db, &self.org).await? {
            if !plugin.is_enabled {
                continue;
            }
            let pages = surface::pages_cached(&self.state.cache, &core, &plugin.plugin_name, &plugin.version).await?;
            for page in pages.iter() {
                // Only such a route is sure to show the model's own record, and a page added to another has no address.
                let own = page.route.ends_with("/{id}") && page.route.matches('{').count() == 1;
                if !own || page.component_tree.get("extends").is_some() {
                    continue;
                }
                if let Some(model) = page.component_tree.get("model").and_then(Value::as_str) {
                    routes.entry((plugin.plugin_name.clone(), model.to_string())).or_insert_with(|| page.route.clone());
                }
            }
        }
        Ok(routes)
    }

    /// The record named in `payload`, when the person may read it in the company they are working in.
    async fn place<'m>(&'m self, payload: &Value, models: &'m [Approving]) -> Result<Option<Place<'m>>, Refusal> {
        let (plugin, model, id) = (text(payload, "plugin")?, text(payload, "model")?, text(payload, "id")?);
        let Some(model) = models.iter().find(|found| found.plugin == plugin && found.model == model) else {
            return Ok(None);
        };
        let (_, person) = crate::plugin_manager::api::host_for_user(
            self.state,
            self.org_db,
            self.user,
            plugin,
            "approval",
            &new_request_id(),
        )
        .await
        .map_err(|error| Refusal::Denied(error.message))?;
        let reply = kernel_command(&person, "db::get", json!({ "model": model.model, "id": id }))
            .await
            .map_err(|error| Refusal::Denied(error.to_string()))?;
        let record = reply["data"]["id"]
            .as_str()
            .ok_or_else(|| Refusal::NotFound(format!("there is no record `{id}`")))?
            .to_string();
        let scope = match &model.schema.scope {
            Some(spec) => guard::current_scope(&person, spec).await.map_err(|error| Refusal::Failed(error.to_string()))?,
            None => None,
        };
        let case = Case::of(self.state, self.org_db, model, scope).await?;
        Ok(Some(Place { case, person, record }))
    }

    async fn of(&self, payload: &Value) -> Result<Value, Refusal> {
        let models = self.models().await?;
        let Some(place) = self.place(payload, &models).await? else {
            return Ok(json!({ "requests": [], "askable": [] }));
        };
        let mut found =
            requests(&self.org, "record = $record ORDER BY created_at DESC LIMIT 20", vec![("record", json!(place.record))]).await?;
        found.retain(|request| request.scope == place.case.scope);
        let mut askable = Vec::new();
        for transition in self.askable(&place).await? {
            let open = |request: &Request| request.transition == transition.name && matches!(request.state.as_str(), "open" | "stuck");
            if !found.iter().any(open) {
                askable.push(json!({ "name": transition.name, "label": transition.label.as_ref().unwrap_or(&transition.name) }));
            }
        }
        Ok(json!({ "requests": self.views(&found, &models).await?, "askable": askable }))
    }

    /// The moves out of the record's state that need approval and that this person could ask for: they may change the
    /// record, and could have brought it where it is.
    async fn askable<'p>(&self, place: &'p Place<'_>) -> Result<Vec<&'p Transition>, Refusal> {
        let failed = |error: crate::kernel::HostError| Refusal::Failed(error.to_string());
        let model = place.case.model;
        let Some(grant) = place.person.models.get(&model.model) else {
            return Ok(Vec::new());
        };
        if !place.person.granted_capabilities.contains("db::mutate") {
            return Ok(Vec::new());
        }
        let Some(may) = guard::scope(&place.person, grant, Operation::Write, "u").await.map_err(failed)? else {
            return Ok(Vec::new());
        };
        if !may.sql.is_empty() {
            let mut query = place
                .case
                .data
                .query(format!("SELECT VALUE <string> id FROM type::record($record) WHERE {};", may.sql))
                .bind(("record", place.record.clone()));
            for (name, value) in may.binds {
                query = query.bind((name, value));
            }
            let found: Vec<String> = query.await?.check()?.take(0)?;
            if found.is_empty() {
                return Ok(Vec::new());
            }
        }
        let record = stored(&place.case.data, &place.record).await?;
        let column = model.schema.column_id(model.field()).map_err(|error| Refusal::Failed(error.to_string()))?;
        let at = record.get(column).and_then(Value::as_str).unwrap_or_default();
        let held = self.roles().await?;
        let into: Vec<&Transition> =
            model.rules.workflow.iter().flat_map(|workflow| &workflow.transitions).filter(|t| t.to == at).collect();
        let could = into.is_empty()
            || held.iter().any(|role| role == crate::roles::ORG_ADMIN)
            || into.iter().any(|t| t.roles.is_empty() || t.roles.iter().any(|role| held.contains(&qualify(&model.plugin, role))));
        if !could {
            return Ok(Vec::new());
        }
        let mut askable = Vec::new();
        for transition in model.rules.approvals_from(at) {
            if place.case.matches(&transition.when, &record, self.user, false).await? {
                askable.push(transition);
            }
        }
        Ok(askable)
    }

    async fn request(&self, payload: &Value) -> Result<Value, Refusal> {
        let models = self.models().await?;
        let name = text(payload, "transition")?;
        let no = || Refusal::Denied(format!("you cannot ask for `{name}` on this record as it is"));
        let place = self.place(payload, &models).await?.ok_or_else(no)?;
        let transition = self.askable(&place).await?.into_iter().find(|transition| transition.name == name).ok_or_else(no)?;
        let record = stored(&place.case.data, &place.record).await?;
        let actor = Actor::User(self.user.to_string());
        let opened =
            place.case.open(&new_request_id(), transition, &place.record, &record, self.user, None, &actor).await?;
        let opened = opened.ok_or_else(|| Refusal::Conflict("approval was asked for already".into()))?;
        self.shown(&opened.id, &models).await
    }

    /// One request, as it is after what was done to it.
    async fn shown(&self, id: &str, models: &[Approving]) -> Result<Value, Refusal> {
        let request = request(&self.org, id).await?;
        Ok(self.views(std::slice::from_ref(&request), models).await?.remove(0))
    }

    async fn answer(&self, payload: &Value) -> Result<Value, Refusal> {
        let id = text(payload, "request")?;
        let approve = match text(payload, "decision")? {
            "approve" => true,
            "reject" => false,
            other => return Err(Refusal::Invalid(format!("`decision` is `approve` or `reject`, not `{other}`"))),
        };
        let reason = optional(payload, "reason");
        if !approve && reason.is_none() {
            return Err(Refusal::Invalid("say why you reject it".into()));
        }
        let models = self.models().await?;
        let (request, model) = self.asked(id, &models).await?;
        let case = Case::of(self.state, self.org_db, model, request.scope.clone()).await?;
        answer::answer(&case, id, self.user, approve, reason, optional(payload, "version")).await?;
        self.shown(id, &models).await
    }

    /// `to`, an active member who is not the person themselves.
    async fn other<'p>(&self, payload: &'p Value) -> Result<&'p str, Refusal> {
        let to = text(payload, "to")?;
        if to == self.user {
            return Err(Refusal::Invalid("pick someone other than yourself".into()));
        }
        let mut response = self
            .org
            .query("SELECT VALUE core_user_id FROM org_users WHERE core_user_id = $to AND is_active != false AND deleted_at = NONE LIMIT 1;")
            .bind(("to", to.to_string()))
            .await?
            .check()?;
        let found: Vec<String> = response.take(0)?;
        if found.is_empty() { Err(Refusal::Invalid("there is no such person here".into())) } else { Ok(to) }
    }

    async fn delegate(&self, payload: &Value) -> Result<Value, Refusal> {
        let (id, to) = (text(payload, "request")?, self.other(payload).await?);
        let models = self.models().await?;
        let (request, model) = self.asked(id, &models).await?;
        let case = Case::of(self.state, self.org_db, model, request.scope.clone()).await?;
        answer::delegate(&case, &request, self.user, to).await?;
        self.shown(id, &models).await
    }

    async fn withdraw(&self, payload: &Value) -> Result<Value, Refusal> {
        let id = text(payload, "request")?;
        let request = request(&self.org, id).await?;
        if request.requester != self.user && !self.admin().await? {
            return Err(Refusal::Denied("only who asked, or an administrator, withdraws a request".into()));
        }
        let models = self.models().await?;
        let who = notify::names(self.state, self.org_db, &[self.user.to_string()]).await.remove(0);
        let reason = match optional(payload, "reason") {
            Some(reason) => format!("{who}: {reason}"),
            None => format!("withdrawn by {who}"),
        };
        let actor = Actor::User(self.user.to_string());
        if !super::open::close(self.state, self.org_db, request.model_in(&models), &request, "withdrawn", &reason, &actor).await? {
            return Err(Refusal::Conflict(format!("the approval request is already {}", request.state)));
        }
        self.shown(id, &models).await
    }

    async fn recheck(&self, payload: &Value) -> Result<Value, Refusal> {
        let id = text(payload, "request")?;
        if !self.admin().await? {
            return Err(Refusal::Denied("an administrator rechecks a request".into()));
        }
        let models = self.models().await?;
        let (request, model) = self.asked(id, &models).await?;
        if !matches!(request.state.as_str(), "open" | "stuck") {
            return Err(Refusal::Conflict(format!("the approval request is already {}", request.state)));
        }
        let case = Case::of(self.state, self.org_db, model, request.scope.clone()).await?;
        let actor = Actor::User(self.user.to_string());
        let how = Refresh {
            event: "recheck",
            actor: &actor,
            title: "An approval now waits on you",
            clock: false,
            escalate: false,
            handed: None,
        };
        case.refresh(&request, how).await?;
        self.shown(id, &models).await
    }

    /// Set who answers for the person until when; without `to`, only say who does now.
    async fn away(&self, payload: &Value) -> Result<Value, Refusal> {
        if payload.get("to").is_none() {
            let mut response = self
                .org
                .query("SELECT to, <string> until AS until FROM approval_away WHERE person = $user AND until > time::now();")
                .bind(("user", self.user.to_string()))
                .await?
                .check()?;
            let found: Vec<Value> = response.take(0)?;
            let Some(mut away) = found.into_iter().next() else {
                return Ok(json!({ "away": null }));
            };
            let to = away["to"].as_str().unwrap_or_default().to_string();
            away["name"] = notify::names(self.state, self.org_db, &[to]).await.remove(0).into();
            return Ok(json!({ "away": away }));
        }
        let to = self.other(payload).await?;
        let until = DateTime::parse_from_rfc3339(text(payload, "until")?)
            .map_err(|_| Refusal::Invalid("`until` is a date and time, like 2030-01-31T18:00:00Z".into()))?
            .with_timezone(&Utc);
        if until <= Utc::now() {
            return Err(Refusal::Invalid("`until` has passed already".into()));
        }
        if people::leads(&people::away(&self.org).await?, to, self.user) {
            return Err(Refusal::Invalid("that person's approvals already come to you while they are away".into()));
        }
        let body = "DELETE approval_away WHERE person = $person; \
                    LET $rows = (CREATE approval_away SET person = $person, to = $to, until = <datetime> $until);";
        self.audited("away", json!({ "person": self.user, "to": to, "until": until.to_rfc3339() }), body, &[
            ("person", self.user.into()),
            ("to", to.into()),
            ("until", until.to_rfc3339().into()),
        ])
        .await?;
        let waits = |request: &Request| request.approvers.iter().any(|person| person == self.user);
        places_changed(self.state, self.org_db, &self.models().await?, &Actor::User(self.user.to_string()), waits).await?;
        Box::pin(self.away(&json!({}))).await
    }

    async fn back(&self) -> Result<Value, Refusal> {
        let body = "LET $rows = (DELETE approval_away WHERE person = $person RETURN BEFORE);";
        let ended = self.audited("back", json!({ "person": self.user }), body, &[("person", self.user.into())]).await?;
        if !ended.is_empty() {
            // Whose place each was is in the request; one that nobody could take left it stuck.
            let others = |request: &Request| request.state == "stuck" || !request.delegated.is_empty();
            places_changed(self.state, self.org_db, &self.models().await?, &Actor::User(self.user.to_string()), others).await?;
        }
        Ok(json!({ "away": null }))
    }

    async fn audited(&self, name: &'static str, detail: Value, body: &str, binds: &[(&'static str, Value)]) -> Result<Vec<Value>, Refusal> {
        let actor = Actor::User(self.user.to_string());
        super::audited(&self.org, super::Event { name, actor: &actor, plugin: "kernel", detail }, body, binds).await
    }
}
