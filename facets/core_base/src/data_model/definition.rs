//! The model file format (`models/<name>.json`) and the rules a model must follow.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Where a plugin's model files are, relative to the package.
pub const MODEL_DIR: &str = "models";

const ID_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz234567";
/// Long enough that two ids never meet by chance, and that a copied or invented one stands out.
const ID_LENGTH: usize = 20;

pub const MODEL_PREFIX: &str = "mdl";
pub const FIELD_PREFIX: &str = "fld";
pub const OPTION_PREFIX: &str = "opt";
pub const INDEX_PREFIX: &str = "idx";

/// A fresh id such as `fld_k3v9xq2m7ak3v9xq2m7a`. Ids must be unique inside one model (field
/// and option ids) or one catalog (model ids). Ids made before this length (10 characters) stay valid.
pub fn new_id(prefix: &str) -> String {
    let mut bytes = [0u8; ID_LENGTH];
    rand::rng().fill(&mut bytes);
    let tail: String = bytes
        .iter()
        .map(|byte| char::from(ID_ALPHABET[usize::from(*byte) % ID_ALPHABET.len()]))
        .collect();
    format!("{prefix}_{tail}")
}

fn is_id(prefix: &str, text: &str) -> bool {
    text.strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('_'))
        .is_some_and(|tail| {
            (6..=32).contains(&tail.len())
                && tail
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// `plugin.model`: a model of another plugin, as a link names it.
pub fn foreign_target(target: &str) -> Option<(&str, &str)> {
    target
        .split_once('.')
        .filter(|(plugin, model)| is_name(plugin) && is_name(model))
}

/// A name plugin code and pages use: lowercase letters, digits and `_`, starting with a letter.
pub fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && text.len() <= 48
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    /// Short text.
    String,
    /// Long text.
    Text,
    Int,
    Float,
    /// An exact decimal with a fixed number of digits after the point (`scale`): money, pay,
    /// days of leave. Sent and received as text; see [`super::decimal`].
    Decimal,
    Bool,
    /// `YYYY-MM-DD`.
    Date,
    /// An RFC 3339 timestamp.
    Datetime,
    /// One of the field's `options`.
    Select,
    /// The id (`table:key`) of a record of another model of the plugin: its `target`.
    Link,
    /// Several records of the `target` model, kept as graph edges rather than in a column: a
    /// person's skills, a group's members. Changed with `db::relate` / `db::unrelate`, read
    /// with `db::related`.
    Many2many,
    /// The rows of another model of the plugin that point back at this record (`inverse`): the
    /// lines of an invoice. No column. Written as a list of rows with `db::create` and
    /// `db::update`, read with `expand`; see [`super::runtime::ChildField`].
    Child,
    /// Any JSON.
    Json,
    /// A picture held in the organization's media storage: an object naming the file (see
    /// [`super::media`]). A field with `multiple` holds a list of them.
    Image,
    /// Any allowed file held in the organization's media storage; same value as `image`.
    File,
}

impl FieldType {
    /// Whether records hold a value for the field. A many2many is edges and a child is rows of
    /// another model.
    pub fn has_column(self) -> bool {
        !matches!(self, Self::Many2many | Self::Child)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Text => "text",
            Self::Int => "int",
            Self::Float => "float",
            Self::Decimal => "decimal",
            Self::Bool => "bool",
            Self::Date => "date",
            Self::Datetime => "datetime",
            Self::Select => "select",
            Self::Link => "link",
            Self::Many2many => "many2many",
            Self::Child => "child",
            Self::Json => "json",
            Self::Image => "image",
            Self::File => "file",
        }
    }
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexKind {
    Plain,
    Unique,
    /// Word search (`search` filter), ranked; text and string fields only. Not a substring match: see `like`.
    Fulltext,
    /// `Fulltext` that also finds a word by its beginning ("inv" finds "invoice"). Larger, and slower to write.
    #[serde(rename = "fulltext_partial")]
    FulltextPartial,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectOption {
    /// Stable, so an option can be renamed without touching stored data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// What is stored and what code compares against.
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// An index over several fields together (for one field, use the field's own `index`).
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexDef {
    /// Stable, so fields can be renamed without rebuilding the index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Field names, in the order the index sorts by: put the field you always filter on first.
    pub fields: Vec<String>,
    /// No two records may have the same values in all of these fields.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unique: bool,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldDef {
    /// Stable identity of the column. The database stores the value under this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// What code and pages call the field. Free to change.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
    /// For a `link` to the model's own kind: the link is a parent pointer and the records form a
    /// tree (org units, reporting lines). The kernel keeps a graph edge for every parent link, so
    /// `db::tree` can walk ancestors and descendants of any depth in one query, and refuses a
    /// parent that does not exist or would make a loop.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hierarchy: bool,
    /// For `decimal`: digits after the point (default 2, at most 9). Fixed once records exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<IndexKind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SelectOption>,
    /// For `link`: the model it points at. A bare name (`note`) is a model of the same plugin;
    /// `plugin.model` (`currency.currency`) is a model of another plugin, which this plugin must
    /// list as a dependency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// For a link to another plugin's model: that model's id (`mdl_…`). `aether --sync-models`
    /// fills it in from the catalog, like every other id, so loading a plugin never has to look
    /// anything up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// Hidden from plugins and pages; the stored data is kept.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deprecated: bool,
    /// Record changes to this field in the record's chatter. Needs the model's chatter on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub track: bool,
    /// For `image` and `file`: the field holds a list of files rather than one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub multiple: bool,
    /// For `int`, `float` and `decimal`: the smallest value allowed (a number, or text for a decimal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<Value>,
    /// For `int`, `float` and `decimal`: the largest value allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<Value>,
    /// For `string` and `text`: the fewest characters allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<u32>,
    /// For `string` and `text`: a regular expression the whole value must match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// For `string`: a naming series. A record created without a value gets the next number of
    /// the series, allocated inside the create's transaction so numbers are never skipped or repeated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<SequenceDef>,
    /// A copy of a field of the record a link points at: `"customer.name"` is the `name` of the
    /// record in this model's `customer` link (a link to a model of the same plugin). Filled by the
    /// kernel on every write of the record and read-only for plugins. It is a copy: a change to the
    /// linked record shows here when this record is next written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related: Option<String>,
    /// A number calculated from the record's own whole-number and decimal fields, such as
    /// `"qty * price"` (see [`super::compute`]). Stored, so it can be filtered and indexed; recalculated
    /// on every write of the record and read-only for plugins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute: Option<String>,
    /// For a `child` field: the link of the target model that points back at this model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inverse: Option<String>,
    /// For a `child` field: an `int` field of the target model that the kernel sets to each row's
    /// position (1, 2, 3 …) when rows are written, and the rows are read in that order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
}

/// When a naming series starts again from 1.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SequenceReset {
    #[default]
    Never,
    Yearly,
    Monthly,
}

/// A naming series such as `INV-{YYYY}-{#####}`: literal text, `{YYYY}`, `{YY}`, `{MM}` (the date the
/// record is created, UTC) and one `{#####}` for the zero-padded number.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SequenceDef {
    pub pattern: String,
    #[serde(default)]
    pub reset: SequenceReset,
    /// A field of the model (a link or a string): each value has its own counter, so the numbers
    /// of one company (or one warehouse) run without gaps of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Number the record when it first gets one of these values, instead of when it is created:
    /// a draft has no number, so a deleted draft leaves no gap in the series.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assign_on: Option<SequenceTrigger>,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SequenceTrigger {
    /// A `select` field of the model, usually the state.
    pub field: String,
    pub values: Vec<String>,
}

/// A rule every record of the model must satisfy after it is written, such as "the end date is
/// not before the start date". `require` is a filter (see the queries doc); a write that leaves
/// the record not matching it is refused with `message`.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckDef {
    pub require: serde_json::Map<String, Value>,
    pub message: String,
}

/// No two records that match `when` may share the values of `fields`. The database cannot index
/// "only some rows", so the kernel enforces it after every create and update, in the write's own
/// transaction (a refused write changes nothing). An empty `when` makes it an ordinary unique key.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UniqueWhenDef {
    /// One or more fields (usually the group: `item`).
    pub fields: Vec<String>,
    #[serde(default)]
    pub when: serde_json::Map<String, Value>,
    pub message: String,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// How a model is shown. Presentation only: changing it never touches stored data.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewDef {
    /// Field names of the list's columns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub form: Vec<FormSection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sort: Vec<SortKey>,
    /// How the list opens: `table` when left out. A person's own choice (kept with their preferences) wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<ListLayout>,
    /// The layouts a person can switch between; empty offers every one that can be drawn (`grid` and
    /// `gallery` need a `card`). Must include `layout`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<ListLayout>,
    /// What a card shows in the `grid` and `gallery` layouts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<CardDef>,
}

/// One way to draw a list of records.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListLayout {
    /// Columns, one row per record (the default).
    Table,
    /// The same table, closer together.
    Rows,
    /// Cards in a grid: a picture, a title and a few fields.
    Grid,
    /// Large pictures with the title underneath.
    Gallery,
    /// One line per record with a small picture.
    List,
    /// Wide cards in one column.
    Feed,
    /// A column of cards per value of the card's `badge`.
    Board,
    /// Cards newest first, under the day of the card's `date`.
    Timeline,
}

/// What a card shows. Every name is a field of the model.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardDef {
    /// The heading. Left out, the model's `title_field`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// An `image` or `file` field whose first picture heads the card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// A `select` or `bool` field shown as a badge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    /// A `date` or `datetime` field, for `timeline`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Further fields, label and value, at most 4.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormSection {
    pub section: String,
    /// Columns of field names.
    pub columns: Vec<Vec<String>>,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SortKey {
    pub field: String,
    #[serde(default)]
    pub dir: Option<String>,
}

