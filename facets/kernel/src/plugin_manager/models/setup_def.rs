//! What a plugin takes part in when somebody starts something new (`[setup]`). See `docs/architecture/sign_up.md`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_STEPS: usize = 10;
const MAX_FIELDS: usize = 20;
const MAX_OPTIONS: usize = 500;
/// The kinds of question the web and the app can both draw.
const KINDS: &[&str] = &["text", "long_text", "number", "switch", "choice", "choices"];

/// `[setup]`: how the plugin is offered to a new business, and what it asks.
///
/// ```toml
/// [setup]
/// offered = true                    # may be picked; without it only the plugin's questions count
/// label = "Accounting"              # the plugin's own label when left out
/// words = "Invoices and books"
/// icon = "assets/books.svg"         # one SVG of plain shapes
/// owner_roles = ["books_admin"]     # roles of this plugin the person who starts the business gets
///
/// [[setup.step]]                    # asked when the plugin, or one that depends on it, is picked
/// id = "home"
/// title = "Where are you based?"
/// send = "start_company"            # the function of this plugin that gets the answers, after the install
///
/// [[setup.step.field]]
/// id = "country"
/// label = "Country"
/// type = "choice"
/// options_file = "setup/countries.json"
/// required = true
/// ```
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSetupDef {
    #[serde(default)]
    pub offered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// An SVG file in the package. Once loaded: the checked markup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// This plugin's roles for the person who starts the business: without them its owner sees an app they picked only
    /// after giving themselves a role.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owner_roles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub step: Vec<SetupStep>,
}

/// One screen of questions (`[[setup.step]]`).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SetupStep {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// The plugin's function that gets the answers as one object. It runs as the system: check the caller in it, as in
    /// any function, because people can call it too.
    pub send: String,
    pub field: Vec<SetupField>,
}

/// One question (`[[setup.step.field]]`).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SetupField {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// `text` (default), `long_text`, `number`, `switch`, `choice` (one) or `choices` (several).
    #[serde(default = "text", rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub required: bool,
    /// The answer to begin with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SetupOption>,
    /// A JSON file in the package with the options, for long lists. Read when the plugin is loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options_file: Option<String>,
    /// Asked only when another question of this plugin has one of these answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<SetupWhen>,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SetupOption {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// As the plugin's own `icon`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SetupWhen {
    /// The other question's id, one asked before this one.
    pub field: String,
    pub any: Vec<String>,
}

fn text() -> String {
    "text".into()
}

/// Names that become part of an answer's key.
pub fn is_setup_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn shown(what: &str, words: &str, most: usize) -> Result<(), String> {
    match words.trim().is_empty() || words.chars().count() > most {
        true => Err(format!("{what} needs words to show, {most} characters at most")),
        false => Ok(()),
    }
}

impl SetupField {
    pub fn validate(&self) -> Result<(), String> {
        let name = format!("question `{}`", self.id);
        if !is_setup_id(&self.id) {
            return Err(format!("{name}: an id has lower-case letters, digits, `_` and `-`"));
        }
        shown(&name, &self.label, 200)?;
        if !KINDS.contains(&self.kind.as_str()) {
            return Err(format!("{name}: `{}` is not a type; use one of {KINDS:?}", self.kind));
        }
        let picks = matches!(self.kind.as_str(), "choice" | "choices");
        match (picks, self.options.is_empty(), &self.options_file) {
            (true, true, None) => return Err(format!("{name} needs `options` or an `options_file`")),
            (true, false, Some(_)) => return Err(format!("{name} has both `options` and an `options_file`")),
            (false, _, Some(_)) | (false, false, _) => return Err(format!("{name}: only `choice` and `choices` have options")),
            _ => {}
        }
        if self.options.len() > MAX_OPTIONS {
            return Err(format!("{name} has more than {MAX_OPTIONS} options"));
        }
        let mut seen = std::collections::HashSet::new();
        for option in &self.options {
            if option.id.is_empty() || option.id.len() > 64 || !seen.insert(&option.id) {
                return Err(format!("{name}: every option needs an id of its own"));
            }
            shown(&format!("{name}: option `{}`", option.id), &option.label, 200)?;
        }
        // With a file the options are not here yet: checked again once they are.
        if self.options_file.is_none() && let Some(default) = &self.default {
            self.check(default).map_err(|error| format!("{name}: the default: {error}"))?;
        }
        Ok(())
    }

    /// Is this an answer to the question? Says what is wrong in words for the person answering.
    pub fn check(&self, answer: &Value) -> Result<(), String> {
        let known = |id: &Value| id.as_str().is_some_and(|id| self.options.iter().any(|option| option.id == id));
        let (fits, empty) = match self.kind.as_str() {
            "text" | "long_text" => {
                let most = if self.kind == "text" { 200 } else { 2000 };
                let text = answer.as_str();
                let fits = text.is_some_and(|t| t.chars().count() <= most && !t.chars().any(|c| c.is_control() && !(most > 200 && c == '\n')));
                (fits, text.is_some_and(|t| t.trim().is_empty()))
            }
            "number" => (answer.is_number(), false),
            "switch" => (answer.is_boolean(), answer == &Value::Bool(false)),
            "choice" => (known(answer) || answer == "", answer == ""),
            _ => {
                let picked = answer.as_array();
                (picked.is_some_and(|all| all.len() <= MAX_OPTIONS && all.iter().all(known)), picked.is_some_and(Vec::is_empty))
            }
        };
        match (fits, empty && self.required) {
            (false, _) => Err(format!("“{}” has an answer that cannot be used.", self.label)),
            (_, true) => Err(format!("“{}” needs an answer.", self.label)),
            _ => Ok(()),
        }
    }
}

