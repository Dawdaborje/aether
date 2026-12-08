//! Fields and options an organization adds to a plugin's model (docs/architecture/customization.md,
//! "Added fields").
//!
//! An organization may add a field to its copy of a model, named `x_…` (a prefix plugins never
//! use, so a later plugin field cannot clash), and `x_…` options to a plugin's `select` field. The
//! additions live in the organization's `ui_model_extensions` (one row per model table) and are
//! merged into the plugin's definition wherever the kernel builds a model for that organization:
//! when it plans the tables ([`super::apply::plan_models`], so an upgrade keeps the columns), when
//! a plugin is called (its schemas), and when pages and the overlay editor describe the model.
//!
//! An added field is stored like a plugin field, in a column named by its own `fld_` id. Removing
//! one archives it (`deprecated`): it disappears from plugins and pages and its data is kept until
//! the organization purges it. The model's record rules apply to added fields as to the others.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use surrealdb::Surreal;
use surrealdb::types::SurrealValue;
use surrealdb::engine::any::Any as Client;

use super::definition::{FieldDef, FieldType, ModelDef, SelectOption, new_id};

/// The prefix of every name an organization adds.
pub const PREFIX: &str = "x_";
/// Most fields an organization may add to one model.
pub const MAX_FIELDS: usize = 50;
/// Most options on an added `select` field, and most options added to one plugin field.
pub const MAX_OPTIONS: usize = 50;
const MAX_NAME: usize = 40;
const MAX_LABEL: usize = 80;
/// The types an added field may have.
pub const TYPES: &[&str] = &[
    "string", "text", "int", "decimal", "date", "datetime", "bool", "select", "link",
];

/// What an organization added to one model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelExtension {
    /// Added fields, in the order they were added.
    #[serde(default)]
    pub fields: Vec<FieldDef>,
    /// Options added to the plugin's `select` fields, by that field's id.
    #[serde(default)]
    pub options: BTreeMap<String, Vec<SelectOption>>,
}

impl ModelExtension {
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.options.values().all(Vec::is_empty)
    }
}

/// One thing wrong with a requested addition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

fn problem(path: &str, message: impl Into<String>) -> Problem {
    Problem {
        path: path.into(),
        message: message.into(),
    }
}

/// `def` with `extension` merged in. A field or option the plugin itself now has (same id or
/// name) wins, so a plugin can adopt an organization's field without a clash.
pub fn extend(def: &ModelDef, extension: &ModelExtension) -> ModelDef {
    let mut out = def.clone();
    for field in &extension.fields {
        let taken = out
            .fields
            .iter()
            .any(|own| own.name == field.name || (own.id.is_some() && own.id == field.id));
        if !taken {
            out.fields.push(field.clone());
        }
    }
    for (field_id, options) in &extension.options {
        let Some(field) = out
            .fields
            .iter_mut()
            .find(|field| field.id.as_deref() == Some(field_id.as_str()))
        else {
            continue;
        };
        for option in options {
            if !field.options.iter().any(|own| own.value == option.value) {
                field.options.push(option.clone());
            }
        }
    }
    out
}

/// `defs` with each model's extension (by model id) merged in.
pub fn extend_all(defs: &[ModelDef], extensions: &BTreeMap<String, ModelExtension>) -> Vec<ModelDef> {
    defs.iter()
        .map(|def| {
            match def
                .model_id
                .as_deref()
                .and_then(|id| extensions.get(id))
            {
                Some(extension) => extend(def, extension),
                None => def.clone(),
            }
        })
        .collect()
}

/// Merge an extension into a model definition kept as JSON (the catalog's `plugin_models`).
pub fn extend_json(definition: &Value, extension: &ModelExtension) -> Value {
    match serde_json::from_value::<ModelDef>(definition.clone()) {
        Ok(def) => serde_json::to_value(extend(&def, extension)).unwrap_or_else(|_| definition.clone()),
        Err(_) => definition.clone(),
    }
}