/// Whether anonymous visitors may use a record's chatter.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisitorChatter {
    /// Visitors never see it. The default.
    #[default]
    None,
    /// Visitors can read messages, on records they can read.
    Read,
    /// Visitors can read and post messages (never notes).
    ReadWrite,
}

fn yes() -> bool {
    true
}

/// The conversation and history panel of a record. A model has none unless it asks.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatterDef {
    #[serde(default)]
    pub enabled: bool,
    /// Messages, which notify the record's followers.
    #[serde(default = "yes")]
    pub messages: bool,
    /// Internal notes, which notify nobody (except people mentioned).
    #[serde(default = "yes")]
    pub notes: bool,
    #[serde(default = "yes")]
    pub followers: bool,
    /// Record the changes to fields marked `track`.
    #[serde(default = "yes")]
    pub track_changes: bool,
    #[serde(default)]
    pub visitors: VisitorChatter,
    /// A `link` field of this model. Adding, changing or removing a record writes a line ("Added Dependent: Ann", "Updated …", "Removed …") into the thread
    /// of the record the link points to, so the parent's history shows what happened on its tabs. Works whether or not
    /// this model's own chatter is `enabled`; the line only shows if the linked model has chatter on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_to: Option<String>,
}

impl Default for ChatterDef {
    fn default() -> Self {
        Self {
            enabled: false,
            messages: true,
            notes: true,
            followers: true,
            track_changes: true,
            visitors: VisitorChatter::None,
            log_to: None,
        }
    }
}

/// Every Nth version of a record is a full snapshot; the ones between hold only what changed.
pub const DEFAULT_SNAPSHOT_EVERY: u32 = 20;

/// The word `all` in `history.fields`.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AllFields {
    All,
}

/// Which fields a record's versions keep.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HistoryFields {
    /// `"all"`: every field.
    Every(AllFields),
    /// Only these fields, by name.
    Some(Vec<String>),
}

impl Default for HistoryFields {
    fn default() -> Self {
        Self::Every(AllFields::All)
    }
}

/// The version store of a model's records: what each record looked like after every write. A
/// model has none unless it asks. See `docs/architecture/history.md`.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryDef {
    /// Everything else is ignored unless this is true.
    #[serde(default)]
    pub enabled: bool,
    /// How long versions are kept; `0` keeps them forever. Absent: the organization setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_days: Option<u32>,
    #[serde(default)]
    pub fields: HistoryFields,
    /// Every Nth version is a full snapshot (default [`DEFAULT_SNAPSHOT_EVERY`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_every: Option<u32>,
}

#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelDef {
    /// Stable identity of the model; its records live in the table of this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plural_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Name of the field that titles a record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_field: Option<String>,
    /// How a record is named when one field is not enough: `{first_name} {last_name}`. Each
    /// `{name}` is a field of the model; it is used instead of `title_field` wherever the kernel
    /// shows a link as a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_template: Option<String>,
    pub fields: Vec<FieldDef>,
    /// Indexes over several fields.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indexes: Vec<IndexDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewDef>,
    /// The record's conversation and history. Absent means off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chatter: Option<ChatterDef>,
    /// The record's version store. Absent means off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<HistoryDef>,
    /// Rules every record must satisfy after a write.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CheckDef>,
    /// Uniqueness among the records that match a filter ("one preferred supplier per item").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unique_when: Vec<UniqueWhenDef>,
    /// Whether people may import files into this model from its lists, and how. `{}` lets the
    /// importer write records itself (the model's checks and rules apply); `{ "function": ... }`
    /// sends each row through a function of the plugin. Absent: no Import screen for this model
    /// (a plugin may still run `import::start` itself).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<ImportHookDef>,
    /// Whether lists of this model offer Export, and `aether export` takes it (default: no). People
    /// get only what they may read; a plugin may still run `export::run` itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub export: bool,
    /// Lets other plugins add fields to this model with `extends` (default: no).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extensible: bool,
    /// `plugin.model` of another plugin's model that this one adds fields to. It has no table of
    /// its own: its fields become columns of that model's table, under this model's field ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// `plugin.model` this model is built from: its own table with the parent's fields (same
    /// ids) followed by its own. Resolved before the model is planned or loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherits: Option<String>,
}

/// How a model takes imported rows (`"import": {}` or `"import": { "function": "import_employee", ... }`).
///
/// With a function, it is called once per row, as the person importing, with
/// `{ "model", "row", "data", "existing", "dry_run" }`: `data` holds the row's values by field name
/// (links already found, defaults filled in, plus the `fields` below), `existing` the record the
/// mapping's `key` matched, or null. It creates or updates whatever it needs and answers the
/// model's record (with its `id`), or null for a matched record when nothing changed. In a dry run every write it makes is taken back, events and
/// notifications are not sent, and anything else with an effect outside the database is refused.
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportHookDef {
    /// The plugin function that takes one row. Absent: the importer creates and updates records itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    /// Columns the function takes that are not fields of the model (a person's `first_name` on an
    /// employee, say). Written like model fields; they are offered when mapping a file and sent in
    /// `data`, never stored on the model by the kernel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldDef>,
    /// Required fields of the model the function fills itself (a number it allocates, a record it
    /// creates first), so a file need not give them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<String>,
    /// The function that takes back a record the import created, with `{ "model", "id" }`, when
    /// the import is undone. Absent means the record is deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
}

/// The fields a file is mapped onto: the model's own, then the import hook's columns. A field the
/// hook `fills` is not required of the file.
pub fn import_fields<'a>(own: impl Iterator<Item = &'a FieldDef>, hook: Option<&ImportHookDef>) -> Vec<FieldDef> {
    let mut fields: Vec<FieldDef> = own.cloned().collect();
    if let Some(hook) = hook {
        for field in &mut fields {
            if hook.fills.contains(&field.name) {
                field.required = false;
            }
        }
        for field in &hook.fields {
            if !fields.iter().any(|f| f.name == field.name) {
                fields.push(field.clone());
            }
        }
    }
    fields
}

impl ModelDef {
    /// The model as the importer maps a file onto it (see [`import_fields`]).
    pub fn for_import(&self) -> ModelDef {
        ModelDef { fields: import_fields(self.fields.iter(), self.import.as_ref()), ..self.clone() }
    }
}

/// The field names a `title_template` uses, in order: `{first} {last}` → `first`, `last`.
pub fn template_fields(template: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        let name = after[..close].trim();
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
        rest = &after[close + 1..];
    }
    names
}

/// A `title_template` filled from `value(name)`; a field with no value contributes nothing and
/// the spaces around it collapse.
pub fn fill_template(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        out.push_str(&value(after[..close].trim()).unwrap_or_default());
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Error)]
pub enum ModelFileError {
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("{path}: the model is named `{name}`, so the file must be `{name}.json`")]
    WrongFileName { path: PathBuf, name: String },
    #[error("{path}: {problems}", problems = .problems.join("; "))]
    Invalid {
        path: PathBuf,
        problems: Vec<String>,
    },
    #[error("{problems}", problems = .0.join("; "))]
    InvalidSet(Vec<String>),
}

impl ModelDef {
    /// The model's history settings when it has the version store switched on.
    pub fn history_on(&self) -> Option<&HistoryDef> {
        self.history.as_ref().filter(|history| history.enabled)
    }

    /// The model's chatter settings when it has chatter switched on.
    pub fn chatter_on(&self) -> Option<&ChatterDef> {
        self.chatter.as_ref().filter(|chatter| chatter.enabled)
    }

    /// The fields that are in use (not hidden).
    pub fn live_fields(&self) -> impl Iterator<Item = &FieldDef> {
        self.fields.iter().filter(|field| !field.deprecated)
    }

    /// Everything wrong with this definition on its own. Ids must already be assigned
    /// (see [`sync_ids`]); a missing one is a problem.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let model = &self.name;
        if !is_name(&self.name) {
            problems.push(format!(
                "model name `{model}` must be lowercase letters, digits and `_`, starting with a letter"
            ));
        }
        match self.model_id.as_deref() {
            None => problems.push(format!(
                "model `{model}` has no `model_id`; run `aether --sync-models`"
            )),
            Some(id) if !is_id(MODEL_PREFIX, id) => {
                problems.push(format!(
                    "model `{model}`: `model_id` `{id}` is not like `mdl_k3v9xq2m7a`"
                ));
            }
            Some(_) => {}
        }

        let mut names = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for field in &self.fields {
            let name = &field.name;
            if !is_name(name) || name == "id" {
                problems.push(format!(
                    "{model}.{name}: a field name is lowercase letters, digits and `_`, starting with a letter, and is not `id`"
                ));
            }
            if !names.insert(name.as_str()) {
                problems.push(format!("{model}: two fields are called `{name}`"));
            }
            match field.id.as_deref() {
                None => problems.push(format!(
                    "{model}.{name} has no `id`; run `aether --sync-models`"
                )),
                Some(id) if !is_id(FIELD_PREFIX, id) => {
                    problems.push(format!(
                        "{model}.{name}: id `{id}` is not like `fld_k3v9xq2m7a`"
                    ));
                }
                Some(id) => {
                    if !ids.insert(id) {
                        problems.push(format!(
                            "{model}.{name}: id `{id}` is used by another field"
                        ));
                    }
                }
            }
            field_problems(model, field, &mut problems);
        }

