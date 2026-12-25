//! One automation run: the actions of the version that was queued, as the automation.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use surrealdb::Surreal;
use surrealdb::engine::any::Any;
use surrealdb::types::SurrealValue;

use crate::data_model::ModelSchema;
use crate::data_model::automations::{Action, AutomationDef, Channel, Recipient, Strategy, Text};
use crate::data_model::rules::qualify;
use crate::kernel::host::automation::{automation_context, automation_context_for};
use crate::kernel::{HostError, PluginHostContext, kernel_command};
use crate::plugin_manager::runtime::PluginRuntimeError;
use crate::notifications::{Audience, Level, NewNotification};
use crate::scheduler::queue::Job;
use crate::state::AppState;

use super::place::Company;
use super::repeat::{self, Subject};
use super::{fill, setting, variables};

#[derive(Debug, Deserialize, SurrealValue)]
struct RunRow {
    plugin: String,
    name: String,
    version: String,
    outcome: String,
    record: String,
    scope: Option<String>,
    trigger: Value,
    on_behalf_of: Option<String>,
    depth: i64,
    chain: Vec<String>,
    /// What earlier attempts did.
    actions: Option<Vec<Value>>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct Stored {
    model: String,
    model_table: String,
    body: Value,
    active: bool,
    creator: Option<String>,
}

/// How a run ended short of success.
pub(super) enum Ended {
    /// Trying again would give the same answer.
    Refused(String),
    Failed(String),
}

impl Ended {
    pub(super) fn message(self) -> String {
        match self {
            Ended::Refused(message) | Ended::Failed(message) => message,
        }
    }
}

impl From<surrealdb::Error> for Ended {
    fn from(error: surrealdb::Error) -> Self {
        Ended::Failed(error.to_string())
    }
}

/// Run one automation job. An `Err` is a failure worth another attempt, as `(message, permanent)`;
/// a refused or skipped run is the job's success, and the run log says what happened.
pub async fn run(state: &AppState, org_db: &str, job: &Job) -> Result<(), (String, bool)> {
    let retry = |error: surrealdb::Error| (error.to_string(), false);
    let Some(id) = job.payload.as_ref().and_then(|payload| payload.get("run")).and_then(Value::as_str) else {
        return Err(("the job names no run".into(), true));
    };
    let db = state.org(org_db).await.map_err(|error| (error.to_string(), false))?;
    let mut response = db
        .query(
            "SELECT plugin, name, version, outcome, record, scope, trigger, on_behalf_of, depth, chain, actions \
             FROM type::record('automation_runs', $id);",
        )
        .bind(("id", id.to_string()))
        .await
        .and_then(|response| response.check())
        .map_err(retry)?;
    let rows: Vec<RunRow> = response.take(0).map_err(retry)?;
    // Done already (or deleted with its age): a job handed out twice does not act twice.
    let Some(row) = rows.into_iter().next().filter(|row| matches!(row.outcome.as_str(), "queued" | "failed")) else {
        return Ok(());
    };
    // What an earlier attempt finished is not done again.
    // shortcut: a worker that dies between an action and saving its trace repeats that action.
    let started = Instant::now();
    let mut trace = row.actions.clone().unwrap_or_default();
    let finished = trace.iter().take_while(|entry| entry["outcome"] != "failed").count();
    trace.truncate(finished);
    let max_secs = setting(state, org_db, "automation.max_run_secs", 60).await.max(1) as u64;
    let mut owner_role = None;
    let ended = match tokio::time::timeout(
        Duration::from_secs(max_secs),
        // Boxed: a `set` goes through the whole write path, which is deep.
        Box::pin(act(state, org_db, id, &row, job, &mut trace, &mut owner_role)),
    )
    .await
    {
        Ok(ended) => ended,
        Err(_) => Err(Ended::Failed("timeout".into())),
    };
    let (outcome, error) = match ended {
        Ok(None) => ("succeeded", None),
        Ok(Some(skipped)) => ("skipped", Some(skipped)),
        Err(Ended::Refused(why)) => ("refused", Some(why)),
        Err(Ended::Failed(why)) if job.attempts >= job.max_attempts => ("dead", Some(why)),
        Err(Ended::Failed(why)) => ("failed", Some(why)),
    };
    let mut set = String::from(
        "UPDATE type::record('automation_runs', $id) SET outcome = $outcome, actions = $actions, \
         started_at = time::now() - <duration> $took, duration_ms = $ms, error = ",
    );
    set.push_str(if error.is_some() { "$error;" } else { "NONE;" });
    let ms = started.elapsed().as_millis() as i64;
    db.query(set)
        .bind(("id", id.to_string()))
        .bind(("outcome", outcome))
        .bind(("actions", trace))
        .bind(("took", format!("{ms}ms")))
        .bind(("ms", ms))
        .bind(("error", error.clone()))
        .await
        .and_then(|response| response.check())
        .map_err(retry)?;
    if outcome == "dead" {
        tell_owner(state, org_db, &row, owner_role.as_deref(), error.as_deref().unwrap_or_default()).await;
    }
    match outcome {
        "failed" | "dead" => Err((format!("{}.{}: {}", row.plugin, row.name, error.unwrap_or_default()), false)),
        _ => Ok(()),
    }
}

/// Carry out the actions in order, stopping at the first that does not work. `Ok(Some(why))` is a
/// run that was not to happen.
async fn act(
    state: &AppState,
    org_db: &str,
    id: &str,
    row: &RunRow,
    job: &Job,
    trace: &mut Vec<Value>,
    owner_role: &mut Option<String>,
) -> Result<Option<String>, Ended> {
    let db = state.org(org_db).await.map_err(|error| Ended::Failed(error.to_string()))?;
    let mut response = db
        .query(
            "SELECT model, model_table, body, active, creator FROM automation_definitions \
             WHERE plugin = $plugin AND name = $name AND version = $version;\
             SELECT VALUE enabled FROM type::record('automation_state', [$plugin, $name]);",
        )
        .bind(("plugin", row.plugin.clone()))
        .bind(("name", row.name.clone()))
        .bind(("version", row.version.clone()))
        .await?
        .check()?;
    let stored: Vec<Stored> = response.take(0)?;
    let enabled: Vec<bool> = response.take(1)?;
    let Some(stored) = stored.into_iter().next().filter(|stored| stored.active) else {
        return Err(Ended::Refused("version_gone".into()));
    };
    if enabled.first() == Some(&false) {
        return Ok(Some("disabled".into()));
    }
    let mut definition = AutomationDef::stored(&stored.model, &stored.model_table, &row.version, stored.body)
        .map_err(Ended::Refused)?;
    definition.creator = stored.creator;
    if let Some(creator) = &definition.creator
        && !Box::pin(super::creator::may(state, org_db, creator, &row.plugin, &definition, Some(&row.record), row.scope.as_deref()))
            .await
            .map_err(|error| Ended::Failed(error.to_string()))?
    {
        return Err(Ended::Refused("creator".into()));
    }
    owner_role.clone_from(&definition.owner_role.as_ref().map(|role| qualify(&row.plugin, role)));

    let (_, base) = crate::plugin_manager::api::host_for_automation(
        state,
        org_db,
        &row.plugin,
        &format!("automation:{}", row.name),
        &format!("automation-{}", job.key),
    )
    .await
    .map_err(|error| match error.permanent {
        true => Ended::Refused(error.message),
        false => Ended::Failed(error.message),
    })?;
    let schema = base
        .models
        .get(&definition.model)
        .and_then(|grant| grant.schema.clone())
        .ok_or_else(|| Ended::Refused(format!("no model `{}`", definition.model)))?;
    let ctx = automation_context(
        &base,
        &definition,
        row.on_behalf_of.clone(),
        u32::try_from(row.depth + 1).unwrap_or(u32::MAX),
        row.chain.clone(),
    )
    .await
    .map_err(ended)?;
    let company = Company::of(state, org_db, &schema, row.scope.as_deref()).await;
    if let Some(company) = &company {
        company.enter(&ctx);
    }
    let known = known_to(&ctx, &schema, &definition, &row.record, row.trigger.clone()).await?;
    let company = company.as_ref();
    let step = Step { state, org_db, row, job, definition: &definition, ctx: &ctx, known: &known, run: id, company };
    // When a series' day comes only its copy is made; the other actions were for the write that started it.
    let repeating = row.trigger["kind"] == repeat::OP;
    let subject = Subject { plugin: &row.plugin, record: &row.record, scope: row.scope.as_deref(), chain: &row.chain };
    let actions = definition.actions.iter().filter(|action| !repeating || matches!(action, Action::Repeat(_)));
    for action in actions.skip(trace.len()) {
        let (kind, done) = match action {
            Action::Set(values) => (
                "set",
                kernel_command(
                    &ctx,
                    "db::update",
                    json!({ "model": definition.model, "id": row.record, "data": fill(&Value::Object(values.clone()), &known) }),
                )
                .await
                .map(|_| None)
                .map_err(ended),
            ),
            Action::Notify { to, text, via, link } => ("notify", step.notify(to, text, via, link.as_deref()).await),
            Action::Call { action, with } => ("call", step.call(action, with).await),
            Action::Assign { field, from_role, strategy } => ("assign", step.assign(field, from_role, *strategy).await),
            Action::Repeat(rule) if repeating => (
                "repeat",
                Box::pin(repeat::copy(state, org_db, &ctx, &schema, &definition, rule, &known, &subject))
                    .await
                    .map(|()| None)
                    .map_err(ended),
            ),
            Action::Repeat(rule) => (
                "repeat",
                Box::pin(repeat::begin(state, org_db, &schema, &definition, rule, &subject))
                    .await
                    .map_err(|error| Ended::Failed(error.to_string())),
            ),
        };
        let (outcome, detail) = match &done {
            Ok(None) => ("succeeded", None),
            // This action was not to happen; the ones after it still are.
            Ok(Some(why)) => ("refused", Some(*why)),
            Err(Ended::Refused(why)) => ("refused", Some(why.as_str())),
            Err(Ended::Failed(why)) => ("failed", Some(why.as_str())),
        };
        trace.push(json!({ "kind": kind, "outcome": outcome, "detail": detail }));
        db.query("UPDATE type::record('automation_runs', $id) SET actions = $actions;")
            .bind(("id", id.to_string()))
            .bind(("actions", trace.clone()))
            .await?
            .check()?;
        done?;
    }
    Ok(None)
}

/// What `$record`, `$old`, `$actor` and placeholders stand for: only the fields the automation's
/// role may read.
pub(super) async fn known_to(
    ctx: &PluginHostContext,
    schema: &ModelSchema,
    definition: &AutomationDef,
    record: &str,
    trigger: Value,
) -> Result<HashMap<String, Value>, surrealdb::Error> {
    let mut known = variables(
        schema,
        trigger.get("record_before"),
        trigger.get("record_after"),
        trigger.get("actor").and_then(Value::as_str),
    );
    // shortcut: a deleted record cannot be asked, so its values are not available.
    let visible = match kernel_command(ctx, "db::get", json!({ "model": definition.model, "id": record })).await {
        Ok(reply) => reply["data"].clone(),
        Err(HostError::Db(error)) => return Err(error),
        Err(_) => Value::Null,
    };
    known.retain(|name, _| match name.split_once('.') {
        Some((_, field)) => visible.get(field).is_some(),
        None => true,
    });
    Ok(known)
}

/// The people a `notify` is for.
pub(super) async fn recipients(
    db: &Surreal<Any>,
    plugin: &str,
    to: &[Recipient],
    known: &HashMap<String, Value>,
) -> Result<Vec<String>, surrealdb::Error> {
    let mut actors = Vec::new();
    for recipient in to {
        match recipient {
            Recipient::Field(field) => {
                actors.extend(known.get(&format!("record.{field}")).and_then(Value::as_str).map(str::to_string))
            }
            Recipient::Role(role) => actors.extend(holders(db, &qualify(plugin, role)).await?),
            Recipient::User(user) => actors.push(user.clone()),
        }
    }
    actors.sort();
    actors.dedup();
    Ok(actors)
}

/// What `notify` and `call` work with.
struct Step<'a> {
    company: Option<&'a Company>,
    state: &'a AppState,
    org_db: &'a str,
    row: &'a RunRow,
    job: &'a Job,
    definition: &'a AutomationDef,
    ctx: &'a PluginHostContext,
    known: &'a HashMap<String, Value>,
    run: &'a str,
}

