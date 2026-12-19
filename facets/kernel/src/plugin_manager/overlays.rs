//! Organization overlays: an organization's changes to a plugin's page, kept as
//! **operations** addressed by stable ids (docs/architecture/customization.md, "Overlays").
//!
//! ```json
//! { "schema_version": 1, "ops": [
//!   { "list_columns": [ { "field": "title" }, { "field": "fld_9qk2mzt1aa", "label": "Region" } ] },
//!   { "list_sort": { "field": "expected_close", "direction": "asc" } },
//!   { "set_label": { "field": "fld_5v6ldprbyc", "label": "Stage" } },
//!   { "hide": { "field": "fld_prefhbkkqr" } },
//!   { "form_sections": [ { "label": "Deal", "fields": ["title", "customer"] } ] },
//!   { "add_filter": { "field": "status", "label": "Status", "options": "draft,won" } }
//! ] }
//! ```
//!
//! A field is named by its `fld_` id or its name; both are checked against the page's model.
//! [`check`] runs when an overlay is saved and published, [`apply`] when the page is served,
//! after the plugin patches. An op that no longer fits the page (a plugin upgrade removed the
//! field, say) is skipped and reported; the rest still apply, and the page is never broken.
//!
//! Overlays change presentation only. They cannot add widgets, change rules or widen access:
//! hiding a field takes it off the page, and record and field rules still decide what the
//! person may read or write.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;
use serde_json::{Map, Value, json};

/// The document version this kernel writes and reads.
pub const SCHEMA_VERSION: i64 = 1;
/// Largest overlay document, in bytes.
pub const MAX_BYTES: usize = 64 * 1024;
/// Most operations in one overlay.
pub const MAX_OPS: usize = 100;
/// Most items in any list of an overlay.
pub const MAX_ITEMS: usize = 200;
/// Longest label.
pub const MAX_LABEL: usize = 80;
/// Longest other text.
pub const MAX_TEXT: usize = 200;
/// Most conditions on one op.
pub const MAX_CONDITIONS: usize = 4;
/// Deepest nesting of an overlay document.
pub const MAX_DEPTH: usize = 6;

/// The operations an overlay may hold, in the order the editor offers them.
pub const OPERATIONS: &[&str] = &[
    "list_columns",
    "list_sort",
    "set_label",
    "hide",
    "show",
    "form_sections",
    "add_filter",
    "list_group",
    "set_default",
];

/// One thing wrong with an overlay: where (a JSON pointer) and what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

impl Problem {
    fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

/// A field of the page's model, as the editor and the checks need it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldInfo {
    pub id: Option<String>,
    pub name: String,
    pub label: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub required: bool,
    pub has_default: bool,
    pub read_only: bool,
    pub sortable: bool,
    pub groupable: bool,
    /// The values of a `select` field.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

/// The page's model: its name and fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ModelInfo {
    pub id: Option<String>,
    pub name: String,
    pub fields: Vec<FieldInfo>,
}

/// Field types a list can be ordered by.
const SORTABLE: &[&str] = &[
    "string", "text", "int", "integer", "decimal", "float", "number", "date", "datetime", "bool",
    "boolean", "select", "money", "currency", "sequence",
];
/// Field types a list can be grouped or filtered by.
const GROUPABLE: &[&str] = &["select", "bool", "boolean", "link", "date", "string"];