        for (position, field) in self.fields.iter().enumerate() {
            if let Some(compute) = &field.compute
                && let Ok(expr) = super::compute::Expr::parse(compute)
            {
                for rollup in expr.rollups() {
                    match self.live_fields().find(|f| f.name == rollup.child) {
                        Some(f) if f.kind == FieldType::Child => {}
                        _ => problems.push(format!("{model}.{}: `compute` rolls up `{}`, which is not a child field of this model", field.name, rollup.child)),
                    }
                }
                for used in expr.fields() {
                    match self
                        .fields
                        .iter()
                        .position(|f| !f.deprecated && f.name == used)
                    {
                        None => problems.push(format!(
                            "{model}.{}: `compute` uses `{used}`, which is not a field",
                            field.name
                        )),
                        Some(at) => {
                            let input = &self.fields[at];
                            if !matches!(input.kind, FieldType::Int | FieldType::Decimal) {
                                problems.push(format!("{model}.{}: `compute` uses `{used}`, which is not a whole-number or decimal field", field.name));
                            } else if input.compute.is_some() && at >= position {
                                problems.push(format!("{model}.{}: `compute` uses the calculated field `{used}`, which must be declared before it", field.name));
                            }
                        }
                    }
                }
            }
            if let Some(related) = &field.related
                && let Some((link, _)) = related.split_once('.')
            {
                match self.live_fields().find(|f| f.name == link) {
                    Some(l) if l.kind == FieldType::Link && l.target.as_deref().is_some_and(|t| foreign_target(t).is_none()) => {}
                    _ => problems.push(format!("{model}.{}: `related` needs `{link}` to be a link to a model of this plugin", field.name)),
                }
            }
        }

        let mut index_ids = BTreeSet::new();
        for (position, index) in self.indexes.iter().enumerate() {
            let label = format!("{model}: index #{}", position + 1);
            match index.id.as_deref() {
                None => problems.push(format!("{label} has no `id`")),
                Some(id) if !is_id(INDEX_PREFIX, id) => {
                    problems.push(format!("{label}: id `{id}` is not like `idx_k3v9xq2m7a`"))
                }
                Some(id) => {
                    if !index_ids.insert(id) {
                        problems.push(format!("{label}: id `{id}` is used twice"));
                    }
                }
            }
            if !(2..=8).contains(&index.fields.len()) {
                problems.push(format!(
                    "{label} needs 2 to 8 fields (one field takes `index` on the field itself)"
                ));
            }
            let mut seen = BTreeSet::new();
            for name in &index.fields {
                match self.live_fields().find(|field| &field.name == name) {
                    None => problems.push(format!("{label}: `{name}` is not a field")),
                    Some(field) if matches!(field.kind, FieldType::Json | FieldType::Text) => {
                        problems.push(format!(
                            "{label}: json and text fields cannot be indexed (`{name}`)"
                        ));
                    }
                    Some(_) => {}
                }
                if !seen.insert(name.as_str()) {
                    problems.push(format!("{label}: `{name}` is listed twice"));
                }
            }
        }

        if self.checks.len() > MAX_CHECKS {
            problems.push(format!("{model}: at most {MAX_CHECKS} checks"));
        }
        for (position, check) in self.checks.iter().enumerate() {
            let label = format!("{model}: check #{}", position + 1);
            if check.message.trim().is_empty() || check.message.chars().count() > 200 {
                problems.push(format!("{label}: `message` is 1 to 200 characters"));
            }
            match super::query::Filter::parse(&check.require) {
                Err(error) => problems.push(format!("{label}: {error}")),
                Ok(filter) => {
                    if let Err(error) =
                        super::query::compile_filter(&filter, &FieldNames(&self.fields), "c")
                    {
                        problems.push(format!("{label}: {error}"));
                    }
                }
            }
        }
        for field in self.live_fields() {
            let Some(sequence) = &field.sequence else { continue };
            let label = format!("{model}.{}", field.name);
            if let Some(scope) = &sequence.scope {
                let ok = self.live_fields().any(|f| {
                    &f.name == scope && matches!(f.kind, FieldType::Link | FieldType::String)
                });
                if !ok {
                    problems.push(format!("{label}: sequence `scope` `{scope}` is not a link or string field"));
                }
            }
            if let Some(trigger) = &sequence.assign_on {
                match self.live_fields().find(|f| f.name == trigger.field) {
                    Some(f) if f.kind == FieldType::Select => {
                        for value in &trigger.values {
                            if !f.options.iter().any(|o| &o.value == value) {
                                problems.push(format!("{label}: `assign_on` value `{value}` is not an option of `{}`", f.name));
                            }
                        }
                        if trigger.values.is_empty() {
                            problems.push(format!("{label}: `assign_on` needs at least one value"));
                        }
                    }
                    _ => problems.push(format!("{label}: `assign_on.field` must be a select field of the model")),
                }
            }
        }
        if self.unique_when.len() > MAX_CHECKS {
            problems.push(format!("{model}: at most {MAX_CHECKS} `unique_when` rules"));
        }
        for (position, rule) in self.unique_when.iter().enumerate() {
            let label = format!("{model}: unique_when #{}", position + 1);
            if rule.message.trim().is_empty() || rule.message.chars().count() > 200 {
                problems.push(format!("{label}: `message` is 1 to 200 characters"));
            }
            if rule.fields.is_empty() || rule.fields.len() > 8 {
                problems.push(format!("{label} needs 1 to 8 fields"));
            }
            for name in &rule.fields {
                if !self.live_fields().any(|f| &f.name == name && f.kind.has_column()) {
                    problems.push(format!("{label}: `{name}` is not a field with a value"));
                }
            }
            match super::query::Filter::parse(&rule.when) {
                Err(error) => problems.push(format!("{label}: {error}")),
                Ok(filter) => {
                    if let Err(error) =
                        super::query::compile_filter(&filter, &FieldNames(&self.fields), "u")
                    {
                        problems.push(format!("{label}: {error}"));
                    }
                }
            }
        }
        if let Some(name) = self.chatter.as_ref().and_then(|c| c.log_to.as_ref()) {
            let is_link = self
                .live_fields()
                .any(|f| &f.name == name && f.kind == FieldType::Link && !f.hierarchy);
            if !is_link {
                problems.push(format!("{model}: `chatter.log_to` must name a `link` field of the model, not `{name}`"));
            }
        }
        if let Some(chatter) = &self.chatter {
            if chatter.visitors != VisitorChatter::None && !chatter.enabled {
                problems.push(format!(
                    "{model}: `chatter.visitors` needs `chatter.enabled`"
                ));
            }
            if chatter.visitors == VisitorChatter::ReadWrite && !chatter.messages {
                problems.push(format!(
                    "{model}: visitors post messages, so `visitors: read_write` needs `messages`"
                ));
            }
        }
        if let Some(history) = &self.history {
            if history.snapshot_every == Some(0) {
                problems.push(format!("{model}: `history.snapshot_every` must be at least 1"));
            }
            if let HistoryFields::Some(names) = &history.fields {
                if names.is_empty() {
                    problems.push(format!(
                        "{model}: `history.fields` is empty (write \"all\" or name the fields)"
                    ));
                }
                for name in names {
                    if !self.live_fields().any(|field| &field.name == name) {
                        problems.push(format!(
                            "{model}: `history.fields` names `{name}`, which is not a field"
                        ));
                    }
                }
            }
        }
        if let Some(tracked) = self
            .fields
            .iter()
            .find(|field| field.track && field.kind == FieldType::Json)
        {
            problems.push(format!(
                "{model}.{}: json fields cannot be tracked",
                tracked.name
            ));
        }
        if self.fields.iter().any(|field| field.track)
            && !self.chatter_on().is_some_and(|c| c.track_changes)
        {
            problems.push(format!("{model}: a field is marked `track` but the model's chatter (with `track_changes`) is not on"));
        }
        if let Some(title) = &self.title_field
            && !self.live_fields().any(|field| &field.name == title)
        {
            problems.push(format!("{model}: `title_field` `{title}` is not a field"));
        }
        if let Some(template) = &self.title_template {
            let names = template_fields(template);
            if names.is_empty() {
                problems.push(format!(
                    "{model}: `title_template` names no field (write `{{field}}` for each)"
                ));
            }
            for name in names {
                if !self.live_fields().any(|field| field.name == name) {
                    problems.push(format!(
                        "{model}: `title_template` uses `{{{name}}}`, which is not a field"
                    ));
                }
            }
        }
        if let Some(view) = &self.view {
            let known = |name: &str| self.live_fields().any(|field| field.name == name);
            let referenced = view
                .list
                .iter()
                .chain(view.form.iter().flat_map(|s| s.columns.iter().flatten()))
                .chain(view.sort.iter().map(|key| &key.field));
            for name in referenced {
                if !known(name) {
                    problems.push(format!(
                        "{model}: the view names `{name}`, which is not a field"
                    ));
                }
            }
            self.layout_problems(view, &mut problems);
        }
        if let Some(hook) = &self.import {
            if hook.function.is_none() && (!hook.fields.is_empty() || !hook.fills.is_empty() || hook.undo.is_some()) {
                problems.push(format!("{model}: `import` has columns, `fills` or `undo` but no `function` to take them"));
            }
            for function in hook.function.iter().chain(hook.undo.iter()) {
                if !is_name(function) {
                    problems.push(format!("{model}: `import` names the function `{function}`, which is not a function name"));
                }
            }
            for name in &hook.fills {
                if !self.fields.iter().any(|own| &own.name == name) {
                    problems.push(format!("{model}: `import.fills` names `{name}`, which is not a field"));
                }
            }
            for field in &hook.fields {
                if !is_name(&field.name) {
                    problems.push(format!("{model}: the import column `{}` must be lowercase letters, digits and `_`", field.name));
                }
                if self.fields.iter().any(|own| own.name == field.name) {
                    problems.push(format!("{model}: the import column `{}` is already a field of the model", field.name));
                }
            }
        }
        self.extension_problems(&mut problems);
        problems
    }

    /// What the view's `layout`, `layouts` and `card` need: names that are fields, a card to draw cards
    /// from, and a default that people can reach.
    fn layout_problems(&self, view: &ViewDef, problems: &mut Vec<String>) {
        let model = &self.name;
        let field = |name: &str| self.live_fields().find(|field| field.name == name);
        let wants_cards = |layout: &ListLayout| !matches!(layout, ListLayout::Table | ListLayout::Rows);
        let named: Vec<&ListLayout> = view.layout.iter().chain(view.layouts.iter()).collect();
        if named.iter().any(|layout| wants_cards(layout)) && view.card.is_none() {
            problems.push(format!("{model}: the view uses a card layout but has no `card` to draw"));
        }
        if let Some(card) = &view.card {
            if named.contains(&&ListLayout::Board) && card.badge.is_none() {
                problems.push(format!("{model}: `board` needs the card's `badge` for its columns"));
            }
            if named.contains(&&ListLayout::Timeline) && card.date.is_none() {
                problems.push(format!("{model}: `timeline` needs the card's `date`"));
            }
        }
        if let Some(layout) = &view.layout
            && !view.layouts.is_empty()
            && !view.layouts.contains(layout)
        {
            problems.push(format!("{model}: the view's `layout` is not one of its `layouts`"));
        }
        if let Some((i, _)) = view.layouts.iter().enumerate().find(|(i, layout)| view.layouts[..*i].contains(layout)) {
            problems.push(format!("{model}: `layouts` lists the same layout twice (item {})", i + 1));
        }
        let Some(card) = &view.card else { return };
        if card.fields.len() > 4 {
            problems.push(format!("{model}: a `card` shows at most 4 `fields`"));
        }
        let own = [
            ("title", card.title.as_ref(), None),
            ("subtitle", card.subtitle.as_ref(), None),
            ("image", card.image.as_ref(), Some(&[FieldType::Image, FieldType::File][..])),
            ("badge", card.badge.as_ref(), Some(&[FieldType::Select, FieldType::Bool][..])),
            ("date", card.date.as_ref(), Some(&[FieldType::Date, FieldType::Datetime][..])),
        ];
        for (role, name, kinds) in own {
            let Some(name) = name else { continue };
            match (field(name), kinds) {
                (None, _) => problems.push(format!("{model}: the card's `{role}` names `{name}`, which is not a field")),
                (Some(found), Some(kinds)) if !kinds.contains(&found.kind) => problems.push(format!(
                    "{model}: the card's `{role}` field `{name}` must be of type {}",
                    kinds.iter().map(|kind| kind.as_str()).collect::<Vec<_>>().join(" or ")
                )),
                _ => {}
            }
        }
        for name in &card.fields {
            if field(name).is_none() {
                problems.push(format!("{model}: the card's `fields` names `{name}`, which is not a field"));
            }
        }
        if view.layout.is_none() && view.layouts.is_empty() {
            problems.push(format!("{model}: the view has a `card` but no `layout` or `layouts` that draws it"));
        }
    }

    /// What `extends` and `inherits` forbid. An extender's columns sit on another plugin's
    /// table, which inserts rows without knowing them, so it may only add plain optional fields.
    fn extension_problems(&self, problems: &mut Vec<String>) {
        let model = &self.name;
        for (key, target) in [("extends", &self.extends), ("inherits", &self.inherits)] {
            if let Some(target) = target
                && !target.split_once('.').is_some_and(|(plugin, name)| is_name(plugin) && is_name(name))
            {
                problems.push(format!("{model}: `{key}` `{target}` must be `plugin.model`"));
            }
        }
        if self.extends.is_some() && self.inherits.is_some() {
            problems.push(format!("{model}: `extends` and `inherits` cannot both be set"));
        }
        if self.extends.is_none() {
            return;
        }
        if self.extensible {
            problems.push(format!("{model}: an extender cannot be `extensible`"));
        }
        for field in &self.fields {
            let name = &field.name;
            if field.required && field.default.is_none() {
                problems.push(format!("{model}.{name}: an extender field that is `required` needs a `default` (the owner inserts rows without it)"));
            }
            if matches!(field.kind, FieldType::Child | FieldType::Many2many) || field.hierarchy || field.sequence.is_some() {
                problems.push(format!("{model}.{name}: an extender cannot add a child, many2many, hierarchy or sequence field"));
            }
        }
        for (key, present) in [
            ("checks", !self.checks.is_empty()),
            ("unique_when", !self.unique_when.is_empty()),
            ("indexes", !self.indexes.is_empty()),
            ("chatter", self.chatter.is_some()),
            ("history", self.history.is_some()),
        ] {
            if present {
                problems.push(format!("{model}: an extender cannot set `{key}`; the owner's model decides it"));
            }
        }
    }
}