impl Step<'_> {
    async fn notify(
        &self,
        to: &[Recipient],
        text: &Text,
        via: &[Channel],
        link: Option<&str>,
    ) -> Result<Option<&'static str>, Ended> {
        let db = self.state.org(self.org_db).await.map_err(|error| Ended::Failed(error.to_string()))?;
        let mut actors = recipients(&db, &self.row.plugin, to, self.known).await?;
        if let Some(company) = self.company {
            actors = company.members(self.state, self.org_db, &self.row.plugin, actors).await;
        }
        if actors.is_empty() {
            return Ok(Some("nobody"));
        }
        // Each channel is a message to each person.
        if !self.within_cap(actors.len() * via.len()).await? {
            return Ok(Some("messages"));
        }
        let (subject, body) = words(self.state, self.org_db, &self.row.plugin, text, self.known).await?;
        // In-app first: an email that is refused never takes back a notice already sent.
        if via.contains(&Channel::App) {
            let notice = NewNotification {
                source: self.row.plugin.clone(),
                level: Level::Info,
                title: subject.clone(),
                body: Some(body.clone()),
                link: link.map(|link| render(link, self.known)),
                payload: None,
                audience: Audience::Actors { actors: actors.clone() },
                expires_in_secs: None,
            };
            self.state.notify(self.org_db, notice).await.map_err(|error| Ended::Failed(error.to_string()))?;
        }
        if via.contains(&Channel::Email) {
            return self.email(&actors, &subject, &body).await;
        }
        Ok(None)
    }

    /// Email `subject` and `body` to the address on each person's account, through `communication::send`.
    async fn email(&self, actors: &[String], subject: &str, body: &str) -> Result<Option<&'static str>, Ended> {
        let granted = &self.ctx.granted_capabilities;
        if !["communication::send", "email::send"].iter().all(|cap| granted.contains(*cap)) {
            return Ok(Some("capability"));
        }
        if crate::messaging::check_configured(self.state, self.org_db, "email").await.is_err() {
            return Ok(Some("email is not set up"));
        }
        let core = self.state.core().await.map_err(|error| Ended::Failed(error.to_string()))?;
        let mut addresses = Vec::new();
        for actor in actors {
            if let Some(address) = crate::member_mail::email_for_user(&core, actor).await {
                addresses.push(address);
            }
        }
        if addresses.is_empty() {
            return Ok(Some("no email"));
        }
        for chunk in addresses.chunks(crate::messaging::message::MAX_RECIPIENTS) {
            let message = json!({ "type": "email", "to": chunk, "subject": subject, "text": body });
            match kernel_command(self.ctx, "communication::send", message).await {
                Ok(_) => {}
                Err(HostError::Db(error)) => return Err(Ended::Failed(error.to_string())),
                Err(_) => return Ok(Some("email refused")),
            }
        }
        Ok(None)
    }

    /// Run a plugin's declared action as the automation.
    async fn call(&self, action: &str, with: &Map<String, Value>) -> Result<Option<&'static str>, Ended> {
        let (plugin, name) = action
            .split_once('.')
            .ok_or_else(|| Ended::Refused(format!("`{action}` is not `<plugin>.<action>`")))?;
        let (loaded, base) = crate::plugin_manager::api::host_for_automation(
            self.state,
            self.org_db,
            plugin,
            &format!("automation:{}", self.row.name),
            &format!("automation-{}", self.job.key),
        )
        .await
        .map_err(|error| match error.permanent {
            true => Ended::Refused(error.message),
            false => Ended::Failed(error.message),
        })?;
        let declared = loaded
            .manifest
            .automation_action
            .iter()
            .find(|declared| declared.name == name)
            .ok_or_else(|| Ended::Refused(format!("`{plugin}` offers no action `{name}`")))?;
        if !declared.capability.is_empty() && !self.ctx.granted_capabilities.contains(&declared.capability) {
            return Err(Ended::Refused("capability".into()));
        }
        // Anything with an effect (`money`, `message`) counts toward the hourly cap.
        if !declared.effects.is_empty() && !self.within_cap(1).await? {
            return Ok(Some("messages"));
        }
        let function = declared.function.clone();
        let ctx = automation_context_for(
            &base,
            &self.row.plugin,
            self.definition,
            self.row.on_behalf_of.clone(),
            u32::try_from(self.row.depth + 1).unwrap_or(u32::MAX),
            self.row.chain.clone(),
        )
        .await
        .map_err(ended)?;
        if let Some(company) = self.company {
            company.enter(&ctx);
        }
        let values = |prefix: &str| -> Map<String, Value> {
            self.known
                .iter()
                .filter_map(|(name, value)| Some((name.strip_prefix(prefix)?.to_string(), value.clone())))
                .collect()
        };
        let mut record = values("record.");
        record.insert("id".into(), self.row.record.clone().into());
        let mut payload = Map::from_iter([
            ("record".to_string(), Value::Object(record)),
            ("before".to_string(), Value::Object(values("old."))),
            ("automation".to_string(), self.row.name.clone().into()),
            ("run".to_string(), self.run.into()),
        ]);
        payload.extend(with.iter().map(|(key, value)| (key.clone(), fill(value, self.known))));
        self.state
            .plugin_runtime
            .invoke(loaded, &function, Value::Object(payload), ctx)
            .await
            .map_err(|error| match error.root() {
                PluginRuntimeError::Busy
                | PluginRuntimeError::CompileQueueFull
                | PluginRuntimeError::CompileTimeout { .. } => Ended::Failed(error.to_string()),
                _ => Ended::Refused(error.to_string()),
            })?;
        Ok(None)
    }

    /// Give the record to one of the role's holders.
    async fn assign(&self, field: &str, role: &str, strategy: Strategy) -> Result<Option<&'static str>, Ended> {
        let db = self.state.org(self.org_db).await.map_err(|error| Ended::Failed(error.to_string()))?;
        let mut people = holders(&db, &qualify(&self.row.plugin, role)).await?;
        people.sort();
        people.dedup();
        if let Some(company) = self.company {
            people = company.members(self.state, self.org_db, &self.row.plugin, people).await;
        }
        if people.is_empty() {
            return Err(Ended::Refused(format!("no one holds `{role}`")));
        }
        let person = match strategy {
            Strategy::RoundRobin => {
                // Read and advanced in one statement, so two runs never take the same turn.
                let mut response = db
                    .query(
                        "UPSERT type::record('automation_state', [$plugin, $name]) SET plugin = $plugin, \
                         name = $name, counters.turn += 1 RETURN VALUE counters.turn;",
                    )
                    .bind(("plugin", self.row.plugin.clone()))
                    .bind(("name", self.row.name.clone()))
                    .await?
                    .check()?;
                let turn: Vec<i64> = response.take(0)?;
                let turn = usize::try_from(turn.first().copied().unwrap_or(1) - 1).unwrap_or(0);
                people[turn % people.len()].clone()
            }
            Strategy::LeastLoaded => self.least_loaded(field, people).await?,
        };
        let mut data = Map::new();
        data.insert(field.to_string(), person.into());
        kernel_command(
            self.ctx,
            "db::update",
            json!({ "model": self.definition.model, "id": self.row.record, "data": data }),
        )
        .await
        .map_err(ended)?;
        Ok(None)
    }

    /// Whoever holds the fewest open records: all of them, less those in a state with no way out.
    async fn least_loaded(&self, field: &str, people: Vec<String>) -> Result<String, Ended> {
        let workflow = self
            .ctx
            .models
            .get(&self.definition.model)
            .and_then(|grant| grant.rules.as_ref())
            .and_then(|rules| rules.workflow.as_ref());
        let closed: Vec<(&str, &str)> = workflow
            .map(|flow| {
                let mut states: Vec<&str> = flow.transitions.iter().map(|step| step.to.as_str()).collect();
                states.sort();
                states.dedup();
                states
                    .into_iter()
                    .filter(|state| !flow.transitions.iter().any(|step| step.from.iter().any(|from| from == state)))
                    .map(|state| (flow.field.as_str(), state))
                    .collect()
            })
            .unwrap_or_default();
        let count = async |filter: Map<String, Value>| -> Result<i64, Ended> {
            let reply = kernel_command(self.ctx, "db::count", json!({ "model": self.definition.model, "filter": filter }))
                .await
                .map_err(ended)?;
            reply["data"]
                .as_i64()
                .or_else(|| reply["count"].as_i64())
                .ok_or_else(|| Ended::Refused(format!("records could not be counted: {reply}")))
        };
        let mut best: Option<(i64, String)> = None;
        for person in people {
            let mut mine = Map::new();
            mine.insert(field.to_string(), person.clone().into());
            let mut open = count(mine.clone()).await?;
            for (state_field, state) in &closed {
                let mut done = mine.clone();
                done.insert(state_field.to_string(), (*state).into());
                open -= count(done).await?;
            }
            if best.as_ref().is_none_or(|(fewest, _)| open < *fewest) {
                best = Some((open, person));
            }
        }
        best.map(|(_, person)| person).ok_or_else(|| Ended::Refused("no one to give it to".into()))
    }

    /// Count `messages` against the organization's hourly cap; false: they do not fit.
    async fn within_cap(&self, messages: usize) -> Result<bool, Ended> {
        let cap = setting(self.state, self.org_db, "automation.max_messages_per_hour", 500).await;
        let db = self.state.org(self.org_db).await.map_err(|error| Ended::Failed(error.to_string()))?;
        let mut response = db
            .query(
                "UPSERT type::record('automation_state', ['', 'messages']) SET plugin = '', name = 'messages', \
                 counters = { hour: $hour, count: IF counters.hour = $hour { counters.count } ELSE { 0 } };\
                 UPDATE type::record('automation_state', ['', 'messages']) SET counters.count += $n \
                 WHERE counters.count + $n <= $cap RETURN VALUE counters.count;",
            )
            .bind(("hour", chrono::Utc::now().format("%Y-%m-%dT%H").to_string()))
            .bind(("n", messages as i64))
            .bind(("cap", cap))
            .await?
            .check()?;
        let taken: Vec<i64> = response.take(1)?;
        Ok(!taken.is_empty())
    }
}