fn name_ok(name: &str) -> bool {
    name.len() > PREFIX.len()
        && name.len() <= MAX_NAME
        && name.starts_with(PREFIX)
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn label_problem(label: &str) -> Option<String> {
    let label = label.trim();
    if label.is_empty() || label.chars().count() > MAX_LABEL {
        Some(format!("1 to {MAX_LABEL} characters"))
    } else if label.contains(['<', '>']) {
        Some("must be plain text".into())
    } else {
        None
    }
}

fn option_value_ok(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_NAME
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A field an organization asks to add.
#[derive(Debug, Clone, Deserialize)]
pub struct NewField {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub options: Vec<NewOption>,
    /// For `link`: a model of the same plugin.
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub help: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewOption {
    pub value: String,
    #[serde(default)]
    pub label: Option<String>,
}

/// Check a requested field against the model (with what was already added) and the plugin's
/// other models, and make its definition with fresh ids.
pub fn new_field(
    def: &ModelDef,
    extension: &ModelExtension,
    plugin_models: &[ModelDef],
    request: &NewField,
) -> Result<FieldDef, Vec<Problem>> {
    let mut problems = Vec::new();
    let name = request.name.trim();
    if !name_ok(name) {
        problems.push(problem(
            "/name",
            format!("starts with `{PREFIX}`, then lower-case letters, digits and `_`, at most {MAX_NAME} characters"),
        ));
    }
    let merged = extend(def, extension);
    if merged.fields.iter().any(|field| field.name == name) {
        problems.push(problem("/name", format!("`{name}` is already a field of `{}`", def.name)));
    }
    if extension.fields.len() >= MAX_FIELDS {
        problems.push(problem("", format!("at most {MAX_FIELDS} added fields on one model")));
    }
    if let Some(message) = label_problem(&request.label) {
        problems.push(problem("/label", message));
    }
    if let Some(help) = &request.help
        && (help.chars().count() > 200 || help.contains(['<', '>']))
    {
        problems.push(problem("/help", "plain text of at most 200 characters"));
    }
    let kind = match request.kind.as_str() {
        "string" => Some(FieldType::String),
        "text" => Some(FieldType::Text),
        "int" => Some(FieldType::Int),
        "decimal" => Some(FieldType::Decimal),
        "date" => Some(FieldType::Date),
        "datetime" => Some(FieldType::Datetime),
        "bool" => Some(FieldType::Bool),
        "select" => Some(FieldType::Select),
        "link" => Some(FieldType::Link),
        _ => {
            problems.push(problem("/type", format!("one of: {}", TYPES.join(", "))));
            None
        }
    };
    let mut options = Vec::new();
    if kind == Some(FieldType::Select) {
        if request.options.is_empty() || request.options.len() > MAX_OPTIONS {
            problems.push(problem("/options", format!("1 to {MAX_OPTIONS} options")));
        }
        for (index, option) in request.options.iter().enumerate() {
            let value = option.value.trim();
            if !option_value_ok(value) {
                problems.push(problem(
                    &format!("/options/{index}/value"),
                    "letters, digits, `_` and `-`, at most 40 characters",
                ));
            } else if options.iter().any(|o: &SelectOption| o.value == value) {
                problems.push(problem(&format!("/options/{index}/value"), "listed twice"));
            }
            if let Some(label) = &option.label
                && let Some(message) = label_problem(label)
            {
                problems.push(problem(&format!("/options/{index}/label"), message));
            }
            options.push(SelectOption {
                id: Some(new_id("opt_")),
                value: value.to_string(),
                label: option.label.as_ref().map(|l| l.trim().to_string()),
                color: None,
            });
        }
    } else if !request.options.is_empty() {
        problems.push(problem("/options", "only a `select` field has options"));
    }
    let mut target = None;
    let mut target_id = None;
    if kind == Some(FieldType::Link) {
        match request.target.as_deref().map(str::trim) {
            Some(wanted) if !wanted.is_empty() => {
                match plugin_models.iter().find(|model| model.name == wanted) {
                    Some(model) => {
                        target = Some(model.name.clone());
                        target_id = model.model_id.clone();
                    }
                    None => problems.push(problem(
                        "/target",
                        format!("`{wanted}` is not a model of this plugin"),
                    )),
                }
            }
            _ => problems.push(problem("/target", "a link needs the model it points at")),
        }
    } else if request.target.is_some() {
        problems.push(problem("/target", "only a `link` field has a target"));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut field: FieldDef = serde_json::from_value(serde_json::json!({
        "name": name,
        "type": request.kind,
    }))
    .map_err(|error| vec![problem("", error.to_string())])?;
    field.id = Some(new_id("fld_"));
    field.label = Some(request.label.trim().to_string());
    field.help = request.help.as_ref().map(|h| h.trim().to_string()).filter(|h| !h.is_empty());
    field.options = options;
    field.target = target;
    field.target_id = target_id;
    if kind == Some(FieldType::Decimal) {
        field.scale = Some(2);
    }
    Ok(field)
}

/// Check an option an organization asks to add to the plugin's `select` field `field` (an id or
/// a name) and make it with a fresh id. Returns the field's id and the option.
pub fn new_option(
    def: &ModelDef,
    extension: &ModelExtension,
    field: &str,
    request: &NewOption,
) -> Result<(String, SelectOption), Vec<Problem>> {
    let merged = extend(def, extension);
    let Some(target) = def
        .fields
        .iter()
        .find(|f| f.id.as_deref() == Some(field) || f.name == field)
    else {
        return Err(vec![problem(
            "/field",
            format!("`{field}` is not a field the plugin gives `{}`", def.name),
        )]);
    };
    let mut problems = Vec::new();
    if target.kind != FieldType::Select {
        problems.push(problem("/field", format!("`{}` is not a select field", target.name)));
    }
    let Some(id) = target.id.clone() else {
        return Err(vec![problem("/field", "the field has no id")]);
    };
    let value = request.value.trim();
    if !(value.starts_with(PREFIX) && option_value_ok(value) && value.len() > PREFIX.len()) {
        problems.push(problem(
            "/value",
            format!("starts with `{PREFIX}`, then letters, digits, `_` and `-`"),
        ));
    }
    let existing = merged
        .fields
        .iter()
        .find(|f| f.id.as_deref() == Some(id.as_str()))
        .map(|f| f.options.as_slice())
        .unwrap_or(&[]);
    if existing.iter().any(|option| option.value == value) {
        problems.push(problem("/value", format!("`{value}` is already an option")));
    }
    if extension.options.get(&id).map_or(0, Vec::len) >= MAX_OPTIONS {
        problems.push(problem("", format!("at most {MAX_OPTIONS} added options on one field")));
    }
    if let Some(label) = &request.label
        && let Some(message) = label_problem(label)
    {
        problems.push(problem("/label", message));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok((
        id,
        SelectOption {
            id: Some(new_id("opt_")),
            value: value.to_string(),
            label: request.label.as_ref().map(|l| l.trim().to_string()),
            color: None,
        },
    ))
}

/// The extensions of the models of `plugin` in the organization `db` is on, by model id. A
/// database without the table (an organization not yet migrated) has none.
pub async fn read_for_plugin(
    db: &Surreal<Client>,
    plugin: &str,
) -> Result<BTreeMap<String, ModelExtension>, surrealdb::Error> {
    #[derive(Debug, SurrealValue)]
    struct Row {
        model_id: String,
        extension: Value,
    }
    let response = db
        .query("SELECT model_id, extension FROM ui_model_extensions WHERE plugin = $plugin;")
        .bind(("plugin", plugin.to_string()))
        .await?;
    let mut response = match response.check() {
        Ok(response) => response,
        Err(error) if error.to_string().contains("does not exist") => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    };
    let rows: Vec<Row> = response.take(0)?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let extension: ModelExtension = serde_json::from_value(row.extension).ok()?;
            (!extension.is_empty()).then_some((row.model_id, extension))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_model::sync_ids;

    fn deal() -> ModelDef {
        let mut def: ModelDef = serde_json::from_value(serde_json::json!({
            "name": "deal", "fields": [
                { "name": "title", "type": "string" },
                { "name": "stage", "type": "select", "options": [{ "value": "new" }] }
            ]
        }))
        .unwrap();
        sync_ids(&mut def);
        def
    }

    fn party() -> ModelDef {
        let mut def: ModelDef =
            serde_json::from_value(serde_json::json!({ "name": "party", "fields": [{ "name": "name", "type": "string" }] }))
                .unwrap();
        sync_ids(&mut def);
        def
    }

    fn ask(name: &str, kind: &str) -> NewField {
        NewField {
            name: name.into(),
            label: "Region".into(),
            kind: kind.into(),
            options: Vec::new(),
            target: None,
            help: None,
        }
    }

    #[test]
    fn adds_a_field_with_fresh_ids() {
        let def = deal();
        let field = new_field(&def, &ModelExtension::default(), &[def.clone()], &ask("x_region", "string")).unwrap();
        assert!(field.id.as_deref().unwrap().starts_with("fld_"));
        let extension = ModelExtension { fields: vec![field], ..Default::default() };
        let merged = extend(&def, &extension);
        assert_eq!(merged.fields.len(), 3);
        assert_eq!(merged.fields[2].name, "x_region");
        assert!(crate::data_model::ModelSchema::new(&merged, std::slice::from_ref(&merged)).is_some());
    }

    #[test]
    fn refuses_bad_fields() {
        let def = deal();
        let none = ModelExtension::default();
        let all = [def.clone(), party()];
        let paths = |request: NewField| -> Vec<String> {
            new_field(&def, &none, &all, &request).unwrap_err().into_iter().map(|p| p.path).collect()
        };
        assert_eq!(paths(ask("region", "string")), ["/name"]);
        assert_eq!(paths(ask("x_Region", "string")), ["/name"]);
        assert_eq!(paths(ask("x_region", "json")), ["/type"]);
        assert_eq!(paths(ask("x_kind", "select")), ["/options"]);
        assert_eq!(paths(ask("x_owner", "link")), ["/target"]);
        let mut link = ask("x_owner", "link");
        link.target = Some("party".into());
        assert!(new_field(&def, &none, &all, &link).is_ok());
        link.target = Some("hr.employee".into());
        assert_eq!(paths(link), ["/target"]);
        let mut label = ask("x_a", "string");
        label.label = "<b>".into();
        assert_eq!(paths(label), ["/label"]);
    }

    #[test]
    fn a_name_cannot_be_added_twice() {
        let def = deal();
        let first = new_field(&def, &ModelExtension::default(), &[], &ask("x_region", "string")).unwrap();
        let extension = ModelExtension { fields: vec![first], ..Default::default() };
        let again = new_field(&def, &extension, &[], &ask("x_region", "text")).unwrap_err();
        assert_eq!(again[0].path, "/name");
    }

    #[test]
    fn adds_options_to_a_plugin_select() {
        let def = deal();
        let request = NewOption { value: "x_on_hold".into(), label: Some("On hold".into()) };
        let (id, option) = new_option(&def, &ModelExtension::default(), "stage", &request).unwrap();
        let extension = ModelExtension { options: BTreeMap::from([(id, vec![option])]), ..Default::default() };
        let merged = extend(&def, &extension);
        let values: Vec<&str> = merged.fields[1].options.iter().map(|o| o.value.as_str()).collect();
        assert_eq!(values, ["new", "x_on_hold"]);
        let again = new_option(&def, &extension, "stage", &request).unwrap_err();
        assert!(again[0].message.contains("already"));
        assert!(new_option(&def, &ModelExtension::default(), "stage", &NewOption { value: "won".into(), label: None }).is_err());
        assert!(new_option(&def, &ModelExtension::default(), "title", &NewOption { value: "x_a".into(), label: None }).is_err());
    }

    #[test]
    fn a_plugin_field_of_the_same_name_wins() {
        let mut def = deal();
        let added = new_field(&def, &ModelExtension::default(), &[], &ask("x_region", "string")).unwrap();
        let extension = ModelExtension { fields: vec![added], ..Default::default() };
        def.fields.push(serde_json::from_value(serde_json::json!({ "id": "fld_plugin", "name": "x_region", "type": "text" })).unwrap());
        let merged = extend(&def, &extension);
        assert_eq!(merged.fields.iter().filter(|f| f.name == "x_region").count(), 1);
        assert_eq!(merged.fields.last().unwrap().id.as_deref(), Some("fld_plugin"));
    }
}