/// Most checks one model may have.
pub const MAX_CHECKS: usize = 20;

/// Field names of a model, to validate a filter before any schema exists.
struct FieldNames<'a>(&'a [FieldDef]);

impl super::query::Columns for FieldNames<'_> {
    fn column(&self, field: &str) -> Result<String, super::query::QueryError> {
        if self
            .0
            .iter()
            .any(|f| !f.deprecated && f.name == field && f.kind.has_column())
        {
            Ok(field.to_string())
        } else {
            Err(super::query::QueryError::Invalid(format!(
                "`{field}` is not a field of this model"
            )))
        }
    }

    fn value(&self, _field: &str, value: &Value) -> Result<Value, super::query::QueryError> {
        Ok(value.clone())
    }
}

fn field_problems(model: &str, field: &FieldDef, problems: &mut Vec<String>) {
    let name = &field.name;
    let numeric = matches!(
        field.kind,
        FieldType::Int | FieldType::Float | FieldType::Decimal
    );
    let texty = matches!(field.kind, FieldType::String | FieldType::Text);
    if (field.min.is_some() || field.max.is_some()) && !numeric {
        problems.push(format!(
            "{model}.{name}: `min` and `max` are only for int, float and decimal fields"
        ));
    }
    if numeric {
        let scale = field.scale.unwrap_or(super::decimal::DEFAULT_SCALE);
        let mut bounds = Vec::new();
        for (label, bound) in [("min", &field.min), ("max", &field.max)] {
            let Some(bound) = bound else { continue };
            match number_of(field.kind, bound, scale) {
                Ok(number) => bounds.push(number),
                Err(reason) => problems.push(format!("{model}.{name}: `{label}` {reason}")),
            }
        }
        if let [low, high] = bounds[..]
            && low > high
        {
            problems.push(format!("{model}.{name}: `min` is above `max`"));
        }
    }
    if (field.min_length.is_some() || field.pattern.is_some()) && !texty {
        problems.push(format!(
            "{model}.{name}: `min_length` and `pattern` are only for string and text fields"
        ));
    }
    if let (Some(min), Some(max)) = (field.min_length, field.max_length)
        && min > max
    {
        problems.push(format!(
            "{model}.{name}: `min_length` is above `max_length`"
        ));
    }
    if let Some(pattern) = &field.pattern
        && let Err(reason) = super::runtime::compile_pattern(pattern)
    {
        problems.push(format!("{model}.{name}: `pattern` {reason}"));
    }
    if field.related.is_some() || field.compute.is_some() {
        if field.related.is_some() && field.compute.is_some() {
            problems.push(format!(
                "{model}.{name}: a field is `related` or `compute`, not both"
            ));
        }
        if field.required || field.default.is_some() || field.sequence.is_some() {
            problems.push(format!("{model}.{name}: a calculated field cannot be `required`, have a `default` or a `sequence`"));
        }
    }
    if let Some(compute) = &field.compute {
        if !matches!(field.kind, FieldType::Int | FieldType::Decimal) {
            problems.push(format!(
                "{model}.{name}: only int and decimal fields can be calculated"
            ));
        }
        if let Err(reason) = super::compute::Expr::parse(compute) {
            problems.push(format!("{model}.{name}: `compute` {reason}"));
        }
    }
    if let Some(related) = &field.related {
        if matches!(
            field.kind,
            FieldType::Link
                | FieldType::Many2many
                | FieldType::Child
                | FieldType::Json
                | FieldType::Select
        ) {
            problems.push(format!("{model}.{name}: a `related` field cannot be a link, select, many2many or json field"));
        }
        if related
            .split_once('.')
            .is_none_or(|(link, target)| !is_name(link) || !is_name(target))
        {
            problems.push(format!(
                "{model}.{name}: `related` is `link_field.field`, such as `customer.name`"
            ));
        }
    }
    if let Some(sequence) = &field.sequence {
        if field.kind != FieldType::String {
            problems.push(format!(
                "{model}.{name}: only string fields can have a `sequence`"
            ));
        }
        if let Err(reason) = super::sequence::Pattern::parse(&sequence.pattern) {
            problems.push(format!("{model}.{name}: sequence `pattern` {reason}"));
        }
        if field.default.is_some() {
            problems.push(format!("{model}.{name}: a sequence field has no `default`"));
        }
    }
    match field.kind {
        FieldType::Select => {
            if field.options.is_empty() {
                problems.push(format!("{model}.{name}: a select field needs `options`"));
            }
            let mut values = BTreeSet::new();
            let mut ids = BTreeSet::new();
            for option in &field.options {
                if option.value.trim().is_empty() || !values.insert(option.value.as_str()) {
                    problems.push(format!(
                        "{model}.{name}: option values must be unique and not empty"
                    ));
                }
                match option.id.as_deref() {
                    None => problems.push(format!(
                        "{model}.{name}: option `{}` has no `id`",
                        option.value
                    )),
                    Some(id) if !is_id(OPTION_PREFIX, id) => {
                        problems.push(format!(
                            "{model}.{name}: option id `{id}` is not like `opt_k3v9xq2m7a`"
                        ));
                    }
                    Some(id) => {
                        if !ids.insert(id) {
                            problems
                                .push(format!("{model}.{name}: option id `{id}` is used twice"));
                        }
                    }
                }
            }
        }
        _ if !field.options.is_empty() => {
            problems.push(format!("{model}.{name}: only select fields have `options`"));
        }
        _ => {}
    }
    let media = matches!(field.kind, FieldType::Image | FieldType::File);
    if field.multiple && !media {
        problems.push(format!(
            "{model}.{name}: only image and file fields can be `multiple`"
        ));
    }
    if media && (field.index.is_some() || field.default.is_some()) {
        problems.push(format!(
            "{model}.{name}: an image or file field cannot be indexed or have a `default`"
        ));
    }
    if field.hierarchy {
        if field.kind != FieldType::Link {
            problems.push(format!("{model}.{name}: only a link can be a `hierarchy`"));
        } else if field.target.as_deref() != Some(model) {
            problems.push(format!(
                "{model}.{name}: a `hierarchy` link must point at its own model (`{model}`)"
            ));
        }
        if field.required {
            problems.push(format!(
                "{model}.{name}: a `hierarchy` link cannot be required (the root has no parent)"
            ));
        }
    }
    if field.kind == FieldType::Child {
        if field.required || field.default.is_some() || field.index.is_some() || field.track {
            problems.push(format!("{model}.{name}: a child field has no column, so it cannot be required, indexed, tracked or have a default"));
        }
        match field.target.as_deref() {
            None => problems.push(format!(
                "{model}.{name}: a child field needs a `target` model"
            )),
            Some(target) if foreign_target(target).is_some() => {
                problems.push(format!("{model}.{name}: the rows of a child field are a model of this plugin, not `{target}`"));
            }
            Some(_) => {}
        }
        match field.inverse.as_deref() {
            Some(inverse) if is_name(inverse) => {}
            _ => problems.push(format!("{model}.{name}: a child field needs `inverse`, the link of the rows that points back")),
        }
        if field.order.as_deref().is_some_and(|order| !is_name(order)) {
            problems.push(format!(
                "{model}.{name}: `order` is the name of an int field of the rows"
            ));
        }
    } else if field.inverse.is_some() || field.order.is_some() {
        problems.push(format!(
            "{model}.{name}: only child fields have `inverse` and `order`"
        ));
    }
    if field.kind == FieldType::Many2many {
        if field.required || field.default.is_some() || field.index.is_some() || field.track {
            problems.push(format!("{model}.{name}: a many2many field has no column, so it cannot be required, indexed, tracked or have a default"));
        }
        if field.target.is_none() {
            problems.push(format!(
                "{model}.{name}: a many2many field needs a `target` model"
            ));
        }
    }
    match (field.kind, &field.target) {
        (FieldType::Link | FieldType::Many2many | FieldType::Child, None) if field.kind != FieldType::Link => {}
        (FieldType::Link, None) => problems.push(format!("{model}.{name}: a link field needs a `target` model")),
        (FieldType::Child, Some(target)) if !is_name(target) && foreign_target(target).is_none() => {
            problems.push(format!("{model}.{name}: `target` must be a model name"));
        }
        (FieldType::Child, Some(_)) => {}
        (FieldType::Link | FieldType::Many2many, Some(target)) if foreign_target(target).is_some() => match &field.target_id {
            None => problems.push(format!(
                "{model}.{name}: a link to `{target}` needs its `target_id`; run `aether --sync-models` (the other plugin must be loaded first)"
            )),
            Some(id) if !is_id(MODEL_PREFIX, id) => {
                problems.push(format!("{model}.{name}: `target_id` `{id}` is not like `mdl_k3v9xq2m7a`"));
            }
            Some(_) => {}
        },
        (FieldType::Link | FieldType::Many2many, Some(target)) if !is_name(target) => {
            problems.push(format!("{model}.{name}: `target` must be a model name, or `plugin.model` for another plugin's"));
        }
        (FieldType::Link | FieldType::Many2many, Some(_)) => {
            if field.target_id.is_some() {
                problems.push(format!("{model}.{name}: only a link to another plugin's model has a `target_id`"));
            }
        }
        (_, Some(_)) => problems.push(format!("{model}.{name}: only link fields have a `target`")),
        _ => {}
    }
    if field.max_length.is_some() && !matches!(field.kind, FieldType::String | FieldType::Text) {
        problems.push(format!(
            "{model}.{name}: `max_length` is only for string and text fields"
        ));
    }
    if field.scale.is_some() && field.kind != FieldType::Decimal {
        problems.push(format!(
            "{model}.{name}: `scale` is only for decimal fields"
        ));
    }
    if field
        .scale
        .is_some_and(|scale| scale > super::decimal::MAX_SCALE)
    {
        problems.push(format!(
            "{model}.{name}: `scale` is at most {}",
            super::decimal::MAX_SCALE
        ));
    }
    if field.max_length == Some(0) {
        problems.push(format!("{model}.{name}: `max_length` must be at least 1"));
    }
    if matches!(field.index, Some(IndexKind::Fulltext | IndexKind::FulltextPartial)) {
        if !matches!(field.kind, FieldType::String | FieldType::Text) {
            problems.push(format!(
                "{model}.{name}: a fulltext index needs a string or text field"
            ));
        }
    } else if field.index.is_some() && matches!(field.kind, FieldType::Json | FieldType::Text) {
        problems.push(format!(
            "{model}.{name}: json and text fields cannot be indexed"
        ));
    }
    if field.deprecated && field.required {
        problems.push(format!(
            "{model}.{name}: a hidden (deprecated) field cannot be required"
        ));
    }
    if let Some(default) = &field.default
        && let Err(reason) = super::runtime::check_value(field, default, None)
    {
        problems.push(format!(
            "{model}.{name}: the default is not valid: {reason}"
        ));
    }
}

