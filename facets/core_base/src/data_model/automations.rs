//! Automations as data: a plugin's `automations/<model>.json`, read and checked when it loads.
//! See `docs/architecture/automation.md`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::definition::{FieldDef, FieldType, ModelDef};
use super::query::Filter;
use super::rules::{RuleSet, collect_variables, qualify, variable_name};
use super::runtime::check_type;
use crate::scheduler::schedule::{CalendarStep, Recurrence};
use crate::scheduler::tasks::CatchUp;

/// Where a plugin's automation files are, relative to the package.
pub const AUTOMATION_DIR: &str = "automations";

/// A function a plugin lets automations call (`[[automation_action]]`), with its schema read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionSpec {
    pub plugin: String,
    pub name: String,
    pub function: String,
    pub capability: String,
    /// `money` or `message`.
    #[serde(default)]
    pub effects: Vec<String>,
    /// JSON Schema of the call's `with`.
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AutomationDef {
    pub name: String,
    pub model: String,
    /// The model's storage table (its id): how a write is matched to its automations, whoever makes it.
    #[serde(rename = "model_table")]
    pub table: String,
    /// First 16 hex of the SHA-256 of the definition: a run records which one it ran.
    pub version: String,
    #[serde(skip)]
    pub on: Vec<Trigger>,
    #[serde(skip)]
    pub when: Option<Filter>,
    pub act_as: String,
    pub owner_role: Option<String>,
    #[serde(skip)]
    pub actions: Vec<Action>,
    /// The definition as written, kept so an old version stays readable and runnable.
    pub body: Value,
    /// Who saved it at run time; none for a plugin's own, which acts as `act_as`.
    #[serde(skip)]
    pub creator: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trigger {
    Create,
    /// Any change, or only a change to one of `fields`.
    Update { fields: Vec<String> },
    Delete,
    Schedule { cron: Option<String>, every: Option<String> },
    Manual,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Set(Map<String, Value>),
    Notify {
        to: Vec<Recipient>,
        text: Text,
        via: Vec<Channel>,
        link: Option<String>,
    },
    /// `action` is `<plugin>.<action>`.
    Call { action: String, with: Map<String, Value> },
    Assign {
        field: String,
        from_role: String,
        strategy: Strategy,
    },
    Repeat(Repeat),
}

/// A new record made from this one, again and again.
#[derive(Debug, Clone, PartialEq)]
pub struct Repeat {
    pub step: CalendarStep,
    /// The last day a copy may be made.
    pub until: Option<chrono::NaiveDate>,
    /// Fields taken over, child rows included.
    pub copy: Vec<String>,
    /// Fields given a value of their own; `$today` is the day the copy is made.
    pub reset: Map<String, Value>,
    pub catch_up: CatchUp,
}

/// The link a copy points back with, when its model has one of this name to itself.
pub const REPEAT_OF: &str = "repeat_of";

#[derive(Debug, Clone, PartialEq)]
pub enum Recipient {
    /// The user id in this field of the record.
    Field(String),
    Role(String),
    User(String),
}

/// What a `notify` says: written in the step, or a template from the plugin's catalogs.
#[derive(Debug, Clone, PartialEq)]
pub enum Text {
    /// `{{field}}` placeholders.
    Inline { title: String, body: String },
    /// The catalog keys `<name>.subject` and `<name>.body`.
    Template(String),
}

/// Where a `notify` is delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    App,
    Email,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    RoundRobin,
    LeastLoaded,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    model: String,
    automations: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAutomation {
    name: String,
    /// What people see. Only kept in the body; `name` is what the kernel goes by.
    #[serde(default)]
    #[allow(dead_code)]
    label: Option<String>,
    on: RawTrigger,
    #[serde(default)]
    when: Option<Map<String, Value>>,
    #[serde(default)]
    act_as: String,
    #[serde(default)]
    owner_role: Option<String>,
    #[serde(rename = "do")]
    actions: Vec<RawAction>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTrigger {
    #[serde(default)]
    create: bool,
    #[serde(default)]
    update: Option<RawUpdate>,
    #[serde(default)]
    delete: bool,
    #[serde(default)]
    schedule: Option<RawSchedule>,
    #[serde(default)]
    manual: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawUpdate {
    Any(bool),
    Fields { fields: Vec<String> },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSchedule {
    #[serde(default)]
    cron: Option<String>,
    #[serde(default)]
    every: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAction {
    #[serde(default)]
    set: Option<Map<String, Value>>,
    #[serde(default)]
    notify: Option<RawNotify>,
    #[serde(default)]
    call: Option<String>,
    #[serde(default)]
    with: Option<Map<String, Value>>,
    #[serde(default)]
    assign: Option<RawAssign>,
    #[serde(default)]
    repeat: Option<RawRepeat>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRepeat {
    every: String,
    #[serde(default)]
    on_day: Option<u32>,
    #[serde(default)]
    until: Option<String>,
    copy: Vec<String>,
    #[serde(default)]
    reset: Map<String, Value>,
    #[serde(default)]
    catch_up: CatchUp,
}

impl RawRepeat {
    fn read(self) -> Result<Repeat, String> {
        Ok(Repeat {
            step: CalendarStep::parse(&self.every, self.on_day).map_err(|error| format!("repeat: {error}"))?,
            until: self
                .until
                .map(|text| text.parse().map_err(|_| format!("repeat: `until` is a date such as 2027-12-31, not `{text}`")))
                .transpose()?,
            copy: self.copy,
            reset: self.reset,
            catch_up: self.catch_up,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNotify {
    to: OneOrMany,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    template: Option<String>,
    /// Strings, so `sms` is told why rather than refused as an unknown word.
    #[serde(default)]
    via: Option<Vec<String>>,
    #[serde(default)]
    link: Option<String>,
}

impl RawNotify {
    /// What it says and where it goes, or what is wrong with them.
    fn text_and_via(&self) -> Result<(Text, Vec<Channel>), String> {
        let text = match (&self.template, &self.title, &self.body) {
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                return Err("`notify` has a `template` or a `title` and `body`, not both".into());
            }
            (Some(name), None, None) => {
                let fits = !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.');
                if !fits {
                    return Err(format!("the template `{name}` is not lowercase letters, digits, `_` and `.`"));
                }
                Text::Template(name.clone())
            }
            (None, None, _) => return Err("`notify` needs a `template`, or a `title` and a `body`".into()),
            (None, Some(_), None) => return Err("`notify` has a `title` but no `body`".into()),
            (None, Some(title), Some(body)) => Text::Inline { title: title.clone(), body: body.clone() },
        };
        let via = match &self.via {
            None => vec![Channel::App],
            Some(names) if names.is_empty() => return Err("`via` names no channel".into()),
            Some(names) => names
                .iter()
                .map(|name| match name.as_str() {
                    "app" => Ok(Channel::App),
                    "email" => Ok(Channel::Email),
                    "sms" => Err("`via: sms` is not available: accounts have no phone number yet".to_string()),
                    other => Err(format!("`via` is `app` or `email`, not `{other}`")),
                })
                .collect::<Result<Vec<_>, _>>()?,
        };
        Ok((text, via))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAssign {
    field: String,
    from: String,
    strategy: Strategy,
}

/// Read and check a plugin's automation files. `roles` are the ones the plugin declares and
/// `actions` its own and its dependencies'. Calls into an `unchecked` plugin (a dependency that
/// is not at hand) are not checked. Every problem found is reported.
pub fn parse_all(
    plugin: &str,
    files: &[(String, String)],
    models: &[ModelDef],
    rules: &[RuleSet],
    roles: &[String],
    actions: &[ActionSpec],
    unchecked: &[String],
) -> Result<Vec<AutomationDef>, Vec<String>> {
    let mut problems = Vec::new();
    let mut found: Vec<AutomationDef> = Vec::new();
    for (file, text) in files {
        let raw: RawFile = match serde_json::from_str(text) {
            Ok(raw) => raw,
            Err(error) => {
                problems.push(format!("{file}: {error}"));
                continue;
            }
        };
        let Some(model) = models.iter().find(|m| m.name == raw.model) else {
            problems.push(format!("{file}: there is no model `{}` in this plugin", raw.model));
            continue;
        };
        let context = Context {
            plugin,
            model,
            rules: rules.iter().find(|set| set.model == raw.model),
            roles,
            actions,
            unchecked,
            saved: false,
        };
        for body in raw.automations {
            let name = body.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
            let at = format!("{file}: automation `{name}`");
            match RawAutomation::deserialize(&body) {
                Err(error) => problems.push(format!("{at}: {error}")),
                Ok(automation) => {
                    let mut wrong = Vec::new();
                    let def = context.build(automation, body, &mut wrong);
                    if found.iter().any(|other| other.name == def.name) {
                        wrong.push(format!("two automations are named `{name}`"));
                    }
                    problems.extend(wrong.into_iter().map(|problem| format!("{at}: {problem}")));
                    found.push(def);
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

/// One definition saved at run time, checked as a plugin's files are. It names no role: it will
/// run with its creator's. Which moves and which calls that allows is decided when it runs.
pub fn parse_saved(
    plugin: &str,
    model: &ModelDef,
    roles: &[String],
    unchecked: &[String],
    body: Value,
) -> Result<AutomationDef, Vec<String>> {
    let raw = RawAutomation::deserialize(&body).map_err(|error| vec![error.to_string()])?;
    let mut wrong = Vec::new();
    if raw.name.is_empty() || !raw.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        wrong.push("a name is lowercase letters, digits and `_`".into());
    }
    if !raw.act_as.is_empty() {
        wrong.push("`act_as` is for a plugin's own automations".into());
    }
    let context = Context { plugin, model, rules: None, roles, actions: &[], unchecked, saved: true };
    let definition = context.build(raw, body, &mut wrong);
    // What happened to a removed record cannot be checked against what the creator may read.
    if definition.on.contains(&Trigger::Delete) {
        wrong.push("`delete` is for a plugin's own automations".into());
    }
    if wrong.is_empty() { Ok(definition) } else { Err(wrong) }
}

impl AutomationDef {
    /// Its `repeat`; an automation has at most one.
    pub fn repeat(&self) -> Option<&Repeat> {
        self.actions.iter().find_map(|action| match action {
            Action::Repeat(repeat) => Some(repeat),
            _ => None,
        })
    }

    /// The templates its `notify` steps name.
    pub fn templates(&self) -> impl Iterator<Item = &str> {
        self.actions.iter().filter_map(|action| match action {
            Action::Notify { text: Text::Template(name), .. } => Some(name.as_str()),
            _ => None,
        })
    }

    /// An installed definition read back: what was checked at load, so nothing is checked here.
    /// `when` stays in `body`: it is filled in with the triggering record's values before use.
    pub fn stored(model: &str, table: &str, version: &str, body: Value) -> Result<Self, String> {
        let raw = RawAutomation::deserialize(&body).map_err(|error| error.to_string())?;
        let mut on = Vec::new();
        if raw.on.create {
            on.push(Trigger::Create);
        }
        match raw.on.update {
            Some(RawUpdate::Any(true)) => on.push(Trigger::Update { fields: Vec::new() }),
            Some(RawUpdate::Fields { fields }) => on.push(Trigger::Update { fields }),
            Some(RawUpdate::Any(false)) | None => {}
        }
        if raw.on.delete {
            on.push(Trigger::Delete);
        }
        if let Some(RawSchedule { cron, every }) = raw.on.schedule {
            on.push(Trigger::Schedule { cron, every });
        }
        if raw.on.manual {
            on.push(Trigger::Manual);
        }
        let actions = raw
            .actions
            .into_iter()
            .map(|action| {
                if let Some(set) = action.set {
                    Ok(Action::Set(set))
                } else if let Some(notify) = action.notify {
                    let (text, via) = notify.text_and_via()?;
                    Ok(Action::Notify {
                        to: match notify.to {
                            OneOrMany::One(one) => vec![one],
                            OneOrMany::Many(many) => many,
                        }
                        .iter()
                        .map(|to| recipient(to))
                        .collect(),
                        text,
                        via,
                        link: notify.link,
                    })
                } else if let Some(call) = action.call {
                    Ok(Action::Call { action: call, with: action.with.unwrap_or_default() })
                } else if let Some(assign) = action.assign {
                    Ok(Action::Assign {
                        from_role: assign.from.trim_start_matches("role:").to_string(),
                        field: assign.field,
                        strategy: assign.strategy,
                    })
                } else if let Some(repeat) = action.repeat {
                    repeat.read().map(Action::Repeat)
                } else {
                    Err("an action does nothing".to_string())
                }
            })
            .collect::<Result<_, String>>()?;
        Ok(AutomationDef {
            name: raw.name,
            model: model.to_string(),
            table: table.to_string(),
            version: version.to_string(),
            on,
            when: None,
            act_as: raw.act_as,
            owner_role: raw.owner_role,
            actions,
            body,
            creator: None,
        })
    }
}

/// The template keys `defs` use that `has` does not know, one problem each. `has` answers whether
/// the plugin's base-language catalog holds a key.
pub fn missing_templates(defs: &[AutomationDef], has: impl Fn(&str) -> bool) -> Vec<String> {
    let mut problems = Vec::new();
    for def in defs {
        for name in def.templates() {
            for part in ["subject", "body"] {
                let key = format!("{name}.{part}");
                if !has(&key) {
                    problems.push(format!(
                        "automation `{}`: the template `{name}` needs `{key}` in the base-language catalog",
                        def.name
                    ));
                }
            }
        }
    }
    problems
}

/// A `to` entry of a definition that was already checked.
fn recipient(text: &str) -> Recipient {
    if let Some(name) = text.strip_prefix("$record.") {
        Recipient::Field(name.to_string())
    } else if let Some(role) = text.strip_prefix("role:") {
        Recipient::Role(role.to_string())
    } else {
        Recipient::User(text.trim_start_matches("user:").to_string())
    }
}

/// What one file's automations are checked against.
struct Context<'a> {
    plugin: &'a str,
    model: &'a ModelDef,
    rules: Option<&'a RuleSet>,
    roles: &'a [String],
    actions: &'a [ActionSpec],
    unchecked: &'a [String],
    /// Saved at run time: it has no role of its own.
    saved: bool,
}

/// Where a `$…` value comes from.
enum Source<'a> {
    Field(&'a FieldDef),
    Now,
    Actor,
}

impl Context<'_> {
    fn build(&self, raw: RawAutomation, body: Value, wrong: &mut Vec<String>) -> AutomationDef {
        let version = Sha256::digest(format!("{}\n{body}", self.model.name).as_bytes())
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if !self.saved {
            self.check_role(&raw.act_as, wrong);
        }
        if let Some(role) = &raw.owner_role {
            self.check_role(role, wrong);
        }
        let on = self.triggers(raw.on, wrong);
        let when = raw.when.and_then(|when| self.condition(when, wrong));
        if raw.actions.is_empty() {
            wrong.push("has no action".into());
        }
        let actions: Vec<Action> = raw
            .actions
            .into_iter()
            .filter_map(|action| self.action(action, &raw.act_as, wrong))
            .collect();
        if on.contains(&Trigger::Delete)
            && actions.iter().any(|a| matches!(a, Action::Set(_) | Action::Assign { .. } | Action::Repeat(_)))
        {
            wrong.push("cannot change or repeat a record on `delete`: it is gone".into());
        }
        if actions.iter().filter(|a| matches!(a, Action::Repeat(_))).count() > 1 {
            wrong.push("has more than one `repeat`".into());
        }
        AutomationDef {
            name: raw.name,
            model: self.model.name.clone(),
            table: self.model.model_id.clone().unwrap_or_else(|| self.model.name.clone()),
            version,
            on,
            when,
            act_as: raw.act_as,
            owner_role: raw.owner_role,
            actions,
            body,
            creator: None,
        }
    }

    fn field(&self, name: &str, wrong: &mut Vec<String>) -> Option<&FieldDef> {
        let found = self.model.live_fields().find(|field| field.name == name);
        if found.is_none() {
            wrong.push(format!("`{name}` is not a field of `{}`", self.model.name));
        }
        found
    }

    fn check_role(&self, role: &str, wrong: &mut Vec<String>) {
        let wanted = qualify(self.plugin, role);
        if !self.roles.iter().any(|own| qualify(self.plugin, own) == wanted) {
            wrong.push(format!("`{role}` is not a role this plugin declares"));
        }
    }

    fn triggers(&self, raw: RawTrigger, wrong: &mut Vec<String>) -> Vec<Trigger> {
        let mut on = Vec::new();
        if raw.create {
            on.push(Trigger::Create);
        }
        match raw.update {
            Some(RawUpdate::Any(true)) => on.push(Trigger::Update { fields: Vec::new() }),
            Some(RawUpdate::Fields { fields }) => {
                for name in &fields {
                    self.field(name, wrong);
                }
                on.push(Trigger::Update { fields });
            }
            Some(RawUpdate::Any(false)) | None => {}
        }
        if raw.delete {
            on.push(Trigger::Delete);
        }
        if let Some(RawSchedule { cron, every }) = raw.schedule {
            if let Err(error) = Recurrence::parse(cron.as_deref(), every.as_deref(), None) {
                wrong.push(format!("schedule: {error}"));
            }
            on.push(Trigger::Schedule { cron, every });
        }
        if raw.manual {
            on.push(Trigger::Manual);
        }
        if on.is_empty() {
            wrong.push("has no trigger in `on`".into());
        }
        on
    }

    fn condition(&self, when: Map<String, Value>, wrong: &mut Vec<String>) -> Option<Filter> {
        let filter = match Filter::parse(&when) {
            Ok(filter) => filter,
            Err(error) => {
                wrong.push(format!("when: {error}"));
                return None;
            }
        };
        // Fields only: a condition is checked against the record as the write left it, not the stored row.
        for name in filter.fields() {
            self.field(name, wrong);
        }
        let mut variables = BTreeSet::new();
        collect_variables(&Value::Object(when), &mut variables);
        for name in variables {
            self.source(&name, wrong);
        }
        Some(filter)
    }

    /// What `$name` stands for.
    fn source(&self, name: &str, wrong: &mut Vec<String>) -> Option<Source<'_>> {
        match name {
            "now" => Some(Source::Now),
            "actor" => Some(Source::Actor),
            _ => match name.strip_prefix("record.").or_else(|| name.strip_prefix("old.")) {
                Some(field) => self.field(field, wrong).map(Source::Field),
                None => {
                    wrong.push(format!("`${name}` is not `$record.<field>`, `$old.<field>`, `$now` or `$actor`"));
                    None
                }
            },
        }
    }

    fn action(&self, raw: RawAction, act_as: &str, wrong: &mut Vec<String>) -> Option<Action> {
        if raw.with.is_some() && raw.call.is_none() {
            wrong.push("`with` belongs to a `call`".into());
        }
        match (raw.set, raw.notify, raw.call, raw.assign, raw.repeat) {
            (Some(set), None, None, None, None) => {
                for (name, value) in &set {
                    self.check_set(name, value, act_as, false, wrong);
                }
                Some(Action::Set(set))
            }
            (None, Some(notify), None, None, None) => self.notify(notify, wrong),
            (None, None, Some(action), None, None) => {
                let with = raw.with.unwrap_or_default();
                self.check_call(&action, &with, wrong);
                Some(Action::Call { action, with })
            }
            (None, None, None, Some(assign), None) => {
                if let Some(field) = self.field(&assign.field, wrong)
                    && field.kind != FieldType::String
                {
                    wrong.push(format!("`{}` must be a string field to hold a user", field.name));
                }
                let Some(role) = assign.from.strip_prefix("role:") else {
                    wrong.push("`from` is `role:<name>`".into());
                    return None;
                };
                self.check_role(role, wrong);
                Some(Action::Assign {
                    field: assign.field,
                    from_role: role.to_string(),
                    strategy: assign.strategy,
                })
            }
            (None, None, None, None, Some(repeat)) => match repeat.read() {
                Ok(repeat) => {
                    for name in &repeat.copy {
                        if let Some(field) = self.field(name, wrong)
                            && !copied(field)
                        {
                            wrong.push(format!("repeat: `{name}` cannot be copied"));
                        }
                    }
                    for (name, value) in &repeat.reset {
                        self.check_set(name, value, act_as, true, wrong);
                    }
                    Some(Action::Repeat(repeat))
                }
                Err(problem) => {
                    wrong.push(problem);
                    None
                }
            },
            _ => {
                wrong.push("each action is one of `set`, `notify`, `call`, `assign` or `repeat`".into());
                None
            }
        }
    }

    fn notify(&self, raw: RawNotify, wrong: &mut Vec<String>) -> Option<Action> {
        let (text, via) = match raw.text_and_via() {
            Ok(found) => found,
            Err(problem) => {
                wrong.push(problem);
                return None;
            }
        };
        let to = match raw.to {
            OneOrMany::One(one) => vec![one],
            OneOrMany::Many(many) => many,
        };
        if to.is_empty() {
            wrong.push("`notify` has nobody in `to`".into());
        }
        let to = to
            .iter()
            .filter_map(|text| {
                if let Some(name) = text.strip_prefix("$record.") {
                    let field = self.field(name, wrong)?;
                    if field.kind != FieldType::String {
                        wrong.push(format!("`{name}` must be a string field to name a user"));
                    }
                    Some(Recipient::Field(name.to_string()))
                } else if let Some(role) = text.strip_prefix("role:") {
                    self.check_role(role, wrong);
                    Some(Recipient::Role(role.to_string()))
                } else if let Some(user) = text.strip_prefix("user:") {
                    Some(Recipient::User(user.to_string()))
                } else {
                    wrong.push(format!("`{text}` is not `$record.<field>`, `role:<name>` or `user:<id>`"));
                    None
                }
            })
            .collect();
        Some(Action::Notify { to, text, via, link: raw.link })
    }

    /// `made`: the value is for a new record, not a change to this one.
    fn check_set(&self, name: &str, value: &Value, act_as: &str, made: bool, wrong: &mut Vec<String>) {
        let Some(field) = self.field(name, wrong) else {
            return;
        };
        if field.compute.is_some() || field.related.is_some() || !field.kind.has_column() {
            wrong.push(format!("`{name}` cannot be set"));
            return;
        }
        if made && field.kind == FieldType::Date && value == "$today" {
            return;
        }
        if let Some(variable) = value.as_str().and_then(variable_name) {
            let text = |kind| matches!(kind, FieldType::String | FieldType::Text);
            let fits = match self.source(variable, wrong) {
                Some(Source::Field(from)) => {
                    from.kind == field.kind
                        || (text(field.kind) && (text(from.kind) || from.kind == FieldType::Select))
                }
                Some(Source::Now) => field.kind == FieldType::Datetime,
                Some(Source::Actor) => text(field.kind),
                None => return,
            };
            if !fits {
                wrong.push(format!("`{name}` cannot hold `${variable}`"));
            }
            return;
        }
        if !value.is_null()
            && let Err(error) = check_type(field, value, None)
        {
            wrong.push(format!("`{name}` {error}"));
            return;
        }
        let Some(rules) = self.rules else { return };
        if let Some(workflow) = rules.workflow.as_ref().filter(|w| w.field == name && made) {
            let starts = match workflow.initial.is_empty() {
                true => field.default.as_ref() == Some(value),
                false => workflow.initial.iter().any(|state| value == state),
            };
            if !starts {
                wrong.push(format!("a new record cannot start with `{name}` {value}"));
            }
        } else if rules.workflow.as_ref().is_some_and(|w| w.field == name) {
            let roles = [qualify(self.plugin, act_as)];
            let reachable = rules
                .transitions_for(self.plugin, &roles)
                .iter()
                .any(|t| value.as_str() == Some(t.to.as_str()));
            if !reachable {
                wrong.push(format!("no transition lets `{act_as}` move `{name}` to {value}"));
            }
        }
    }

    fn check_call(&self, action: &str, with: &Map<String, Value>, wrong: &mut Vec<String>) {
        let Some(spec) = self
            .actions
            .iter()
            .find(|spec| action == format!("{}.{}", spec.plugin, spec.name))
        else {
            if action.split_once('.').is_some_and(|(of, _)| self.unchecked.iter().any(|u| u == of)) {
                for value in with.values() {
                    if let Some(variable) = value.as_str().and_then(variable_name) {
                        self.source(variable, wrong);
                    }
                }
            } else {
                wrong.push(format!(
                    "`{action}` is not an `[[automation_action]]` of this plugin or its dependencies"
                ));
            }
            return;
        };
        if let Some(keyword) = unchecked_keyword(&spec.input) {
            wrong.push(format!("`{action}`: its input schema uses `{keyword}`, which cannot be checked"));
            return;
        }
        let properties = spec.input.get("properties").and_then(Value::as_object);
        for required in spec.input.get("required").and_then(Value::as_array).into_iter().flatten() {
            let key = required.as_str().unwrap_or_default();
            if !with.contains_key(key) {
                wrong.push(format!("`{action}` needs `{key}` in `with`"));
            }
        }
        for (key, value) in with {
            let Some(property) = properties.and_then(|p| p.get(key)) else {
                if spec.input.get("additionalProperties") == Some(&Value::Bool(false)) {
                    wrong.push(format!("`{action}` takes no `{key}`"));
                }
                continue;
            };
            let Some(wanted) = property.get("type").and_then(Value::as_str) else {
                continue;
            };
            let got = match value.as_str().and_then(variable_name) {
                Some(variable) => match self.source(variable, wrong) {
                    Some(Source::Field(field)) => json_type_of(field.kind),
                    Some(Source::Now | Source::Actor) => "string",
                    None => continue,
                },
                None => match value {
                    Value::String(_) => "string",
                    Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
                    Value::Number(_) => "number",
                    Value::Bool(_) => "boolean",
                    Value::Array(_) => "array",
                    Value::Object(_) => "object",
                    Value::Null => "null",
                },
            };
            if wanted != got && !(wanted == "number" && got == "integer") {
                wrong.push(format!("`{action}`: `{key}` must be {wanted}, not {got}"));
            }
        }
    }
}

/// Whether a copy of a record takes this field over: not what the kernel fills in, nor graph edges.
pub fn copied(field: &FieldDef) -> bool {
    field.compute.is_none()
        && field.related.is_none()
        && field.sequence.is_none()
        && field.kind != FieldType::Many2many
}

/// The first JSON Schema keyword in `schema` that the check above would silently ignore.
fn unchecked_keyword(schema: &Value) -> Option<String> {
    let known = ["type", "properties", "required", "additionalProperties", "title", "description"];
    let own = schema.as_object()?;
    if let Some(found) = own.keys().find(|key| !known.contains(&key.as_str())) {
        return Some(found.clone());
    }
    own.get("properties")?
        .as_object()?
        .values()
        .find_map(|property| {
            property
                .as_object()?
                .keys()
                .find(|key| !["type", "title", "description"].contains(&key.as_str()))
                .cloned()
        })
}

fn json_type_of(kind: FieldType) -> &'static str {
    match kind {
        FieldType::Int => "integer",
        FieldType::Float => "number",
        FieldType::Bool => "boolean",
        FieldType::Json => "object",
        FieldType::Many2many | FieldType::Child => "array",
        _ => "string",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn models() -> Vec<ModelDef> {
        vec![serde_json::from_value(json!({
            "name": "ticket",
            "fields": [
                { "name": "subject", "type": "string" },
                { "name": "assignee", "type": "string" },
                { "name": "points", "type": "int" },
                { "name": "priority", "type": "select",
                  "options": [{ "value": "low" }, { "value": "high" }] },
                { "name": "state", "type": "select", "default": "open",
                  "options": [{ "value": "open" }, { "value": "escalated" }, { "value": "closed" }] },
                { "name": "due", "type": "datetime" }
            ]
        }))
        .unwrap()]
    }

    fn rules() -> Vec<RuleSet> {
        vec![RuleSet::parse(
            r#"{ "model": "ticket", "workflow": { "field": "state", "transitions": [
                { "name": "escalate", "from": ["open"], "to": "escalated", "roles": ["agent"] },
                { "name": "close", "from": ["open"], "to": "closed", "roles": ["lead"] }
            ] } }"#,
        )
        .unwrap()]
    }

    fn actions() -> Vec<ActionSpec> {
        vec![ActionSpec {
            plugin: "billing".into(),
            name: "draft".into(),
            function: "draft".into(),
            capability: "invoice::create".into(),
            effects: vec!["money".into()],
            input: json!({
                "type": "object",
                "properties": { "subject": { "type": "string" }, "amount": { "type": "integer" } },
                "required": ["subject"],
                "additionalProperties": false
            }),
        }]
    }

    fn check(files: &[Value]) -> Result<Vec<AutomationDef>, Vec<String>> {
        let files: Vec<(String, String)> = files
            .iter()
            .enumerate()
            .map(|(i, file)| (format!("automations/{i}.json"), file.to_string()))
            .collect();
        let roles = ["agent".to_string(), "lead".to_string()];
        parse_all("helpdesk", &files, &models(), &rules(), &roles, &actions(), &["crm".to_string()])
    }

    /// One automation on `ticket`: the valid one below with `patch`'s keys replaced.
    fn one(patch: Value) -> Value {
        let mut automation = json!({
            "name": "triage", "act_as": "agent", "on": { "create": true },
            "do": [{ "set": { "priority": "high" } }]
        });
        for (key, value) in patch.as_object().unwrap() {
            automation[key] = value.clone();
        }
        json!({ "model": "ticket", "automations": [automation] })
    }

    fn refused(patch: Value, needle: &str) {
        let problems = check(&[one(patch)]).expect_err(needle);
        assert!(
            problems.iter().any(|p| p.contains(needle) && p.contains("triage")),
            "want `{needle}` naming `triage`, got {problems:?}"
        );
    }

    #[test]
    fn a_valid_automation_parses_with_a_stable_version() {
        let file = one(json!({
            "on": { "create": true, "update": { "fields": ["priority"] }, "manual": true,
                    "schedule": { "every": "15m" } },
            "when": { "assignee": { "null": true }, "due": { "lt": "$now" } },
            "owner_role": "lead",
            "do": [
                { "assign": { "field": "assignee", "from": "role:agent", "strategy": "round_robin" } },
                { "set": { "state": "escalated", "due": "$now", "subject": "$record.subject" } },
                { "notify": { "to": ["$record.assignee", "role:lead"], "title": "Late", "body": "{{subject}}" } },
                { "call": "billing.draft", "with": { "subject": "$record.subject", "amount": 3 } }
            ]
        }));
        let parsed = check(std::slice::from_ref(&file)).unwrap();
        assert_eq!(parsed.len(), 1);
        let def = &parsed[0];
        assert_eq!((def.name.as_str(), def.model.as_str()), ("triage", "ticket"));
        assert_eq!(def.on.len(), 4);
        assert_eq!(def.actions.len(), 4);
        assert!(def.when.is_some());
        assert_eq!(def.version.len(), 16);
        assert_eq!(def.version, check(std::slice::from_ref(&file)).unwrap()[0].version);
        assert_ne!(def.version, check(&[one(json!({}))]).unwrap()[0].version);
    }

    #[test]
    fn unknown_names_are_refused() {
        refused(json!({ "when": { "nope": 1 } }), "`nope`");
        refused(json!({ "do": [{ "set": { "nope": 1 } }] }), "`nope`");
        refused(json!({ "on": { "update": { "fields": ["nope"] } } }), "`nope`");
        refused(json!({ "do": [{ "assign": { "field": "nope", "from": "role:agent", "strategy": "round_robin" } }] }), "`nope`");
        refused(json!({ "do": [{ "notify": { "to": "$record.nope", "title": "t", "body": "b" } }] }), "`nope`");
        refused(json!({ "when": { "due": { "lt": "$tomorrow" } } }), "$tomorrow");
        refused(json!({ "do": [{ "sms": {} }] }), "sms");
    }

    #[test]
    fn a_model_that_does_not_exist_is_refused() {
        let mut file = one(json!({}));
        file["model"] = json!("invoice");
        let problems = check(&[file]).unwrap_err();
        assert!(problems[0].contains("no model `invoice`"), "{problems:?}");
    }

    #[test]
    fn only_declared_roles_can_be_acted_as_or_named() {
        refused(json!({ "act_as": "org_admin" }), "org_admin");
        refused(json!({ "owner_role": "boss" }), "boss");
        refused(json!({ "do": [{ "assign": { "field": "assignee", "from": "role:boss", "strategy": "least_loaded" } }] }), "boss");
    }

    #[test]
    fn a_set_must_be_possible_for_the_field_and_the_workflow() {
        refused(json!({ "do": [{ "set": { "points": "many" } }] }), "whole number");
        refused(json!({ "do": [{ "set": { "priority": "urgent" } }] }), "one of");
        refused(json!({ "do": [{ "set": { "points": "$record.subject" } }] }), "subject");
        // `close` is the lead's move.
        refused(json!({ "do": [{ "set": { "state": "closed" } }] }), "closed");
    }

    #[test]
    fn a_repeat_is_checked() {
        let repeat = |patch: Value| {
            let mut repeat = json!({ "every": "1 month", "on_day": 1, "until": "2027-12-31",
                "copy": ["subject", "points"], "reset": { "state": "open", "due": "$now" } });
            for (key, value) in patch.as_object().unwrap() {
                repeat[key] = value.clone();
            }
            json!({ "do": [{ "repeat": repeat }] })
        };
        let found = check(&[one(repeat(json!({})))]).unwrap();
        assert_eq!(found[0].repeat().unwrap().copy, ["subject", "points"]);
        let stored = AutomationDef::stored("ticket", "t", "v", found[0].body.clone()).unwrap();
        assert_eq!(stored.repeat(), found[0].repeat());

        refused(repeat(json!({ "every": "monthly" })), "calendar");
        refused(repeat(json!({ "every": "1 week" })), "on_day");
        refused(repeat(json!({ "until": "soon" })), "until");
        refused(repeat(json!({ "copy": ["nothing"] })), "nothing");
        refused(repeat(json!({ "reset": { "points": "many" } })), "whole number");
        refused(repeat(json!({ "reset": { "due": "$today" } })), "today");
        // A new ticket starts open.
        refused(repeat(json!({ "reset": { "state": "closed" } })), "cannot start");
        let mut gone = repeat(json!({}));
        gone["on"] = json!({ "delete": true });
        refused(gone, "gone");
        let mut twice = repeat(json!({}));
        let again = twice["do"][0].clone();
        twice["do"].as_array_mut().unwrap().push(again);
        refused(twice, "more than one");
    }

    #[test]
    fn a_call_must_match_a_declared_action_and_its_schema() {
        refused(json!({ "do": [{ "call": "billing.void" }] }), "billing.void");
        refused(json!({ "do": [{ "call": "billing.draft", "with": {} }] }), "`subject`");
        refused(json!({ "do": [{ "call": "billing.draft", "with": { "subject": "x", "extra": 1 } }] }), "`extra`");
        refused(json!({ "do": [{ "call": "billing.draft", "with": { "subject": 4 } }] }), "`subject`");
        refused(json!({ "do": [{ "call": "billing.draft", "with": { "subject": "x", "amount": "$record.subject" } }] }), "`amount`");
    }

    #[test]
    fn a_call_into_a_plugin_that_is_not_at_hand_still_checks_its_fields() {
        assert!(check(&[one(json!({ "do": [{ "call": "crm.log", "with": { "any": "x" } }] }))]).is_ok());
        refused(json!({ "do": [{ "call": "crm.log", "with": { "any": "$record.nope" } }] }), "`nope`");
    }

    #[test]
    fn triggers_actions_and_names_must_make_sense() {
        refused(json!({ "on": {} }), "trigger");
        refused(json!({ "do": [] }), "action");
        refused(json!({ "on": { "schedule": { "every": "soon" } } }), "schedule");
        refused(json!({ "on": { "delete": true } }), "delete");
        refused(json!({ "name": "triage", "surprise": 1 }), "surprise");
        let problems = check(&[one(json!({})), one(json!({}))]).unwrap_err();
        assert!(problems.iter().any(|p| p.contains("two automations are named `triage`")), "{problems:?}");
    }

    fn notify_of(def: &AutomationDef) -> (&Text, &[Channel]) {
        match &def.actions[0] {
            Action::Notify { text, via, .. } => (text, via),
            other => panic!("not a notify: {other:?}"),
        }
    }

    #[test]
    fn a_notify_names_a_template_or_inline_text() {
        let templated = one(json!({ "do": [{ "notify": { "to": "role:lead", "template": "overdue", "via": ["app", "email"] } }] }));
        let parsed = check(&[templated]).unwrap();
        assert_eq!(notify_of(&parsed[0]), (&Text::Template("overdue".into()), &[Channel::App, Channel::Email][..]));
        assert_eq!(parsed[0].templates().collect::<Vec<_>>(), ["overdue"]);

        let inline = one(json!({ "do": [{ "notify": { "to": "role:lead", "title": "t", "body": "b" } }] }));
        let parsed = check(&[inline]).unwrap();
        assert_eq!(
            notify_of(&parsed[0]),
            (&Text::Inline { title: "t".into(), body: "b".into() }, &[Channel::App][..])
        );
        assert_eq!(parsed[0].templates().count(), 0);
    }

    #[test]
    fn a_notify_must_be_one_kind_of_text() {
        let step = |notify: Value| json!({ "do": [{ "notify": notify }] });
        refused(step(json!({ "to": "role:lead", "template": "late", "title": "t" })), "template");
        refused(step(json!({ "to": "role:lead" })), "title");
        refused(step(json!({ "to": "role:lead", "title": "t" })), "body");
        refused(step(json!({ "to": "role:lead", "template": "late", "via": [] })), "via");
        refused(step(json!({ "to": "role:lead", "template": "late", "via": ["sms"] })), "phone");
        refused(step(json!({ "to": "role:lead", "template": "Bad Name" })), "template");
    }

    #[test]
    fn missing_template_keys_are_named() {
        let file = one(json!({ "do": [{ "notify": { "to": "role:lead", "template": "overdue" } }] }));
        let defs = check(&[file]).unwrap();
        let problems = missing_templates(&defs, |key| key == "overdue.subject");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("overdue.body") && problems[0].contains("triage"), "{problems:?}");
        assert!(missing_templates(&defs, |_| true).is_empty());
    }

    #[test]
    fn a_stored_definition_reads_template_and_via() {
        let body = json!({ "name": "triage", "act_as": "agent", "on": { "create": true },
            "do": [{ "notify": { "to": "role:lead", "template": "overdue", "via": ["email"] } }] });
        let def = AutomationDef::stored("ticket", "ticket", "v", body).unwrap();
        assert_eq!(notify_of(&def), (&Text::Template("overdue".into()), &[Channel::Email][..]));
    }
}