/// The record's readable fields as a catalog message's parameters: `record.title` is `{title}`.
pub(super) fn params(known: &HashMap<String, Value>) -> Map<String, Value> {
    known
        .iter()
        .filter_map(|(key, value)| Some((key.strip_prefix("record.")?.to_string(), value.clone())))
        .collect()
}

/// The subject and body a `notify` says: its own text, or its template in the server's language.
pub(super) async fn words(
    state: &AppState,
    org_db: &str,
    plugin: &str,
    text: &Text,
    known: &HashMap<String, Value>,
) -> Result<(String, String), Ended> {
    let name = match text {
        Text::Inline { title, body } => return Ok((render(title, known), render(body, known))),
        Text::Template(name) => name,
    };
    let translator = crate::pages_api::translator_in(state, org_db)
        .await
        .map_err(|error| Ended::Failed(error.to_string()))?;
    let chain = aether_localization::fallback_chain(&[Some(state.config.i18n.default_locale.as_str())]);
    let params = params(known);
    // Checked when the plugin loaded; gone only if its catalogs changed since.
    let say = |part: &str| {
        translator
            .translate(plugin, &format!("{name}.{part}"), &params, &chain)
            .ok_or_else(|| Ended::Refused(format!("the template `{name}` has no `{part}`")))
    };
    Ok((say("subject")?, say("body")?))
}