/// Give every model, field and select option that has no id one. Returns how many were assigned.
pub fn sync_ids(model: &mut ModelDef) -> usize {
    let mut assigned = 0;
    if model.model_id.is_none() {
        model.model_id = Some(new_id(MODEL_PREFIX));
        assigned += 1;
    }
    for field in &mut model.fields {
        if field.id.is_none() {
            field.id = Some(new_id(FIELD_PREFIX));
            assigned += 1;
        }
        for option in &mut field.options {
            if option.id.is_none() {
                option.id = Some(new_id(OPTION_PREFIX));
                assigned += 1;
            }
        }
    }
    for index in &mut model.indexes {
        if index.id.is_none() {
            index.id = Some(new_id(INDEX_PREFIX));
            assigned += 1;
        }
    }
    assigned
}

/// What is wrong across a plugin's models together: names and ids used twice, links to a
/// model that is not there.
pub fn validate_set(models: &[ModelDef]) -> Result<(), ModelFileError> {
    let mut problems = Vec::new();
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for model in models {
        if !names.insert(model.name.as_str()) {
            problems.push(format!("two models are called `{}`", model.name));
        }
        if let Some(id) = &model.model_id
            && !ids.insert(id.as_str())
        {
            problems.push(format!("model id `{id}` is used by two models"));
        }
    }
    for model in models {
        for field in model.live_fields() {
            if let Some(target) = &field.target
                && foreign_target(target).is_none()
                && !names.contains(target.as_str())
            {
                problems.push(format!(
                    "{}.{}: links to `{target}`, which is not a model of this plugin",
                    model.name, field.name
                ));
            }
            if field.kind == FieldType::Child
                && let Some(target) = field.target.as_deref()
                && let Some(rows) = models.iter().find(|m| m.name == target)
            {
                let label = format!("{}.{}", model.name, field.name);
                match field
                    .inverse
                    .as_deref()
                    .and_then(|name| rows.live_fields().find(|f| f.name == name))
                {
                    Some(back)
                        if back.kind == FieldType::Link
                            && !back.hierarchy
                            && back.target.as_deref() == Some(model.name.as_str()) => {}
                    _ => problems.push(format!(
                        "{label}: `inverse` must be a link of `{target}` that points at `{}`",
                        model.name
                    )),
                }
                if let Some(order) = field.order.as_deref() {
                    match rows.live_fields().find(|f| f.name == order) {
                        Some(f)
                            if f.kind == FieldType::Int
                                && f.related.is_none()
                                && f.compute.is_none() => {}
                        _ => problems.push(format!(
                            "{label}: `order` must be a plain int field of `{target}`"
                        )),
                    }
                }
            }
            if let Some(compute) = field
                .compute
                .as_deref()
                .and_then(|c| super::compute::Expr::parse(c).ok())
            {
                for rollup in compute.rollups() {
                    let rows = model
                        .live_fields()
                        .find(|f| f.name == rollup.child)
                        .and_then(|f| f.target.as_deref())
                        .and_then(|target| models.iter().find(|m| m.name == target));
                    if let (Some(rows), Some(source)) = (rows, rollup.source.as_deref()) {
                        match rows.live_fields().find(|f| f.name == source) {
                            Some(f) if matches!(f.kind, FieldType::Int | FieldType::Decimal) => {}
                            _ => problems.push(format!(
                                "{}.{}: `compute` adds up `{}.{source}`, which is not a whole-number or decimal field",
                                model.name, field.name, rollup.child
                            )),
                        }
                    }
                }
            }
            if let Some((link, source)) = field.related.as_deref().and_then(|r| r.split_once('.'))
                && let Some(target) = model
                    .live_fields()
                    .find(|f| f.name == link)
                    .and_then(|f| f.target.as_deref())
                && let Some(other) = models.iter().find(|m| m.name == target)
            {
                match other.live_fields().find(|f| f.name == source) {
                    None => problems.push(format!("{}.{}: `related` names `{source}`, which `{target}` does not have", model.name, field.name)),
                    Some(src) if src.kind != field.kind || src.scale != field.scale => problems.push(format!(
                        "{}.{}: `related` copies `{target}.{source}`, so it must be the same type (and decimal scale)",
                        model.name, field.name
                    )),
                    Some(_) => {}
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(ModelFileError::InvalidSet(problems))
    }
}

/// Read and check every `models/*.json` of a package, in name order. Missing ids are an
/// error here: they are assigned by `aether --sync-models`, never silently.
pub fn read_models(package_dir: &Path) -> Result<Vec<(PathBuf, ModelDef)>, ModelFileError> {
    let directory = package_dir.join(MODEL_DIR);
    let entries = match std::fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(ModelFileError::Io {
                path: directory,
                source,
            });
        }
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut models = Vec::with_capacity(paths.len());
    for path in paths {
        let text = std::fs::read_to_string(&path).map_err(|source| ModelFileError::Io {
            path: path.clone(),
            source,
        })?;
        let model = parse_model(&text, &path)?;
        models.push((path, model));
    }
    validate_set(
        &models
            .iter()
            .map(|(_, model)| model.clone())
            .collect::<Vec<_>>(),
    )?;
    Ok(models)
}

/// The `model_id` of every model in a package's `models/*.json`, with the file it is in. Files that
/// do not parse are skipped: validation reports those.
pub fn model_ids_of(package_dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(package_dir.join(MODEL_DIR)) else {
        return Vec::new();
    };
    let mut found: Vec<(PathBuf, String)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
        .filter_map(|path| {
            let model: ModelDef = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
            Some((path, model.model_id?))
        })
        .collect();
    found.sort();
    found
}

/// What [`sync_package`] did to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Synced {
    pub path: PathBuf,
    pub model: String,
    /// Ids written into the file (0: it already had them all).
    pub assigned: usize,
}

/// Give every model, field and select option in a package's `models/*.json` that has no id one,
/// and write the file back. Ids are never changed once set. A hand-written model starts without
/// ids; this is how it gets them, so that renaming a field later cannot be mistaken for
/// deleting it and adding another.
pub fn sync_package(package_dir: &Path) -> Result<Vec<Synced>, ModelFileError> {
    sync_package_with(package_dir, &HashMap::new())
}

/// The other plugins' models (`plugin.model`) the package's links point at.
pub fn foreign_targets(package_dir: &Path) -> Result<BTreeSet<String>, ModelFileError> {
    let directory = package_dir.join(MODEL_DIR);
    let mut found = BTreeSet::new();
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Ok(found);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|source| ModelFileError::Io {
            path: path.clone(),
            source,
        })?;
        let model: ModelDef =
            serde_json::from_str(&text).map_err(|source| ModelFileError::Parse {
                path: path.clone(),
                source,
            })?;
        for field in &model.fields {
            if let Some(target) = field
                .target
                .as_deref()
                .filter(|target| foreign_target(target).is_some())
            {
                found.insert(target.to_string());
            }
        }
    }
    Ok(found)
}