impl ModelInfo {
    /// Read a model definition as stored in the catalog (`plugin_models.definition`).
    pub fn from_definition(definition: &Value) -> Self {
        let fields = definition
            .get("fields")
            .and_then(Value::as_array)
            .map(|fields| {
                fields
                    .iter()
                    .filter_map(Value::as_object)
                    .filter_map(|field| {
                        let name = field.get("name")?.as_str()?.to_string();
                        let kind = field
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("string")
                            .to_string();
                        Some(FieldInfo {
                            id: field.get("id").and_then(Value::as_str).map(str::to_string),
                            label: field
                                .get("label")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            required: field.get("required").and_then(Value::as_bool) == Some(true),
                            has_default: field.get("default").is_some_and(|v| !v.is_null())
                                || field.get("sequence").is_some()
                                || field.get("compute").is_some(),
                            read_only: field.get("readonly").and_then(Value::as_bool) == Some(true)
                                || field.get("compute").is_some(),
                            sortable: SORTABLE.contains(&kind.as_str()),
                            groupable: GROUPABLE.contains(&kind.as_str()),
                            options: field
                                .get("options")
                                .and_then(Value::as_array)
                                .map(|options| {
                                    options
                                        .iter()
                                        .filter_map(|option| {
                                            option.get("value").and_then(|value| match value {
                                                Value::String(text) => Some(text.clone()),
                                                Value::Number(number) => Some(number.to_string()),
                                                Value::Bool(flag) => Some(flag.to_string()),
                                                _ => None,
                                            })
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            name,
                            kind,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            id: definition
                .get("model_id")
                .and_then(Value::as_str)
                .map(str::to_string),
            name: definition
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            fields,
        }
    }

    /// The field `reference` names: a `fld_` id or a field name.
    pub fn field(&self, reference: &str) -> Option<&FieldInfo> {
        self.fields
            .iter()
            .find(|field| field.id.as_deref() == Some(reference))
            .or_else(|| self.fields.iter().find(|field| field.name == reference))
    }
}

/// The name of the page's model: `model=` on the page, else on its first view.
pub fn page_model(tree: &Value) -> Option<String> {
    fn find(node: &Value) -> Option<String> {
        if let Some(model) = node.get("model").and_then(Value::as_str)
            && !model.is_empty()
        {
            return Some(model.to_string());
        }
        node.get("children")?.as_array()?.iter().find_map(find)
    }
    find(tree)
}

/// Who the page is being served to, for an op's `when` conditions.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub roles: Vec<String>,
    /// A super user holds every role.
    pub super_user: bool,
    /// The page's route values.
    pub params: HashMap<String, String>,
}

impl Context {
    fn holds(&self, role: &str) -> bool {
        self.super_user || self.roles.iter().any(|held| held == role)
    }
}

// ---------------------------------------------------------------------------------------------
// The page tree
// ---------------------------------------------------------------------------------------------

fn kind(node: &Value) -> Option<&str> {
    node.get("type").and_then(Value::as_str)
}

fn view_type(node: &Value) -> Option<&str> {
    node.get("viewType")
        .or_else(|| node.get("view_type"))
        .and_then(Value::as_str)
}

fn children(node: &Value) -> &[Value] {
    node.get("children")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// The field a node shows: `name` on a form field, `field` on a column, filter or grouping.
fn node_field(node: &Value) -> Option<&str> {
    match kind(node)? {
        "field" => node
            .get("name")
            .or_else(|| node.get("field"))
            .and_then(Value::as_str),
        "column" | "filter" | "groupby" | "group_by" | "statusbar" => node
            .get("field")
            .or_else(|| node.get("name"))
            .and_then(Value::as_str),
        _ => None,
    }
}

fn first_view_mut<'a>(node: &'a mut Value, wanted: &str) -> Option<&'a mut Value> {
    if kind(node) == Some("view") && view_type(node) == Some(wanted) {
        return Some(node);
    }
    node.get_mut("children")?
        .as_array_mut()?
        .iter_mut()
        .find_map(|child| first_view_mut(child, wanted))
}

fn first_view<'a>(node: &'a Value, wanted: &str) -> Option<&'a Value> {
    if kind(node) == Some("view") && view_type(node) == Some(wanted) {
        return Some(node);
    }
    children(node)
        .iter()
        .find_map(|child| first_view(child, wanted))
}

fn children_mut(node: &mut Value) -> Option<&mut Vec<Value>> {
    let object = node.as_object_mut()?;
    object
        .entry("children")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
}

/// The `columns` node of a list view.
fn columns_of(view: &Value) -> Option<&Value> {
    children(view)
        .iter()
        .find(|child| kind(child) == Some("columns"))
}

fn columns_of_mut(view: &mut Value) -> Option<&mut Value> {
    children_mut(view)?
        .iter_mut()
        .find(|child| kind(child) == Some("columns"))
}

/// Every field a form view shows, in order.
fn form_fields(node: &Value, out: &mut Vec<String>) {
    if kind(node) == Some("field")
        && let Some(name) = node_field(node)
    {
        out.push(name.to_string());
    }
    for child in children(node) {
        form_fields(child, out);
    }
}

/// What the page has that an overlay can change: its list columns and its form fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PageShape {
    pub has_list: bool,
    pub has_form: bool,
    pub columns: Vec<String>,
    pub form_fields: Vec<String>,
}

pub fn page_shape(tree: &Value) -> PageShape {
    let list = first_view(tree, "list");
    let form = first_view(tree, "form");
    let columns = list
        .and_then(columns_of)
        .map(|columns| {
            children(columns)
                .iter()
                .filter_map(node_field)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut fields = Vec::new();
    if let Some(form) = form {
        form_fields(form, &mut fields);
    }
    PageShape {
        has_list: list.is_some(),
        has_form: form.is_some(),
        columns,
        form_fields: fields,
    }
}

// ---------------------------------------------------------------------------------------------
// Checking
// ---------------------------------------------------------------------------------------------

fn depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

struct Checker<'a> {
    model: &'a ModelInfo,
    shape: PageShape,
    problems: Vec<Problem>,
}

impl Checker<'_> {
    fn problem(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.problems.push(Problem::new(path, message));
    }

    fn text(&mut self, value: Option<&Value>, path: &str, max: usize, required: bool) {
        match value {
            None | Some(Value::Null) if !required => {}
            Some(Value::String(text)) => {
                if text.trim().is_empty() && required {
                    self.problem(path, "must not be empty");
                } else if text.chars().count() > max {
                    self.problem(path, format!("at most {max} characters"));
                } else if text.contains('<') || text.contains('>') {
                    self.problem(path, "must be plain text");
                }
            }
            _ => self.problem(path, "must be text"),
        }
    }

    /// The field `value` names, or a problem at `path`.
    fn field(&mut self, value: Option<&Value>, path: &str) -> Option<FieldInfo> {
        let Some(reference) = value.and_then(Value::as_str) else {
            self.problem(path, "must name a field");
            return None;
        };
        match self.model.field(reference) {
            Some(field) => Some(field.clone()),
            None => {
                self.problem(
                    path,
                    format!("`{reference}` is not a field of `{}`", self.model.name),
                );
                None
            }
        }
    }

    fn conditions(&mut self, value: Option<&Value>, path: &str) {
        let Some(value) = value else { return };
        let Some(items) = value.as_array() else {
            self.problem(path, "must be a list of conditions");
            return;
        };
        if items.len() > MAX_CONDITIONS {
            self.problem(path, format!("at most {MAX_CONDITIONS} conditions"));
        }
        for (index, item) in items.iter().enumerate() {
            let at = format!("{path}/{index}");
            let Some(object) = item.as_object() else {
                self.problem(at, "must be an object");
                continue;
            };
            if let Some(role) = object.get("role") {
                if !role.as_str().is_some_and(role_name_ok) {
                    self.problem(format!("{at}/role"), "must be a role name");
                }
                if object.len() != 1 {
                    self.problem(at, "a role condition has only `role`");
                }
            } else if let Some(route) = object.get("route") {
                if !route.as_str().is_some_and(|name| {
                    !name.is_empty()
                        && name.len() <= 64
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                }) {
                    self.problem(format!("{at}/route"), "must be a route value name");
                }
                match object.get("present") {
                    None | Some(Value::Bool(_)) => {}
                    Some(_) => self.problem(format!("{at}/present"), "must be true or false"),
                }
                if object.keys().any(|key| key != "route" && key != "present") {
                    self.problem(at, "a route condition has only `route` and `present`");
                }
            } else {
                self.problem(at, "a condition is `{ role }` or `{ route, present }`");
            }
        }
    }

    fn op(&mut self, index: usize, op: &Value) {
        let path = format!("/ops/{index}");
        let Some(object) = op.as_object() else {
            self.problem(path, "an operation is an object");
            return;
        };
        let names: Vec<&String> = object.keys().filter(|key| *key != "when").collect();
        if names.len() != 1 {
            self.problem(
                path,
                format!("an operation has one of: {}", OPERATIONS.join(", ")),
            );
            return;
        }
        let name = names[0].as_str();
        self.conditions(object.get("when"), &format!("{path}/when"));
        let body = &object[name];
        let at = format!("{path}/{name}");
        match name {
            "list_columns" => self.list_columns(body, &at),
            "list_sort" => self.list_sort(body, &at),
            "set_label" => {
                if let Some(field) = self.field(body.get("field"), &format!("{at}/field"))
                    && !self.on_page(&field.name)
                {
                    self.problem(
                        format!("{at}/field"),
                        format!("`{}` is not on this page", field.name),
                    );
                }
                self.text(body.get("label"), &format!("{at}/label"), MAX_LABEL, true);
            }
            "hide" => {
                if let Some(field) = self.field(body.get("field"), &format!("{at}/field"))
                    && self.shape.form_fields.contains(&field.name)
                    && field.required
                    && !field.has_default
                {
                    self.problem(
                        format!("{at}/field"),
                        format!(
                            "`{}` is required and has no default, so the form needs it",
                            field.name
                        ),
                    );
                }
            }
            "show" => {
                self.field(body.get("field"), &format!("{at}/field"));
            }
            "form_sections" => self.form_sections(body, &at),
            "add_filter" => self.add_filter(body, &at),
            "list_group" => self.list_group(body, &at),
            "set_default" => self.set_default(body, &at),
            other => self.problem(
                at,
                format!("unknown operation `{other}` ({})", OPERATIONS.join(", ")),
            ),
        }
    }

    fn on_page(&self, name: &str) -> bool {
        self.shape.columns.iter().any(|column| column == name)
            || self.shape.form_fields.iter().any(|field| field == name)
    }

    fn list_columns(&mut self, body: &Value, at: &str) {
        if !self.shape.has_list {
            self.problem(at, "this page has no list");
            return;
        }
        let Some(items) = body.as_array() else {
            self.problem(at, "must be a list of columns");
            return;
        };
        if items.len() > MAX_ITEMS {
            self.problem(at, format!("at most {MAX_ITEMS} columns"));
        }
        let mut seen = BTreeSet::new();
        let mut visible = 0usize;
        for (index, item) in items.iter().enumerate() {
            let path = format!("{at}/{index}");
            let Some(object) = item.as_object() else {
                self.problem(path, "a column is `{ field, label?, visible? }`");
                continue;
            };
            if let Some(field) = self.field(object.get("field"), &format!("{path}/field")) {
                if !seen.insert(field.name.clone()) {
                    self.problem(
                        format!("{path}/field"),
                        format!("`{}` is listed twice", field.name),
                    );
                }
                if object.get("visible").and_then(Value::as_bool) != Some(false) {
                    visible += 1;
                }
            }
            self.text(
                object.get("label"),
                &format!("{path}/label"),
                MAX_LABEL,
                false,
            );
            match object.get("visible") {
                None | Some(Value::Bool(_)) => {}
                Some(_) => self.problem(format!("{path}/visible"), "must be true or false"),
            }
            if object
                .keys()
                .any(|key| !matches!(key.as_str(), "field" | "label" | "visible"))
            {
                self.problem(path, "a column has only `field`, `label` and `visible`");
            }
        }
        // Columns the overlay leaves out stay, at the end; only when it names every column
        // can it hide them all.
        let unlisted = self
            .shape
            .columns
            .iter()
            .filter(|column| !seen.contains(*column))
            .count();
        if visible == 0 && unlisted == 0 {
            self.problem(at, "at least one column must stay visible");
        }
    }

    fn list_sort(&mut self, body: &Value, at: &str) {
        if !self.shape.has_list {
            self.problem(at, "this page has no list");
            return;
        }
        let Some(object) = body.as_object() else {
            self.problem(at, "is `{ field, direction }`");
            return;
        };
        if let Some(field) = self.field(object.get("field"), &format!("{at}/field"))
            && !field.sortable
        {
            self.problem(
                format!("{at}/field"),
                format!("a list cannot be ordered by `{}`", field.name),
            );
        }
        match object.get("direction").and_then(Value::as_str) {
            None | Some("asc") | Some("desc") => {}
            Some(_) => self.problem(format!("{at}/direction"), "is `asc` or `desc`"),
        }
    }

    fn form_sections(&mut self, body: &Value, at: &str) {
        if !self.shape.has_form {
            self.problem(at, "this page has no form");
            return;
        }
        let Some(sections) = body.as_array() else {
            self.problem(at, "must be a list of sections");
            return;
        };
        if sections.is_empty() {
            self.problem(at, "needs at least one section");
        }
        if sections.len() > 50 {
            self.problem(at, "at most 50 sections");
        }
        let mut seen = BTreeSet::new();
        let mut total = 0usize;
        for (index, section) in sections.iter().enumerate() {
            let path = format!("{at}/{index}");
            let Some(object) = section.as_object() else {
                self.problem(path, "a section is `{ label, fields }`");
                continue;
            };
            self.text(
                object.get("label"),
                &format!("{path}/label"),
                MAX_LABEL,
                true,
            );
            let Some(fields) = object.get("fields").and_then(Value::as_array) else {
                self.problem(format!("{path}/fields"), "must be a list of fields");
                continue;
            };
            total += fields.len();
            for (position, field) in fields.iter().enumerate() {
                let field_path = format!("{path}/fields/{position}");
                if let Some(field) = self.field(Some(field), &field_path)
                    && !seen.insert(field.name.clone())
                {
                    self.problem(field_path, format!("`{}` is in two sections", field.name));
                }
            }
        }
        if total > MAX_ITEMS {
            self.problem(at, format!("at most {MAX_ITEMS} fields in all"));
        }
    }

    fn list_group(&mut self, body: &Value, at: &str) {
        if !self.shape.has_list {
            self.problem(at, "this page has no list");
            return;
        }
        let Some(object) = body.as_object() else {
            self.problem(at, "is `{ field }`");
            return;
        };
        if let Some(field) = self.field(object.get("field"), &format!("{at}/field"))
            && !field.groupable
        {
            self.problem(
                format!("{at}/field"),
                format!("a list cannot be grouped by `{}`", field.name),
            );
        }
        self.text(
            object.get("label"),
            &format!("{at}/label"),
            MAX_LABEL,
            false,
        );
        if object
            .keys()
            .any(|key| !matches!(key.as_str(), "field" | "label"))
        {
            self.problem(at, "a grouping has only `field` and `label`");
        }
    }

    fn set_default(&mut self, body: &Value, at: &str) {
        if !self.shape.has_form {
            self.problem(at, "this page has no form");
            return;
        }
        let Some(object) = body.as_object() else {
            self.problem(at, "is `{ field, value }`");
            return;
        };
        let Some(field) = self.field(object.get("field"), &format!("{at}/field")) else {
            return;
        };
        if !self.shape.form_fields.contains(&field.name) {
            self.problem(
                format!("{at}/field"),
                format!("`{}` is not on this page's form", field.name),
            );
        }
        if field.read_only {
            self.problem(
                format!("{at}/field"),
                format!("`{}` is computed or read-only", field.name),
            );
        }
        let path = format!("{at}/value");
        if let Some(message) = default_problem(&field, object.get("value")) {
            self.problem(path, message);
        }
        if object
            .keys()
            .any(|key| !matches!(key.as_str(), "field" | "value"))
        {
            self.problem(at, "a default has only `field` and `value`");
        }
    }

    fn add_filter(&mut self, body: &Value, at: &str) {
        if !self.shape.has_list {
            self.problem(at, "this page has no list");
            return;
        }
        let Some(object) = body.as_object() else {
            self.problem(at, "is `{ field, label?, options? }`");
            return;
        };
        if let Some(field) = self.field(object.get("field"), &format!("{at}/field"))
            && !field.groupable
        {
            self.problem(
                format!("{at}/field"),
                format!("a list cannot be filtered by `{}`", field.name),
            );
        }
        self.text(
            object.get("label"),
            &format!("{at}/label"),
            MAX_LABEL,
            false,
        );
        if let Some(options) = object.get("options") {
            match options.as_str() {
                Some(text) if text.chars().count() <= MAX_TEXT => {
                    let ok = text.split(',').map(str::trim).all(|token| {
                        !token.is_empty()
                            && token
                                .chars()
                                .all(|c| !matches!(c, '<' | '>' | '"' | '\'' | '`'))
                    });
                    if !ok {
                        self.problem(
                            format!("{at}/options"),
                            "a comma list of values or `Label=value`",
                        );
                    }
                }
                _ => self.problem(
                    format!("{at}/options"),
                    format!("text of at most {MAX_TEXT} characters"),
                ),
            }
        }
        if object
            .keys()
            .any(|key| !matches!(key.as_str(), "field" | "label" | "options"))
        {
            self.problem(at, "a filter has only `field`, `label` and `options`");
        }
    }
}

/// Field types a default can be given for, and how the value is checked.
fn default_problem(field: &FieldInfo, value: Option<&Value>) -> Option<String> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Some("needs a value".into());
    };
    let is_date = |text: &str| {
        let bytes = text.as_bytes();
        text.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && text
                .chars()
                .enumerate()
                .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    };
    match field.kind.as_str() {
        "string" | "text" | "email" | "url" | "phone" => match value.as_str() {
            Some(text) if text.chars().count() <= MAX_TEXT && !text.contains(['<', '>']) => None,
            _ => Some(format!("plain text of at most {MAX_TEXT} characters")),
        },
        "select" => {
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                _ => return Some("one of the field's options".into()),
            };
            (!field.options.contains(&text))
                .then(|| format!("one of the field's options ({})", field.options.join(", ")))
        }
        "int" | "integer" => value.as_i64().is_none().then(|| "a whole number".into()),
        "decimal" | "float" | "number" | "money" | "currency" => {
            value.as_f64().is_none().then(|| "a number".into())
        }
        "bool" | "boolean" => value.as_bool().is_none().then(|| "true or false".into()),
        "date" => match value.as_str() {
            Some(text) if is_date(text) || text == "today" => None,
            _ => Some("a date as YYYY-MM-DD, or `today`".into()),
        },
        other => Some(format!("a `{other}` field cannot be given a default here")),
    }
}

fn role_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// Check the roles an overlay targets.
pub fn check_roles(roles: &Value) -> Result<Vec<String>, Vec<Problem>> {
    let Some(items) = roles.as_array() else {
        return if roles.is_null() {
            Ok(Vec::new())
        } else {
            Err(vec![Problem::new("/roles", "must be a list of role names")])
        };
    };
    let mut problems = Vec::new();
    let mut out = Vec::new();
    if items.len() > 20 {
        problems.push(Problem::new("/roles", "at most 20 roles"));
    }
    for (index, item) in items.iter().enumerate() {
        match item.as_str().filter(|name| role_name_ok(name)) {
            Some(name) if !out.iter().any(|seen: &String| seen == name) => {
                out.push(name.to_string())
            }
            Some(_) => {}
            None => problems.push(Problem::new(
                format!("/roles/{index}"),
                "must be a role name",
            )),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

/// Check an overlay document (`{ schema_version?, ops }`) against the page it changes (as
/// served before overlays, after plugin patches) and the page's model.
pub fn check(document: &Value, tree: &Value, model: &ModelInfo) -> Result<(), Vec<Problem>> {
    let mut problems = Vec::new();
    let size = serde_json::to_vec(document)
        .map(|bytes| bytes.len())
        .unwrap_or(usize::MAX);
    if size > MAX_BYTES {
        problems.push(Problem::new("", format!("at most {} KB", MAX_BYTES / 1024)));
    }
    if depth(document) > MAX_DEPTH {
        problems.push(Problem::new(
            "",
            format!("nested at most {MAX_DEPTH} levels deep"),
        ));
    }
    let Some(object) = document.as_object() else {
        return Err(vec![Problem::new("", "an overlay is an object")]);
    };
    match object.get("schema_version") {
        None => {}
        Some(version) if version.as_i64() == Some(SCHEMA_VERSION) => {}
        Some(version) if version.as_i64().is_some_and(|v| v > SCHEMA_VERSION) => {
            problems.push(Problem::new(
                "/schema_version",
                "written by a newer Aether; this one reads version 1",
            ))
        }
        Some(_) => problems.push(Problem::new("/schema_version", "must be 1")),
    }
    for key in object.keys() {
        if !matches!(key.as_str(), "schema_version" | "ops") {
            problems.push(Problem::new(
                format!("/{key}"),
                "unknown key (schema_version, ops)",
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let ops = match object.get("ops") {
        None => &[][..],
        Some(Value::Array(ops)) => ops.as_slice(),
        Some(_) => return Err(vec![Problem::new("/ops", "must be a list of operations")]),
    };
    if ops.len() > MAX_OPS {
        return Err(vec![Problem::new(
            "/ops",
            format!("at most {MAX_OPS} operations"),
        )]);
    }
    let mut checker = Checker {
        model,
        shape: page_shape(tree),
        problems,
    };
    for (index, op) in ops.iter().enumerate() {
        checker.op(index, op);
    }
    if checker.problems.is_empty() {
        Ok(())
    } else {
        Err(checker.problems)
    }
}

// ---------------------------------------------------------------------------------------------
// Applying
// ---------------------------------------------------------------------------------------------

fn applies(op: &Map<String, Value>, context: &Context) -> bool {
    let Some(conditions) = op.get("when").and_then(Value::as_array) else {
        return true;
    };
    conditions.iter().all(|condition| {
        if let Some(role) = condition.get("role").and_then(Value::as_str) {
            return context.holds(role);
        }
        if let Some(route) = condition.get("route").and_then(Value::as_str) {
            let present = condition
                .get("present")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let has = context
                .params
                .get(route)
                .is_some_and(|value| !value.is_empty());
            return has == present;
        }
        false
    })
}

/// What one served page has been asked to do, across all the overlays that apply.
struct Plan<'a> {
    model: &'a ModelInfo,
    problems: Vec<String>,
}

impl Plan<'_> {
    fn name_of(&mut self, value: Option<&Value>, op: &str) -> Option<String> {
        let reference = value.and_then(Value::as_str)?;
        match self.model.field(reference) {
            Some(field) => Some(field.name.clone()),
            None => {
                self.problems.push(format!(
                    "{op}: `{reference}` is no longer a field of `{}`",
                    self.model.name
                ));
                None
            }
        }
    }
}

/// Apply overlay documents to `tree`, in order (later ones win). Returns what was skipped.
///
/// `hide` and `show` are settled across all the documents before anything is removed, so an
/// overlay for a role can show what the organization's overlay hid.
pub fn apply(
    tree: &mut Value,
    documents: &[&Value],
    model: &ModelInfo,
    context: &Context,
) -> Vec<String> {
    let mut plan = Plan {
        model,
        problems: Vec::new(),
    };
    let mut hidden: BTreeSet<String> = BTreeSet::new();
    for document in documents {
        let Some(ops) = document.get("ops").and_then(Value::as_array) else {
            continue;
        };
        for op in ops {
            let Some(object) = op.as_object() else {
                continue;
            };
            if !applies(object, context) {
                continue;
            }
            for (name, body) in object.iter().filter(|(key, _)| *key != "when") {
                let result = match name.as_str() {
                    "list_columns" => list_columns(tree, body, &mut plan),
                    "list_sort" => list_sort(tree, body, &mut plan),
                    "set_label" => set_label(tree, body, &mut plan),
                    "hide" => {
                        if let Some(field) = plan.name_of(body.get("field"), "hide") {
                            hidden.insert(field);
                        }
                        Ok(())
                    }
                    "show" => {
                        if let Some(field) = plan.name_of(body.get("field"), "show") {
                            hidden.remove(&field);
                        }
                        Ok(())
                    }
                    "form_sections" => form_sections(tree, body, &mut plan),
                    "add_filter" => add_filter(tree, body, &mut plan),
                    "list_group" => list_group(tree, body, &mut plan),
                    "set_default" => set_default(tree, body, &mut plan),
                    other => Err(format!("unknown operation `{other}`")),
                };
                if let Err(problem) = result {
                    plan.problems.push(format!("{name}: {problem}"));
                }
            }
        }
    }
    if !hidden.is_empty() {
        remove_fields(tree, &hidden);
        drop_empty_groups(tree);
    }
    plan.problems
}

fn list_columns(tree: &mut Value, body: &Value, plan: &mut Plan) -> Result<(), String> {
    let items = body.as_array().ok_or("not a list")?;
    let mut wanted: Vec<(String, Option<String>, bool)> = Vec::new();
    for item in items {
        if let Some(name) = plan.name_of(item.get("field"), "list_columns") {
            let label = item
                .get("label")
                .and_then(Value::as_str)
                .map(str::to_string);
            let visible = item.get("visible").and_then(Value::as_bool) != Some(false);
            wanted.push((name, label, visible));
        }
    }
    let view = first_view_mut(tree, "list").ok_or("the page has no list")?;
    let columns = columns_of_mut(view).ok_or("the list has no columns")?;
    let existing: Vec<Value> = std::mem::take(children_mut(columns).ok_or("no columns")?);
    let mut by_field: Vec<(Option<String>, Value)> = existing
        .into_iter()
        .map(|column| (node_field(&column).map(str::to_string), column))
        .collect();
    let mut out = Vec::new();
    for (name, label, visible) in &wanted {
        let found = by_field
            .iter()
            .position(|(field, _)| field.as_deref() == Some(name.as_str()));
        let mut column = match found {
            Some(index) => by_field.remove(index).1,
            None => json!({ "type": "column", "field": name }),
        };
        if !visible {
            continue;
        }
        if let (Some(label), Some(object)) = (label, column.as_object_mut()) {
            object.insert("label".into(), Value::String(label.clone()));
        }
        out.push(column);
    }
    // A column the overlay does not name stays, at the end, so one a plugin adds later shows.
    out.extend(by_field.into_iter().map(|(_, column)| column));
    if out.is_empty() {
        return Err("would hide every column; left as it was".into());
    }
    *children_mut(columns).ok_or("no columns")? = out;
    Ok(())
}

fn list_sort(tree: &mut Value, body: &Value, plan: &mut Plan) -> Result<(), String> {
    let Some(name) = plan.name_of(body.get("field"), "list_sort") else {
        return Ok(());
    };
    let descending = body.get("direction").and_then(Value::as_str) == Some("desc");
    let view = first_view_mut(tree, "list").ok_or("the page has no list")?;
    let object = view.as_object_mut().ok_or("the list is not an object")?;
    object.remove("defaultOrder");
    object.insert(
        "default_order".into(),
        Value::String(if descending { format!("-{name}") } else { name }),
    );
    Ok(())
}

fn set_label(tree: &mut Value, body: &Value, plan: &mut Plan) -> Result<(), String> {
    let Some(name) = plan.name_of(body.get("field"), "set_label") else {
        return Ok(());
    };
    let label = body
        .get("label")
        .and_then(Value::as_str)
        .ok_or("no label")?
        .to_string();
    fn walk(node: &mut Value, name: &str, label: &str, count: &mut usize) {
        if node_field(node) == Some(name)
            && let Some(object) = node.as_object_mut()
        {
            object.insert("label".into(), Value::String(label.to_string()));
            *count += 1;
        }
        if let Some(Value::Array(items)) = node.get_mut("children") {
            for child in items {
                walk(child, name, label, count);
            }
        }
    }
    let mut count = 0;
    walk(tree, &name, &label, &mut count);
    if count == 0 {
        return Err(format!("`{name}` is not on the page"));
    }
    Ok(())
}

fn remove_fields(node: &mut Value, hidden: &BTreeSet<String>) {
    if let Some(Value::Array(items)) = node.get_mut("children") {
        items.retain(|child| {
            !matches!(
                kind(child),
                Some("field" | "column" | "filter" | "groupby" | "group_by")
            ) || !node_field(child).is_some_and(|field| hidden.contains(field))
        });
        items.retain_mut(|child| {
            let had_children = !children(child).is_empty();
            remove_fields(child, hidden);
            // A group the hiding emptied goes too; one the plugin left empty stays.
            !(had_children && kind(child) == Some("group") && children(child).is_empty())
        });
    }
}

/// Remove `group` nodes an overlay emptied.
fn drop_empty_groups(node: &mut Value) {
    if let Some(Value::Array(items)) = node.get_mut("children") {
        for child in items.iter_mut() {
            drop_empty_groups(child);
        }
        items.retain(|child| {
            !(kind(child) == Some("group")
                && child.get("overlay").and_then(Value::as_bool) == Some(true)
                && children(child).is_empty())
        });
    }
}

/// Take the field nodes named in `names` out of `node`, keeping the first of each.
fn take_fields(node: &mut Value, names: &BTreeSet<String>, taken: &mut HashMap<String, Value>) {
    if let Some(Value::Array(items)) = node.get_mut("children") {
        let mut kept = Vec::with_capacity(items.len());
        for mut child in std::mem::take(items) {
            if kind(&child) == Some("field")
                && let Some(field) = node_field(&child).map(str::to_string)
                && names.contains(&field)
            {
                taken.entry(field).or_insert(child);
                continue;
            }
            take_fields(&mut child, names, taken);
            kept.push(child);
        }
        *items = kept;
    }
}

/// Whether a group lost every field it had (and holds nothing else).
fn is_hollow(node: &Value) -> bool {
    kind(node) == Some("group") && children(node).is_empty()
}

fn form_sections(tree: &mut Value, body: &Value, plan: &mut Plan) -> Result<(), String> {
    let sections = body.as_array().ok_or("not a list")?;
    let mut wanted: Vec<(String, Vec<String>)> = Vec::new();
    for section in sections {
        let label = section
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mut fields = Vec::new();
        for field in section
            .get("fields")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if let Some(name) = plan.name_of(Some(field), "form_sections") {
                fields.push(name);
            }
        }
        wanted.push((label, fields));
    }
    let names: BTreeSet<String> = wanted
        .iter()
        .flat_map(|(_, fields)| fields.iter().cloned())
        .collect();
    let form = first_view_mut(tree, "form").ok_or("the page has no form")?;
    // The sections go where the form's first group was (or at its end).
    let anchor = children(form)
        .iter()
        .position(|child| matches!(kind(child), Some("group" | "field")));
    let mut taken = HashMap::new();
    take_fields(form, &names, &mut taken);
    let items = children_mut(form).ok_or("the form is not an object")?;
    // Groups emptied by the move are dropped, keeping the anchor's position stable.
    let mut anchor_at = anchor.unwrap_or(items.len());
    let mut index = 0;
    items.retain(|child| {
        let keep = !is_hollow(child);
        if !keep && index < anchor_at {
            anchor_at -= 1;
        }
        index += 1;
        keep
    });
    let anchor_at = anchor_at.min(items.len());
    let groups: Vec<Value> = wanted
        .into_iter()
        .filter_map(|(label, fields)| {
            let nodes: Vec<Value> = fields
                .into_iter()
                .map(|name| {
                    taken
                        .remove(&name)
                        .unwrap_or_else(|| json!({ "type": "field", "name": name }))
                })
                .collect();
            (!nodes.is_empty()).then(
                || json!({ "type": "group", "title": label, "overlay": true, "children": nodes }),
            )
        })
        .collect();
    for (offset, group) in groups.into_iter().enumerate() {
        items.insert(anchor_at + offset, group);
    }
    Ok(())
}

fn list_group(tree: &mut Value, body: &Value, plan: &mut Plan) -> Result<(), String> {
    let Some(name) = plan.name_of(body.get("field"), "list_group") else {
        return Ok(());
    };
    let view = first_view_mut(tree, "list").ok_or("the page has no list")?;
    if let Some(object) = view.as_object_mut() {
        object.insert("default_group_by".into(), Value::String(name.clone()));
    }
    // The Group menu offers it, so the person can turn it off and on again.
    let items = children_mut(view).ok_or("the list is not an object")?;
    if !items.iter().any(|child| {
        matches!(kind(child), Some("groupby" | "group_by"))
            && node_field(child) == Some(name.as_str())
    }) {
        let mut option = Map::new();
        option.insert("type".into(), json!("groupby"));
        option.insert("field".into(), json!(name));
        if let Some(label) = body.get("label").and_then(Value::as_str) {
            option.insert("label".into(), json!(label));
        }
        items.push(Value::Object(option));
    }
    Ok(())
}

fn set_default(tree: &mut Value, body: &Value, plan: &mut Plan) -> Result<(), String> {
    let Some(name) = plan.name_of(body.get("field"), "set_default") else {
        return Ok(());
    };
    let value = body.get("value").cloned().ok_or("no value")?;
    let form = first_view_mut(tree, "form").ok_or("the page has no form")?;
    fn walk(node: &mut Value, name: &str, value: &Value, count: &mut usize) {
        if kind(node) == Some("field")
            && node_field(node) == Some(name)
            && let Some(object) = node.as_object_mut()
        {
            object.insert("default".into(), value.clone());
            *count += 1;
        }
        if let Some(Value::Array(items)) = node.get_mut("children") {
            for child in items {
                walk(child, name, value, count);
            }
        }
    }
    let mut count = 0;
    walk(form, &name, &value, &mut count);
    if count == 0 {
        return Err(format!("`{name}` is not on the form"));
    }
    Ok(())
}

fn add_filter(tree: &mut Value, body: &Value, plan: &mut Plan) -> Result<(), String> {
    let Some(name) = plan.name_of(body.get("field"), "add_filter") else {
        return Ok(());
    };
    let view = first_view_mut(tree, "list").ok_or("the page has no list")?;
    let items = children_mut(view).ok_or("the list is not an object")?;
    if items
        .iter()
        .any(|child| kind(child) == Some("filter") && node_field(child) == Some(name.as_str()))
    {
        return Ok(());
    }
    let mut filter = Map::new();
    filter.insert("type".into(), json!("filter"));
    filter.insert("field".into(), json!(name));
    for key in ["label", "options"] {
        if let Some(value) = body.get(key).and_then(Value::as_str) {
            filter.insert(key.into(), json!(value));
        }
    }
    items.push(Value::Object(filter));
    Ok(())
}

/// What the editor needs to build its controls: the model's fields, what the page shows and
/// which operations it supports.
pub fn editor_metadata(tree: &Value, model: &ModelInfo) -> Value {
    let shape = page_shape(tree);
    let mut supported: Vec<&str> = vec!["set_label", "hide", "show"];
    if shape.has_list {
        supported.extend(["list_columns", "list_sort", "add_filter", "list_group"]);
    }
    if shape.has_form {
        supported.extend(["form_sections", "set_default"]);
    }
    json!({
        "model": model,
        "columns": shape.columns,
        "form_fields": shape.form_fields,
        "has_list": shape.has_list,
        "has_form": shape.has_form,
        "operations": supported,
        "schema_version": SCHEMA_VERSION,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> ModelInfo {
        ModelInfo::from_definition(&json!({
            "model_id": "mdl_deal", "name": "deal",
            "fields": [
                { "id": "fld_title", "name": "title", "type": "string", "required": true },
                { "id": "fld_customer", "name": "customer", "type": "link", "target": "party" },
                { "id": "fld_stage", "name": "stage", "type": "select", "options": [{ "value": "new" }, { "value": "won" }] },
                { "id": "fld_amount", "name": "amount", "type": "decimal" },
                { "id": "fld_close", "name": "expected_close", "type": "date" },
                { "id": "fld_notes", "name": "notes", "type": "text" },
                { "id": "fld_tags", "name": "tags", "type": "many2many" }
            ]
        }))
    }

    fn page() -> Value {
        json!({ "type": "page", "model": "deal", "children": [
            { "type": "view", "viewType": "list", "default_order": "title", "children": [
                { "type": "search", "fields": "title" },
                { "type": "columns", "children": [
                    { "type": "column", "field": "title" },
                    { "type": "column", "field": "stage", "label": "Stage" },
                    { "type": "column", "field": "amount" }
                ] }
            ] },
            { "type": "view", "viewType": "form", "children": [
                { "type": "statusbar", "field": "stage" },
                { "type": "group", "title": "Main", "children": [
                    { "type": "field", "name": "title" },
                    { "type": "field", "name": "customer" },
                    { "type": "field", "name": "amount" }
                ] },
                { "type": "group", "title": "More", "children": [
                    { "type": "field", "name": "expected_close" },
                    { "type": "field", "name": "notes" }
                ] }
            ] }
        ] })
    }

    fn columns(tree: &Value) -> Vec<String> {
        let list = first_view(tree, "list").unwrap();
        children(columns_of(list).unwrap())
            .iter()
            .map(|c| node_field(c).unwrap().to_string())
            .collect()
    }

    fn run(ops: Value) -> (Value, Vec<String>) {
        let mut tree = page();
        let document = json!({ "ops": ops });
        assert_eq!(check(&document, &tree, &model()), Ok(()));
        let problems = apply(&mut tree, &[&document], &model(), &Context::default());
        (tree, problems)
    }

    #[test]
    fn reorders_relabels_and_hides_columns() {
        let (tree, problems) = run(json!([{ "list_columns": [
            { "field": "fld_amount", "label": "Value" },
            { "field": "title" },
            { "field": "stage", "visible": false },
            { "field": "expected_close" }
        ] }]));
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(columns(&tree), ["amount", "title", "expected_close"]);
        let list = first_view(&tree, "list").unwrap();
        assert_eq!(children(columns_of(list).unwrap())[0]["label"], "Value");
    }

    #[test]
    fn unlisted_columns_stay_at_the_end() {
        let (tree, _) = run(json!([{ "list_columns": [{ "field": "amount" }] }]));
        assert_eq!(columns(&tree), ["amount", "title", "stage"]);
    }

    #[test]
    fn sorts_and_labels() {
        let (tree, problems) = run(json!([
            { "list_sort": { "field": "fld_close", "direction": "desc" } },
            { "set_label": { "field": "fld_stage", "label": "Phase" } }
        ]));
        assert!(problems.is_empty(), "{problems:?}");
        let list = first_view(&tree, "list").unwrap();
        assert_eq!(list["default_order"], "-expected_close");
        assert_eq!(children(columns_of(list).unwrap())[1]["label"], "Phase");
        let form = first_view(&tree, "form").unwrap();
        assert_eq!(children(form)[0]["label"], "Phase", "the status bar too");
    }

    #[test]
    fn hides_and_a_later_overlay_shows_again() {
        let organization =
            json!({ "ops": [{ "hide": { "field": "amount" } }, { "hide": { "field": "notes" } }] });
        let managers = json!({ "ops": [{ "show": { "field": "fld_amount" } }] });
        let mut tree = page();
        apply(
            &mut tree,
            &[&organization, &managers],
            &model(),
            &Context::default(),
        );
        assert_eq!(columns(&tree), ["title", "stage", "amount"]);
        let mut fields = Vec::new();
        form_fields(first_view(&tree, "form").unwrap(), &mut fields);
        assert_eq!(fields, ["title", "customer", "amount", "expected_close"]);
    }

    #[test]
    fn a_section_emptied_by_hiding_is_dropped() {
        let (tree, problems) = run(json!([
            { "form_sections": [
                { "label": "Deal", "fields": ["title", "fld_customer"] },
                { "label": "Forecast", "fields": ["amount", "expected_close"] }
            ] },
            { "hide": { "field": "notes" } }
        ]));
        assert!(problems.is_empty(), "{problems:?}");
        let form = first_view(&tree, "form").unwrap();
        let titles: Vec<&str> = children(form)
            .iter()
            .filter(|c| kind(c) == Some("group"))
            .map(|c| c["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles, ["Deal", "Forecast"], "More held only notes");
    }

    #[test]
    fn regroups_the_form() {
        let (tree, problems) = run(json!([{ "form_sections": [
            { "label": "Deal", "fields": ["title", "fld_customer"] },
            { "label": "Forecast", "fields": ["amount", "expected_close"] }
        ] }]));
        assert!(problems.is_empty(), "{problems:?}");
        let form = first_view(&tree, "form").unwrap();
        let titles: Vec<&str> = children(form)
            .iter()
            .filter(|c| kind(c) == Some("group"))
            .map(|c| c["title"].as_str().unwrap())
            .collect();
        assert_eq!(
            titles,
            ["Deal", "Forecast", "More"],
            "Main emptied and dropped"
        );
        let mut fields = Vec::new();
        form_fields(form, &mut fields);
        assert_eq!(
            fields,
            ["title", "customer", "amount", "expected_close", "notes"]
        );
        assert_eq!(
            kind(&children(form)[0]),
            Some("statusbar"),
            "the status bar stays first"
        );
    }

    #[test]
    fn adds_a_filter_once() {
        let (tree, _) = run(json!([
            { "add_filter": { "field": "stage", "label": "Stage", "options": "new,won" } },
            { "add_filter": { "field": "stage" } }
        ]));
        let list = first_view(&tree, "list").unwrap();
        let filters: Vec<_> = children(list)
            .iter()
            .filter(|c| kind(c) == Some("filter"))
            .collect();
        assert_eq!(filters.len(), 1);
        assert_eq!(filters[0]["options"], "new,won");
    }

    #[test]
    fn conditions_choose_who_sees_an_op() {
        let document = json!({ "ops": [
            { "when": [{ "role": "sales.manager" }], "set_label": { "field": "amount", "label": "Value" } },
            { "when": [{ "route": "id", "present": true }], "hide": { "field": "notes" } }
        ] });
        assert_eq!(check(&document, &page(), &model()), Ok(()));
        let mut tree = page();
        apply(&mut tree, &[&document], &model(), &Context::default());
        let list = first_view(&tree, "list").unwrap();
        assert!(
            children(columns_of(list).unwrap())[2]
                .get("label")
                .is_none()
        );
        let mut context = Context {
            roles: vec!["sales.manager".into()],
            ..Context::default()
        };
        context.params.insert("id".into(), "7".into());
        let mut tree = page();
        apply(&mut tree, &[&document], &model(), &context);
        let list = first_view(&tree, "list").unwrap();
        assert_eq!(children(columns_of(list).unwrap())[2]["label"], "Value");
        let mut fields = Vec::new();
        form_fields(first_view(&tree, "form").unwrap(), &mut fields);
        assert!(!fields.contains(&"notes".to_string()));
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let bad = |ops: Value| check(&json!({ "ops": ops }), &page(), &model()).unwrap_err();
        assert_eq!(
            bad(json!([{ "hide": { "field": "fld_title" } }]))[0].path,
            "/ops/0/hide/field"
        );
        assert_eq!(
            bad(json!([{ "set_label": { "field": "nope", "label": "x" } }]))[0].path,
            "/ops/0/set_label/field"
        );
        assert_eq!(
            bad(json!([{ "set_label": { "field": "tags", "label": "x" } }]))[0].path,
            "/ops/0/set_label/field"
        );
        assert!(
            bad(json!([{ "set_label": { "field": "title", "label": "<b>x</b>" } }]))[0]
                .message
                .contains("plain")
        );
        assert!(
            bad(json!([{ "list_sort": { "field": "tags" } }]))[0]
                .message
                .contains("ordered")
        );
        assert!(
            bad(json!([{ "teleport": {} }]))[0]
                .message
                .contains("unknown")
        );
        assert!(
            bad(json!([{ "hide": {}, "show": {} }]))[0]
                .message
                .contains("one of")
        );
        assert!(
            bad(json!([{ "form_sections": [
            { "label": "A", "fields": ["title"] }, { "label": "B", "fields": ["fld_title"] }
        ] }]))[0]
                .message
                .contains("two sections")
        );
        assert!(bad(json!([{ "list_columns": [
            { "field": "title", "visible": false }, { "field": "stage", "visible": false }, { "field": "amount", "visible": false }
        ] }]))[0].message.contains("visible"));
        assert!(
            bad(json!([{ "when": [{ "eval": "1" }], "hide": { "field": "notes" } }]))[0]
                .path
                .starts_with("/ops/0/when")
        );
        assert!(check(&json!({ "ops": [], "script": "x" }), &page(), &model()).is_err());
        assert!(
            check(
                &json!({ "schema_version": 2, "ops": [] }),
                &page(),
                &model()
            )
            .is_err()
        );
    }

    #[test]
    fn a_removed_field_is_skipped_not_fatal() {
        let document = json!({ "ops": [
            { "set_label": { "field": "fld_gone", "label": "Gone" } },
            { "set_label": { "field": "title", "label": "Name" } }
        ] });
        let mut tree = page();
        let problems = apply(&mut tree, &[&document], &model(), &Context::default());
        assert_eq!(problems.len(), 1, "{problems:?}");
        let list = first_view(&tree, "list").unwrap();
        assert_eq!(children(columns_of(list).unwrap())[0]["label"], "Name");
    }

    #[test]
    fn groups_the_list_and_gives_defaults() {
        let (tree, problems) = run(json!([
            { "list_group": { "field": "fld_stage", "label": "Stage" } },
            { "set_default": { "field": "amount", "value": 100 } },
            { "set_default": { "field": "fld_close", "value": "today" } }
        ]));
        assert!(problems.is_empty(), "{problems:?}");
        let list = first_view(&tree, "list").unwrap();
        assert_eq!(list["default_group_by"], "stage");
        assert!(
            children(list)
                .iter()
                .any(|c| kind(c) == Some("groupby") && c["field"] == "stage")
        );
        let form = first_view(&tree, "form").unwrap();
        assert_eq!(children(&children(form)[1])[2]["default"], 100);
        assert_eq!(children(&children(form)[2])[0]["default"], "today");
    }

    #[test]
    fn refuses_bad_defaults() {
        let bad = |ops: Value| check(&json!({ "ops": ops }), &page(), &model()).unwrap_err();
        assert!(
            bad(json!([{ "set_default": { "field": "amount", "value": "lots" } }]))[0]
                .message
                .contains("number")
        );
        let stage = bad(json!([{ "set_default": { "field": "stage", "value": "maybe" } }]));
        assert!(stage.iter().any(|p| p.message.contains("options")), "{stage:?}");
        assert!(stage.iter().any(|p| p.message.contains("form")), "the status bar is not a form field");
        assert!(
            bad(json!([{ "set_default": { "field": "expected_close", "value": "next week" } }]))[0]
                .message
                .contains("date")
        );
        assert!(
            bad(json!([{ "set_default": { "field": "title" } }]))[0]
                .message
                .contains("value")
        );
        assert!(
            bad(json!([{ "list_group": { "field": "amount" } }]))[0]
                .message
                .contains("grouped")
        );
    }

    #[test]
    fn checks_roles() {
        assert_eq!(
            check_roles(&json!(["a.b", "a.b", "c"])),
            Ok(vec!["a.b".into(), "c".into()])
        );
        assert_eq!(check_roles(&Value::Null), Ok(vec![]));
        assert!(check_roles(&json!(["bad role"])).is_err());
    }

    #[test]
    fn metadata_lists_what_the_page_supports() {
        let meta = editor_metadata(&page(), &model());
        assert_eq!(meta["columns"], json!(["title", "stage", "amount"]));
        assert!(
            meta["operations"]
                .as_array()
                .unwrap()
                .contains(&json!("form_sections"))
        );
        assert_eq!(meta["model"]["fields"][0]["id"], "fld_title");
    }
}