impl PluginSetupDef {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(label) = &self.label {
            shown("`label`", label, 60)?;
        }
        if self.step.len() > MAX_STEPS {
            return Err(format!("has more than {MAX_STEPS} steps"));
        }
        let (mut steps, mut fields) = (std::collections::HashSet::new(), std::collections::HashSet::new());
        for step in &self.step {
            if !is_setup_id(&step.id) || !steps.insert(&step.id) {
                return Err(format!("step `{}`: every step needs an id of its own, of lower-case letters, digits, `_` and `-`", step.id));
            }
            shown(&format!("step `{}`", step.id), &step.title, 100)?;
            if step.send.is_empty() {
                return Err(format!("step `{}`: `send` names the function that gets the answers", step.id));
            }
            if step.field.is_empty() || step.field.len() > MAX_FIELDS {
                return Err(format!("step `{}` asks 1 to {MAX_FIELDS} questions", step.id));
            }
            for field in &step.field {
                field.validate()?;
                if let Some(when) = &field.when
                    && !fields.contains(&when.field)
                {
                    return Err(format!("question `{}`: `when` names `{}`, which is not asked before it", field.id, when.field));
                }
                if !fields.insert(field.id.clone()) {
                    return Err(format!("two questions are called `{}`", field.id));
                }
            }
        }
        Ok(())
    }

    /// The package files it points at.
    pub fn files(&self) -> Vec<&str> {
        let fields = || self.step.iter().flat_map(|step| &step.field);
        let options = fields().flat_map(|field| &field.options).filter_map(|option| option.icon.as_deref());
        self.icon.as_deref().into_iter().chain(options).chain(fields().filter_map(|field| field.options_file.as_deref())).collect()
    }

    /// The same with what its files hold in place of their names, as the catalog keeps it. `read` gives a file's text.
    pub fn resolved(&self, read: impl Fn(&str) -> Result<String, String>) -> Result<Self, String> {
        let icon = |file: &mut Option<String>| -> Result<(), String> {
            if let Some(name) = file {
                *name = crate::plugin_manager::theme_icons::one(&read(name)?).map_err(|error| format!("{name}: {error}"))?;
            }
            Ok(())
        };
        let mut found = self.clone();
        icon(&mut found.icon)?;
        for field in found.step.iter_mut().flat_map(|step| &mut step.field) {
            if let Some(file) = field.options_file.take() {
                field.options = serde_json::from_str(&read(&file)?).map_err(|error| format!("{file}: {error}"))?;
            }
            for option in &mut field.options {
                icon(&mut option.icon)?;
            }
        }
        found.validate()?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SETUP: &str = r#"
offered = true
icon = "i.svg"
[[step]]
id = "home"
title = "Where are you based?"
send = "start"
[[step.field]]
id = "country"
label = "Country"
type = "choice"
options_file = "c.json"
required = true
default = "GM"
[[step.field]]
id = "region"
label = "Region"
when = { field = "country", any = ["GM"] }
"#;

    fn read(name: &str) -> Result<String, String> {
        Ok(match name {
            "i.svg" => r#"<svg viewBox="0 0 8 8"><path d="M0 0h8"/></svg>"#,
            _ => r#"[{ "id": "GM", "label": "Gambia" }]"#,
        }
        .into())
    }

    #[test]
    fn files_are_read_in_and_the_whole_is_checked_again() {
        let setup: PluginSetupDef = toml::from_str(SETUP).unwrap();
        setup.validate().unwrap();
        assert_eq!(setup.files(), ["i.svg", "c.json"]);
        let ready = setup.resolved(read).unwrap();
        assert!(ready.icon.as_deref().is_some_and(|svg| svg.starts_with("<svg")));
        let country = &ready.step[0].field[0];
        assert_eq!(country.options[0].label, "Gambia");
        assert!(country.check(&json!("GM")).is_ok());
        for wrong in [json!("XX"), json!(""), json!(3)] {
            assert!(country.check(&wrong).is_err(), "{wrong}");
        }
        let gone: PluginSetupDef = toml::from_str(&SETUP.replace("\"GM\"\n[[", "\"XX\"\n[[")).unwrap();
        assert!(gone.resolved(read).unwrap_err().contains("default"));
    }

    #[test]
    fn what_cannot_be_drawn_or_answered_is_refused() {
        for (from, to) in [
            ("type = \"choice\"", "type = \"colour\""),
            ("options_file = \"c.json\"", ""),
            ("field = \"country\"", "field = \"region\""),
            ("id = \"region\"", "id = \"country\""),
            ("send = \"start\"", "send = \"\""),
        ] {
            let setup: PluginSetupDef = toml::from_str(&SETUP.replace(from, to)).unwrap();
            assert!(setup.validate().is_err(), "{to}");
        }
    }
}