/// [`sync_package`], also filling in the `target_id` of links to other plugins' models from `foreign`
/// (`plugin.model` to model id, from the catalog). A link whose model is not in `foreign` is left as
/// it is and reported by validation.
pub fn sync_package_with(
    package_dir: &Path,
    foreign: &HashMap<String, String>,
) -> Result<Vec<Synced>, ModelFileError> {
    let directory = package_dir.join(MODEL_DIR);
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&directory)
        .map_err(|source| ModelFileError::Io {
            path: directory.clone(),
            source,
        })?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut synced = Vec::new();
    let mut models = Vec::new();
    for path in paths {
        let text = std::fs::read_to_string(&path).map_err(|source| ModelFileError::Io {
            path: path.clone(),
            source,
        })?;
        let mut model: ModelDef =
            serde_json::from_str(&text).map_err(|source| ModelFileError::Parse {
                path: path.clone(),
                source,
            })?;
        let mut assigned = sync_ids(&mut model);
        for field in &mut model.fields {
            if field.target_id.is_none()
                && let Some(id) = field.target.as_ref().and_then(|target| foreign.get(target))
            {
                field.target_id = Some(id.clone());
                assigned += 1;
            }
        }
        if assigned > 0 {
            let mut written =
                serde_json::to_string_pretty(&model).map_err(|source| ModelFileError::Parse {
                    path: path.clone(),
                    source,
                })?;
            written.push('\n');
            std::fs::write(&path, written).map_err(|source| ModelFileError::Io {
                path: path.clone(),
                source,
            })?;
        }
        synced.push(Synced {
            path: path.clone(),
            model: model.name.clone(),
            assigned,
        });
        models.push((path, model));
    }
    // Whatever is still wrong (a bad name, a link to nothing) is reported now, not at load time.
    for (path, model) in &models {
        let problems = model.problems();
        if !problems.is_empty() {
            return Err(ModelFileError::Invalid {
                path: path.clone(),
                problems,
            });
        }
    }
    validate_set(
        &models
            .iter()
            .map(|(_, model)| model.clone())
            .collect::<Vec<_>>(),
    )?;
    Ok(synced)
}