/// `{{field}}` replaced by the record's value; a field that is not there renders empty.
pub(super) fn render(template: &str, known: &HashMap<String, Value>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, (name, after))) =
        rest.split_once("{{").and_then(|(before, tail)| Some((before, tail.split_once("}}")?)))
    {
        out.push_str(before);
        match known.get(&format!("record.{}", name.trim())) {
            Some(Value::String(text)) => out.push_str(text),
            Some(Value::Null) | None => {}
            Some(other) => out.push_str(&other.to_string()),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Everyone who holds `role`.
pub(crate) async fn holders(db: &Surreal<Any>, role: &str) -> Result<Vec<String>, surrealdb::Error> {
    let mut response = db
        .query(
            "SELECT VALUE org_user.core_user_id FROM org_user_roles \
             WHERE role.name = $role AND deleted_at = NONE AND org_user.deleted_at = NONE \
             AND org_user.is_active != false;",
        )
        .bind(("role", role.to_string()))
        .await?
        .check()?;
    response.take(0)
}

/// A database that could not answer may answer next time; anything the kernel said no to will not change.
fn ended(error: HostError) -> Ended {
    match error {
        HostError::Db(error) => Ended::Failed(error.to_string()),
        other => Ended::Refused(other.to_string()),
    }
}

/// A run that used up its attempts: whoever looks after the automation is told.
async fn tell_owner(state: &AppState, org_db: &str, row: &RunRow, owner_role: Option<&str>, error: &str) {
    let sent = async {
        let db = state.org(org_db).await.map_err(|error| error.to_string())?;
        let mut people: Vec<String> = Vec::new();
        if let Some(role) = owner_role {
            people = holders(&db, role).await.map_err(|error| error.to_string())?;
        }
        if people.is_empty() {
            people = crate::access::chain_service::administrators(&db).await.map_err(|error| error.to_string())?;
        }
        people.sort();
        people.dedup();
        if people.is_empty() {
            return Err("there is nobody to tell".to_string());
        }
        let notice = NewNotification {
            source: "kernel".into(),
            level: Level::Error,
            title: format!("Automation {}.{} gave up", row.plugin, row.name),
            body: Some(format!("It failed on {}: {error}", row.record)),
            link: None,
            payload: None,
            audience: Audience::Actors { actors: people },
            expires_in_secs: None,
        };
        crate::notifications::send(&db, &state.notifications, org_db, notice)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    };
    if let Err(error) = sent.await {
        log::warn!("{org_db}: a dead automation run of {}.{} was not reported: {error}", row.plugin, row.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_drop_the_record_prefix_and_keep_values() {
        let known: HashMap<String, Value> =
            [("record.title", json!("a")), ("record.points", json!(3)), ("now", json!("x"))]
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect();
        assert_eq!(Value::Object(params(&known)), json!({ "title": "a", "points": 3 }));
    }
}