/// Parse one model file's text and check it (including that its ids are assigned).
pub fn parse_model(text: &str, path: &Path) -> Result<ModelDef, ModelFileError> {
    let model: ModelDef = serde_json::from_str(text).map_err(|source| ModelFileError::Parse {
        path: path.to_path_buf(),
        source,
    })?;
    if path.file_stem().and_then(|s| s.to_str()) != Some(model.name.as_str()) {
        return Err(ModelFileError::WrongFileName {
            path: path.to_path_buf(),
            name: model.name,
        });
    }
    let problems = model.problems();
    if problems.is_empty() {
        Ok(model)
    } else {
        Err(ModelFileError::Invalid {
            path: path.to_path_buf(),
            problems,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_title_template_names_its_fields_and_fills_in() {
        assert_eq!(
            template_fields("{first_name} {last_name} ({code})"),
            vec!["first_name", "last_name", "code"]
        );
        let title = fill_template("{first} {middle} {last}", |name| match name {
            "first" => Some("Ada".into()),
            "last" => Some("Lovelace".into()),
            _ => None,
        });
        assert_eq!(title, "Ada Lovelace");
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn an_import_hook_adds_its_columns_and_decides_what_is_required() {
        let model: ModelDef = serde_json::from_value(json!({
            "name": "employee",
            "fields": [
                { "id": "fld_a", "name": "party", "type": "link", "target": "party", "required": true },
                { "id": "fld_b", "name": "work_email", "type": "string" }
            ],
            "import": {
                "function": "import_employee",
                "undo": "undo_import_employee",
                "fills": ["party"],
                "fields": [
                    { "name": "first_name", "type": "string", "required": true },
                    { "name": "work_email", "type": "string", "required": true }
                ]
            }
        }))
        .expect("a model with an import hook parses");
        let mapped = model.for_import();
        let names: Vec<_> = mapped.fields.iter().map(|f| (f.name.as_str(), f.required)).collect();
        // The plugin fills `party` itself; a hook column cannot replace a field of the model.
        assert_eq!(names, vec![("party", false), ("work_email", false), ("first_name", true)]);
        let unfilled: ModelDef = serde_json::from_value(json!({ "name": "n", "fields": [{ "id": "fld_c", "name": "t", "type": "string", "required": true }], "import": { "function": "f" } })).unwrap();
        assert!(unfilled.for_import().fields[0].required, "what the hook does not fill stays required");
        let plain: ModelDef = serde_json::from_value(json!({ "name": "n", "fields": [{ "id": "fld_c", "name": "t", "type": "string", "required": true }], "import": {} })).unwrap();
        assert!(plain.import.as_ref().is_some_and(|h| h.function.is_none()), "`{{}}` is a plain import");
        assert!(plain.for_import().fields[0].required, "without a hook nothing changes");
        let wrong = serde_json::from_value::<ModelDef>(json!({ "name": "n", "fields": [], "import": { "function": "f", "fn": "g" } }));
        assert!(wrong.is_err(), "a misspelt hook key is refused");
    }

    fn extender(extra: Value) -> ModelDef {
        let mut whole = json!({
            "name": "note_extra",
            "extends": "notes.note",
            "fields": [{ "name": "priority", "type": "int", "default": 0 }]
        });
        if let Value::Object(map) = extra {
            whole.as_object_mut().unwrap().extend(map);
        }
        let mut model: ModelDef = serde_json::from_value(whole).unwrap();
        sync_ids(&mut model);
        model
    }

    #[test]
    fn extends_and_inherits_exclude_each_other() {
        let both = extender(json!({ "inherits": "notes.note" }));
        let problems = both.problems().join("; ");
        assert!(problems.contains("`extends` and `inherits`"), "{problems}");
        assert!(extender(json!({})).problems().is_empty(), "{:?}", extender(json!({})).problems());
        let extensible_extender = extender(json!({ "extensible": true }));
        let problems = extensible_extender.problems().join("; ");
        assert!(problems.contains("`extensible`"), "{problems}");
    }

    #[test]
    fn an_extender_field_cannot_be_required_without_a_default() {
        let model = extender(json!({ "fields": [{ "name": "owner_code", "type": "string", "required": true }] }));
        let problems = model.problems().join("; ");
        assert!(problems.contains("owner_code") && problems.contains("default"), "{problems}");
        let fine = extender(json!({ "fields": [{ "name": "owner_code", "type": "string", "required": true, "default": "x" }] }));
        assert!(fine.problems().is_empty(), "{:?}", fine.problems());
    }

    #[test]
    fn an_extender_cannot_carry_checks_or_child_fields() {
        let checked = extender(json!({ "checks": [{ "require": { "priority": { "gte": 0 } }, "message": "no" }] }));
        let problems = checked.problems().join("; ");
        assert!(problems.contains("`checks`"), "{problems}");
        let child = extender(json!({ "fields": [{ "name": "lines", "type": "child", "target": "line" }] }));
        let problems = child.problems().join("; ");
        assert!(problems.contains("lines") && problems.contains("extender"), "{problems}");
    }

    pub fn note() -> ModelDef {
        let mut model: ModelDef = serde_json::from_value(json!({
            "name": "note",
            "label": "Note",
            "title_field": "title",
            "fields": [
                { "name": "title", "type": "string", "required": true, "max_length": 200, "index": "plain" },
                { "name": "body", "type": "text" },
                { "name": "status", "type": "select", "default": "draft",
                  "options": [{ "value": "draft" }, { "value": "shared" }] },
                { "name": "parent", "type": "link", "target": "note" }
            ],
            "view": { "list": ["title", "status"], "sort": [{ "field": "title" }] }
        }))
        .unwrap();
        sync_ids(&mut model);
        model
    }

    #[test]
    fn ids_look_right_and_are_assigned_once() {
        let mut model = note();
        assert!(is_id(MODEL_PREFIX, model.model_id.as_deref().unwrap()));
        assert!(
            model
                .fields
                .iter()
                .all(|f| is_id(FIELD_PREFIX, f.id.as_deref().unwrap()))
        );
        assert!(
            model.fields[2]
                .options
                .iter()
                .all(|o| is_id(OPTION_PREFIX, o.id.as_deref().unwrap()))
        );
        assert_eq!(sync_ids(&mut model), 0, "nothing left to assign");
        assert!(model.problems().is_empty(), "{:?}", model.problems());
    }

    #[test]
    fn a_model_without_ids_is_refused_until_they_are_assigned() {
        let mut model = note();
        model.fields[0].id = None;
        model.model_id = None;
        let problems = model.problems().join("; ");
        assert!(
            problems.contains("no `model_id`") && problems.contains("note.title has no `id`"),
            "{problems}"
        );
        sync_ids(&mut model);
        assert!(model.problems().is_empty());
    }

    #[test]
    fn rules_are_enforced() {
        let mut model = note();
        model.fields[0].name = "Title".into();
        model.fields[1].name = "id".into();
        model.fields[2].options.clear();
        model.fields[3].target = None;
        let problems = model.problems().join("; ");
        for expected in [
            "note.Title",
            "not `id`",
            "needs `options`",
            "needs a `target`",
        ] {
            assert!(problems.contains(expected), "{expected} in {problems}");
        }

        let mut duplicate = note();
        duplicate.fields[1].name = "title".into();
        let second_id = duplicate.fields[0].id.clone();
        duplicate.fields[1].id = second_id;
        let problems = duplicate.problems().join("; ");
        assert!(
            problems.contains("two fields are called `title`")
                && problems.contains("used by another field"),
            "{problems}"
        );

        let mut bad_default = note();
        bad_default.fields[2].default = Some(json!("archived"));
        assert!(
            bad_default
                .problems()
                .join(";")
                .contains("default is not valid")
        );
        let mut bad_view = note();
        bad_view.view.as_mut().unwrap().list.push("nope".into());
        assert!(bad_view.problems().join(";").contains("`nope`"));
    }

    #[test]
    fn a_set_checks_names_ids_and_links() {
        let one = note();
        let mut two = note();
        two.name = "other".into();
        two.model_id = one.model_id.clone();
        assert!(
            validate_set(&[one.clone(), two.clone()]).is_err(),
            "the same model_id twice"
        );
        two.model_id = Some(new_id(MODEL_PREFIX));
        two.fields[3].target = Some("ghost".into());
        let error = validate_set(&[one, two]).unwrap_err().to_string();
        assert!(error.contains("`ghost`"), "{error}");
    }

    #[test]
    fn files_are_read_checked_and_named_after_their_model() {
        let directory = tempfile::tempdir().unwrap();
        let models = directory.path().join(MODEL_DIR);
        std::fs::create_dir_all(&models).unwrap();
        let model = note();
        std::fs::write(
            models.join("note.json"),
            serde_json::to_string_pretty(&model).unwrap(),
        )
        .unwrap();
        let read = read_models(directory.path()).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].1, model);

        std::fs::write(
            models.join("wrong.json"),
            serde_json::to_string(&model).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            read_models(directory.path()),
            Err(ModelFileError::WrongFileName { .. })
        ));
        std::fs::remove_file(models.join("wrong.json")).unwrap();
        // No models folder at all is fine: a plugin may have no data.
        let empty = tempfile::tempdir().unwrap();
        assert!(read_models(empty.path()).unwrap().is_empty());
    }

    #[test]
    fn chatter_is_off_unless_the_model_asks_and_its_rules_are_checked() {
        let mut model = note();
        assert!(model.chatter_on().is_none(), "off by default");
        model.chatter = Some(ChatterDef::default());
        assert!(
            model.chatter_on().is_none(),
            "present but not enabled is still off"
        );
        model.chatter = Some(ChatterDef {
            enabled: true,
            ..ChatterDef::default()
        });
        assert!(model.chatter_on().is_some());
        assert!(model.problems().is_empty(), "{:?}", model.problems());

        // Tracking needs chatter; visitors need it too; json cannot be tracked.
        let mut tracked = note();
        tracked.fields[0].track = true;
        assert!(
            tracked.problems().join(";").contains("track"),
            "chatter is off"
        );
        tracked.chatter = Some(ChatterDef {
            enabled: true,
            ..ChatterDef::default()
        });
        assert!(tracked.problems().is_empty());
        tracked.chatter = Some(ChatterDef {
            enabled: true,
            track_changes: false,
            ..ChatterDef::default()
        });
        assert!(!tracked.problems().is_empty(), "track_changes is off");

        let mut visitors = note();
        visitors.chatter = Some(ChatterDef {
            visitors: VisitorChatter::Read,
            ..ChatterDef::default()
        });
        assert!(
            visitors.problems().join(";").contains("visitors"),
            "not enabled"
        );
        visitors.chatter = Some(ChatterDef {
            enabled: true,
            messages: false,
            visitors: VisitorChatter::ReadWrite,
            ..ChatterDef::default()
        });
        assert!(!visitors.problems().is_empty(), "visitors post messages");

        let mut json_field = note();
        json_field.fields.push(
            serde_json::from_value(
                json!({ "id": "fld_jjjjjjjjjj", "name": "extra", "type": "json", "track": true }),
            )
            .unwrap(),
        );
        json_field.chatter = Some(ChatterDef {
            enabled: true,
            ..ChatterDef::default()
        });
        assert!(
            json_field
                .problems()
                .join(";")
                .contains("json fields cannot be tracked")
        );
    }

    #[test]
    fn syncing_assigns_ids_once_writes_them_back_and_never_changes_them() {
        let directory = tempfile::tempdir().unwrap();
        let models = directory.path().join(MODEL_DIR);
        std::fs::create_dir_all(&models).unwrap();
        std::fs::write(
            models.join("note.json"),
            r#"{ "name": "note", "fields": [{ "name": "title", "type": "string" }] }"#,
        )
        .unwrap();

        let first = sync_package(directory.path()).unwrap();
        assert_eq!(first[0].assigned, 2, "the model and its field");
        let text = std::fs::read_to_string(models.join("note.json")).unwrap();
        let written: ModelDef = serde_json::from_str(&text).unwrap();
        assert!(written.problems().is_empty());

        // Run again, and after renaming the field by hand: the ids stay.
        assert_eq!(sync_package(directory.path()).unwrap()[0].assigned, 0);
        let renamed = text.replace("\"title\"", "\"heading\"");
        std::fs::write(models.join("note.json"), renamed).unwrap();
        sync_package(directory.path()).unwrap();
        let after: ModelDef =
            serde_json::from_str(&std::fs::read_to_string(models.join("note.json")).unwrap())
                .unwrap();
        assert_eq!(after.fields[0].name, "heading");
        assert_eq!(
            after.fields[0].id, written.fields[0].id,
            "a rename keeps the column"
        );
        assert_eq!(after.model_id, written.model_id);
    }

    #[test]
    fn syncing_reports_what_else_is_wrong() {
        let directory = tempfile::tempdir().unwrap();
        let models = directory.path().join(MODEL_DIR);
        std::fs::create_dir_all(&models).unwrap();
        std::fs::write(
            models.join("note.json"),
            r#"{ "name": "note", "fields": [{ "name": "Bad Name", "type": "string" }] }"#,
        )
        .unwrap();
        assert!(matches!(
            sync_package(directory.path()),
            Err(ModelFileError::Invalid { .. })
        ));
    }

    #[test]
    fn unknown_keys_in_a_model_file_are_an_error() {
        let result: Result<ModelDef, _> = serde_json::from_value(json!({
            "name": "x", "fields": [], "colour": "red"
        }));
        assert!(result.is_err(), "typos must not be silently ignored");
    }

    // ---- links to another plugin's model

    fn invoice_with_foreign_link(target_id: Option<&str>) -> ModelDef {
        let mut model: ModelDef = serde_json::from_value(serde_json::json!({
            "name": "invoice",
            "fields": [{ "name": "currency", "type": "link", "target": "currency.currency" }]
        }))
        .unwrap_or_else(|error| panic!("{error}"));
        sync_ids(&mut model);
        model.fields[0].target_id = target_id.map(str::to_string);
        model
    }

    #[test]
    fn a_link_to_another_plugins_model_needs_its_id() {
        let problems = invoice_with_foreign_link(None).problems();
        assert!(
            problems
                .iter()
                .any(|p| p.contains("needs its `target_id`") && p.contains("--sync-models")),
            "{problems:?}"
        );
        let problems = invoice_with_foreign_link(Some("not an id")).problems();
        assert!(
            problems.iter().any(|p| p.contains("is not like")),
            "{problems:?}"
        );
        assert!(
            invoice_with_foreign_link(Some("mdl_k3v9xq2m7a"))
                .problems()
                .is_empty()
        );
        // A set does not look for `currency.currency` among its own models.
        let model = invoice_with_foreign_link(Some("mdl_k3v9xq2m7a"));
        assert!(validate_set(&[model]).is_ok());
    }

    #[test]
    fn only_a_foreign_link_has_a_target_id_and_a_bad_target_is_refused() {
        let mut own: ModelDef = serde_json::from_value(serde_json::json!({
            "name": "note", "fields": [{ "name": "parent", "type": "link", "target": "note", "target_id": "mdl_k3v9xq2m7a" }]
        }))
        .unwrap_or_else(|error| panic!("{error}"));
        sync_ids(&mut own);
        assert!(
            own.problems()
                .iter()
                .any(|p| p.contains("only a link to another plugin's model has a `target_id`"))
        );
        for target in [
            "Currency.currency",
            "a.b.c",
            "currency.",
            ".currency",
            "cur-rency.x",
        ] {
            let mut model = invoice_with_foreign_link(Some("mdl_k3v9xq2m7a"));
            model.fields[0].target = Some(target.to_string());
            assert!(!model.problems().is_empty(), "{target}");
        }
    }

    #[test]
    fn syncing_fills_a_foreign_links_id_from_what_the_catalog_knows()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir_all(dir.path().join(MODEL_DIR))?;
        let file = dir.path().join(MODEL_DIR).join("invoice.json");
        std::fs::write(
            &file,
            serde_json::json!({ "name": "invoice", "fields": [
                { "name": "currency", "type": "link", "target": "currency.currency" },
                { "name": "owner", "type": "link", "target": "party.party" }
            ] })
            .to_string(),
        )?;
        let wanted = foreign_targets(dir.path())?;
        assert_eq!(
            wanted.into_iter().collect::<Vec<_>>(),
            ["currency.currency", "party.party"]
        );

        // Only one is known: the other is reported, not guessed.
        let known: HashMap<String, String> = [(
            "currency.currency".to_string(),
            "mdl_k3v9xq2m7a".to_string(),
        )]
        .into();
        let refused = sync_package_with(dir.path(), &known)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(
            refused.contains("party.party") && refused.contains("--sync-models"),
            "{refused}"
        );
        let written: ModelDef = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
        assert_eq!(
            written.fields[0].target_id.as_deref(),
            Some("mdl_k3v9xq2m7a")
        );

        let all: HashMap<String, String> = [
            (
                "currency.currency".to_string(),
                "mdl_k3v9xq2m7a".to_string(),
            ),
            ("party.party".to_string(), "mdl_p4rty0000a".to_string()),
        ]
        .into();
        sync_package_with(dir.path(), &all)?;
        let written: ModelDef = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
        // The id that was already there is never changed.
        assert_eq!(
            written.fields[0].target_id.as_deref(),
            Some("mdl_k3v9xq2m7a")
        );
        assert_eq!(
            written.fields[1].target_id.as_deref(),
            Some("mdl_p4rty0000a")
        );
        Ok(())
    }

    #[test]
    fn multi_field_indexes_are_checked() {
        let mut model: ModelDef = serde_json::from_value(serde_json::json!({
            "name": "pos", "fields": [
                { "name": "a", "type": "string" }, { "name": "b", "type": "int" },
                { "name": "t", "type": "text" }, { "name": "j", "type": "json" }
            ],
            "indexes": [ { "fields": ["a", "b"], "unique": true } ]
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(model.problems().iter().any(|p| p.contains("no `id`")));
        sync_ids(&mut model);
        assert!(model.problems().is_empty(), "{:?}", model.problems());
        model.indexes[0].fields = vec!["a".into()];
        assert!(model.problems().iter().any(|p| p.contains("2 to 8")));
        model.indexes[0].fields = vec!["a".into(), "a".into()];
        assert!(model.problems().iter().any(|p| p.contains("twice")));
        model.indexes[0].fields = vec!["a".into(), "zzz".into()];
        assert!(model.problems().iter().any(|p| p.contains("not a field")));
        model.indexes[0].fields = vec!["a".into(), "t".into()];
        assert!(
            model
                .problems()
                .iter()
                .any(|p| p.contains("cannot be indexed"))
        );
    }

    #[test]
    fn list_layouts_and_cards_are_checked() {
        let mut model: ModelDef = serde_json::from_value(serde_json::json!({
            "name": "product", "title_field": "name", "fields": [
                { "name": "name", "type": "string" }, { "name": "photo", "type": "image" },
                { "name": "status", "type": "select", "options": [{ "value": "on" }] },
                { "name": "price", "type": "decimal" }
            ],
            "view": { "list": ["name"], "layout": "grid", "layouts": ["table", "grid", "gallery"],
                      "card": { "image": "photo", "badge": "status", "fields": ["price"] } }
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        sync_ids(&mut model);
        assert!(model.problems().is_empty(), "{:?}", model.problems());
        let problems = |model: &ModelDef| model.problems().join("\n");
        let mut bad = model.clone();
        bad.view.as_mut().unwrap().card = None;
        assert!(problems(&bad).contains("no `card`"), "{}", problems(&bad));
        let mut bad = model.clone();
        bad.view.as_mut().unwrap().layout = Some(ListLayout::Rows);
        assert!(problems(&bad).contains("not one of its `layouts`"));
        let mut bad = model.clone();
        bad.view.as_mut().unwrap().layouts.push(ListLayout::Grid);
        assert!(problems(&bad).contains("twice"));
        let mut bad = model.clone();
        bad.view.as_mut().unwrap().card.as_mut().unwrap().image = Some("price".into());
        assert!(problems(&bad).contains("must be of type image or file"));
        let mut bad = model.clone();
        bad.view.as_mut().unwrap().card.as_mut().unwrap().badge = Some("name".into());
        assert!(problems(&bad).contains("must be of type select or bool"));
        let mut bad = model.clone();
        bad.view.as_mut().unwrap().card.as_mut().unwrap().subtitle = Some("zzz".into());
        assert!(problems(&bad).contains("not a field"));
        let mut bad = model.clone();
        bad.view.as_mut().unwrap().card.as_mut().unwrap().fields = vec!["price".into(); 5];
        assert!(problems(&bad).contains("at most 4"));
        let mut bad = model;
        let view = bad.view.as_mut().unwrap();
        (view.layout, view.layouts) = (None, vec![]);
        assert!(problems(&bad).contains("no `layout` or `layouts`"));
    }

    #[test]
    fn image_and_file_fields_are_checked() {
        let mut model = note();
        for extra in [
            json!({ "name": "photo", "type": "image" }),
            json!({ "name": "scans", "type": "file", "multiple": true }),
        ] {
            model.fields.push(serde_json::from_value(extra).unwrap());
        }
        sync_ids(&mut model);
        assert!(model.problems().is_empty(), "{:?}", model.problems());
        assert_eq!(model.fields[4].kind, FieldType::Image);
        assert!(model.fields[5].multiple);

        // `multiple` is for files only; a file is not indexed and has no default.
        let mut bad = note();
        bad.fields[0].multiple = true;
        assert!(bad.problems().join(";").contains("multiple"));
        let mut indexed = note();
        indexed.fields.push(
            serde_json::from_value(json!({ "name": "doc", "type": "file", "index": "plain" }))
                .unwrap(),
        );
        sync_ids(&mut indexed);
        assert!(indexed.problems().join(";").contains("indexed"));
    }

    #[test]
    fn decimal_scale_is_checked() {
        let mut model: ModelDef = serde_json::from_value(serde_json::json!({
            "name": "pay", "fields": [ { "name": "a", "type": "decimal", "scale": 12 }, { "name": "b", "type": "int", "scale": 2 } ]
        })).unwrap_or_else(|e| panic!("{e}"));
        sync_ids(&mut model);
        let problems = model.problems();
        assert!(
            problems.iter().any(|p| p.contains("at most")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("only for decimal")),
            "{problems:?}"
        );
    }
}

/// A bound as a comparable number: a whole number, a float, or a decimal's scaled whole number
/// (as a float, enough to compare two bounds).
fn number_of(kind: FieldType, bound: &Value, scale: u32) -> Result<f64, String> {
    match kind {
        FieldType::Int => bound
            .as_i64()
            .map(|n| n as f64)
            .ok_or_else(|| "must be a whole number".to_string()),
        FieldType::Float => bound
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| "must be a number".to_string()),
        _ => super::decimal::to_scaled(bound, scale).map(|n| n as f64),
    }
}
