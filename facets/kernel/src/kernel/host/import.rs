//! `import::*` and `export::run`: records in from a spreadsheet file, and out to one (see
//! `docs/architecture/import_export.md`).
//!
//! An import is a job. `import::start` checks what can be checked at once (the model, the file, the
//! mapping) and queues it; the kernel then reads the file and applies its rows **as the person who
//! started it**, through the calling plugin, so the model's checks and that person's record and field
//! rules apply to every row. `mode` is `dry_run` (the default: every write is checked for real and taken
//! back, and the report says what a real run would do) or `run`. The file is an uploaded media file
//! (`media_key`) or a file in the plugin's own storage (`storage_key`).
//!
//! | Command | Does |
//! |---|---|
//! | `import::start { model, media_key \| storage_key, mode?, mapping?, sheet?, stop_on_error?, force?, on_done?, ref? }` | queue an import; answers `{ job }` |
//! | `import::status { job }` | the job: state, counts, the mapping used, what was guessed |
//! | `import::result { job, offset?, limit?, only_errors? }` | what became of each row |
//! | `import::undo { job }` | take back a finished real import |
//! | `import::templates { model }` | a CSV header row for the model, and its fields |
//! | `import::guess { model, headers }` | the mapping the kernel would guess |
//! | `export::run { model, filter?, fields?, format?, include_id?, notation?, locale?, template?, title?, preview?, on_done?, ref? }` | write the records to an xlsx, csv, csv.gz, json or pdf file in the plugin's storage (in the background past `export.sync_max_rows`), or preview them |
//! | `export::status { job }` | an export: state, rows, the file and its download link |

use std::collections::HashMap;

use aether_report::data_export::{
    Choice, DEFAULT_CSV_MAX_ROWS, DEFAULT_MAX_MB, DEFAULT_MAX_ROWS, DEFAULT_SYNC_MAX_ROWS, DEFAULT_XLSX_MAX_ROWS, DataFormat, RowWriter, Tiers, choose_format,
};
use aether_storage::{MediaKey, StorageError};
use bytes::Bytes;
use serde::Deserialize;
use serde_json::{Map, Value as JsonValue, json};

use super::context::PluginHostContext;
use super::db::{parse_req, require_model};
use super::error::HostError;
use crate::data_model::{FieldDef, FieldType};
use crate::import::job;
use crate::import::mapping::{Mapping, Notation, guess, importable};

const MAX_RESULT_ROWS: u32 = 500;
const EXPORT_PAGE: u32 = super::db::MAX_ROWS_PER_FIND;
const PREVIEW_ROWS: u32 = 50;

fn fail(message: impl Into<String>) -> HostError {
    HostError::Message(message.into())
}

/// A file the plugin names: `(kind, key)` and the key as the media backend knows it.
fn source(ctx: &PluginHostContext, media_key: Option<&str>, storage_key: Option<&str>) -> Result<((String, String), MediaKey), HostError> {
    match (media_key, storage_key) {
        (Some(key), None) => {
            let full = MediaKey::parse(key).map_err(|e| HostError::InvalidPayload(e.to_string()))?;
            Ok((("media".into(), key.to_string()), full))
        }
        (None, Some(key)) => {
            let full = super::storage::plugin_key(ctx, key)?;
            Ok((("storage".into(), key.to_string()), full))
        }
        _ => Err(HostError::InvalidPayload("name the file with `media_key` or `storage_key`, one of them".into())),
    }
}

async fn core_of(ctx: &PluginHostContext) -> Option<crate::databases::Db> {
    ctx.services.as_ref().and_then(|services| services.core.clone())
}

#[derive(Deserialize)]
struct StartRequest {
    model: String,
    #[serde(default)]
    media_key: Option<String>,
    #[serde(default)]
    storage_key: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    mapping: Option<JsonValue>,
    #[serde(default)]
    sheet: Option<String>,
    #[serde(default)]
    stop_on_error: bool,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    on_done: Option<String>,
    #[serde(default, rename = "ref")]
    reference: Option<String>,
}

/// `import::start`.
pub async fn import_start(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("import::run")?;
    let req: StartRequest = parse_req(payload)?;
    require_model(ctx, &req.model, true)?;
    let dry_run = match req.mode.as_deref() {
        None | Some("dry_run") => true,
        Some("run") => false,
        Some(other) => return Err(HostError::InvalidPayload(format!("`mode` is dry_run or run, not `{other}`"))),
    };
    // The import is done as a person; a visitor or the kernel itself cannot start one.
    let user = match (&ctx.audit.actor, ctx.audit.actor.id()) {
        (crate::access::audit::Actor::User(_), Some(id)) => id.to_string(),
        _ => return Err(HostError::Denied("only a signed-in person can start an import".into())),
    };
    if let Some(given) = &req.mapping {
        serde_json::from_value::<Mapping>(given.clone()).map_err(|e| HostError::InvalidPayload(format!("mapping: {e}")))?;
    }
    let (kind_key, full) = source(ctx, req.media_key.as_deref(), req.storage_key.as_deref())?;
    let services = ctx.services()?;
    let core = core_of(ctx).await;
    let cfg = job::settings(&ctx.db, core.as_ref()).await;
    match services.media.head(&full).await {
        Ok(object) if object.size > cfg.max_bytes => {
            return Err(fail(format!("files over {} MB are not imported", cfg.max_bytes / (1024 * 1024))));
        }
        Ok(_) => {}
        Err(StorageError::NotFound(_)) => return Err(fail("that file does not exist")),
        Err(error) => {
            log::error!("import: storage in `{}`: {error}", ctx.database);
            return Err(fail("storage is unavailable"));
        }
    }
    if !dry_run {
        let values = super::settings_read::effective_settings(ctx, &["import.dry_run_required"]).await;
        if values.get("import.dry_run_required") == Some(&JsonValue::Bool(true)) && !req.force {
            let mut response = ctx
                .db
                .query(
                    "SELECT errors FROM import_jobs WHERE plugin = $plugin AND model = $model AND user = $user AND mode = 'dry_run' \
                     AND status = 'done' AND source_key = $key AND created_at > time::now() - 1d ORDER BY created_at DESC LIMIT 1;",
                )
                .bind(("plugin", ctx.plugin_name.clone()))
                .bind(("model", req.model.clone()))
                .bind(("user", user.clone()))
                .bind(("key", kind_key.1.clone()))
                .await?
                .check()?;
            let tried: Vec<JsonValue> = response.take(0)?;
            if tried.first().and_then(|r| r["errors"].as_i64()) != Some(0) {
                return Err(fail("this organization requires a clean dry run of this file in the last day before a real import"));
            }
        }
    }
    let callback = req.on_done.as_ref().map(|function| json!({ "plugin": ctx.plugin_name, "function": function, "ref": req.reference }));
    let ulid = job::create(
        &ctx.db,
        job::Request {
            plugin: ctx.plugin_name.clone(),
            model: req.model.clone(),
            user,
            dry_run,
            source: kind_key,
            sheet: req.sheet,
            mapping: req.mapping,
            stop_on_error: req.stop_on_error,
            force: req.force,
            callback,
        },
    )
    .await?;
    if let Some(scheduler) = ctx.services.as_ref().and_then(|s| s.scheduler.clone()) {
        scheduler.wake(&ctx.database);
    }
    Ok(json!({ "ok": true, "data": { "job": ulid, "status": "queued", "mode": if dry_run { "dry_run" } else { "run" } } }))
}

#[derive(Deserialize)]
struct JobRequest {
    job: String,
}

/// The job, if this plugin started it for the person asking: an import is one person's act and report,
/// and what it says about rows can include data that others may not see.
async fn own_job(ctx: &PluginHostContext, ulid: &str) -> Result<JsonValue, HostError> {
    match job::find(&ctx.db, ulid).await? {
        Some(row) if row["plugin"].as_str() == Some(ctx.plugin_name.as_str()) && row["user"].as_str() == ctx.audit.actor.id() => Ok(row),
        _ => Err(fail("no such import")),
    }
}

fn summary(row: &JsonValue) -> JsonValue {
    let mut out = row.clone();
    if let Some(map) = out.as_object_mut() {
        map.remove("id");
        map.remove("callback");
        map.remove("force");
    }
    out
}

/// `import::status`.
pub async fn import_status(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("import::run")?;
    let req: JobRequest = parse_req(payload)?;
    Ok(json!({ "ok": true, "data": summary(&own_job(ctx, &req.job).await?) }))
}

#[derive(Deserialize)]
struct ResultRequest {
    job: String,
    #[serde(default)]
    offset: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    only_errors: bool,
}

/// `import::result`.
pub async fn import_result(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("import::run")?;
    let req: ResultRequest = parse_req(payload)?;
    let row = own_job(ctx, &req.job).await?;
    let limit = req.limit.unwrap_or(100).clamp(1, MAX_RESULT_ROWS);
    let offset = req.offset.unwrap_or(0);
    let filter = if req.only_errors { " AND action = 'error'" } else { "" };
    let mut response = ctx
        .db
        .query(format!(
            "SELECT row, action, record_id, message, problems, before, after, undo FROM import_rows \
             WHERE job = $job{filter} ORDER BY row LIMIT $limit START $offset;"
        ))
        .bind(("job", req.job.clone()))
        .bind(("limit", limit))
        .bind(("offset", offset))
        .await?
        .check()?;
    let rows: Vec<JsonValue> = response.take(0)?;
    let next = (rows.len() == limit as usize).then_some(offset + limit);
    Ok(json!({ "ok": true, "data": { "job": summary(&row), "rows": rows, "next_offset": next } }))
}

/// `import::undo`.
pub async fn import_undo(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("import::run")?;
    let req: JobRequest = parse_req(payload)?;
    let row = own_job(ctx, &req.job).await?;
    if ctx.audit.actor.id() != row["user"].as_str() {
        return Err(HostError::Denied("only the person who ran the import can undo it".into()));
    }
    if row["mode"].as_str() != Some("run") {
        return Err(fail("a dry run changed nothing, so there is nothing to undo"));
    }
    if row["status"].as_str() != Some("done") {
        return Err(fail("only a finished import can be undone"));
    }
    if !row["undo"].is_null() {
        return Err(fail("this import was already undone"));
    }
    if row["created"].as_i64().unwrap_or(0) + row["updated"].as_i64().unwrap_or(0) == 0 {
        return Err(fail("the import changed nothing, so there is nothing to undo"));
    }
    ctx.db
        .query("UPDATE import_jobs SET status = 'undoing', undo = { status: 'running' } WHERE ulid = $ulid;")
        .bind(("ulid", req.job.clone()))
        .await?
        .check()?;
    job::enqueue(&ctx.db, &req.job, "undo", 0).await?;
    if let Some(scheduler) = ctx.services.as_ref().and_then(|s| s.scheduler.clone()) {
        scheduler.wake(&ctx.database);
    }
    Ok(json!({ "ok": true, "data": { "job": req.job, "status": "undoing" } }))
}

fn model_def_fields(ctx: &PluginHostContext, model: &str) -> Result<Vec<FieldDef>, HostError> {
    let grant = require_model(ctx, model, false)?;
    let schema = grant
        .schema
        .as_deref()
        .ok_or_else(|| HostError::InvalidPayload(format!("`{model}` has no model definition")))?;
    Ok(crate::data_model::definition::import_fields(schema.fields(), schema.import.as_ref()))
}

/// `import::templates`.
pub async fn import_templates(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("import::run")?;
    let req: ModelRequest = parse_req(payload)?;
    let fields: Vec<_> = model_def_fields(ctx, &req.model)?.into_iter().filter(importable).collect();
    let header: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
    let described: Vec<JsonValue> = fields
        .iter()
        .map(|f| {
            json!({
                "name": f.name,
                "label": f.label,
                "type": serde_json::to_value(f.kind).unwrap_or(JsonValue::Null),
                "required": f.required && f.default.is_none(),
                "choices": f.options.iter().map(|o| o.value.clone()).collect::<Vec<_>>(),
                // For a link: the model it points at and what its records are called, the field
                // a mapping's `link_by` usually names (a file holds names, not record ids).
                "target": f.target,
                "title_field": f.target.as_deref().and_then(|t| ctx.model(t)).and_then(|g| g.schema.as_deref()).and_then(|m| {
                    let id = m.title_column.as_deref()?;
                    m.fields().find(|t| t.id.as_deref() == Some(id)).map(|t| t.name.clone())
                }),
            })
        })
        .collect();
    Ok(json!({ "ok": true, "data": { "csv": format!("{}\n", header.join(",")), "fields": described } }))
}

#[derive(Deserialize)]
struct ModelRequest {
    model: String,
}

#[derive(Deserialize)]
struct GuessRequest {
    model: String,
    headers: Vec<String>,
}

/// `import::guess`: the mapping the kernel would propose for these headers.
pub async fn import_guess(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("import::run")?;
    let req: GuessRequest = parse_req(payload)?;
    if req.headers.len() > 200 {
        return Err(HostError::InvalidPayload("at most 200 headers".into()));
    }
    let model = crate::data_model::ModelDef {
        fields: model_def_fields(ctx, &req.model)?,
        ..serde_json::from_value(json!({ "name": req.model, "fields": [] })).map_err(|e| fail(e.to_string()))?
    };
    let guessed = guess(&req.headers, &model, &std::collections::BTreeMap::new());
    Ok(json!({ "ok": true, "data": serde_json::to_value(guessed).map_err(|e| fail(e.to_string()))? }))
}

#[derive(Deserialize)]
struct ExportRequest {
    model: String,
    #[serde(default)]
    filter: Map<String, JsonValue>,
    #[serde(default)]
    fields: Option<Vec<String>>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    include_id: bool,
    #[serde(default)]
    preview: bool,
    #[serde(default)]
    on_done: Option<String>,
    #[serde(default, rename = "ref")]
    reference: Option<String>,
    /// How csv and csv.gz write numbers and dates, or `locale` to take that locale's.
    #[serde(default)]
    notation: Option<Notation>,
    #[serde(default)]
    locale: Option<String>,
    /// Pdf only: a `.typ` file of the plugin's `documents/` folder that says where each field goes (a plain
    /// table without it), and the title it gets (the model's name without it).
    #[serde(default)]
    template: Option<String>,
    #[serde(default)]
    title: Option<String>,
}

/// What an export writes: the records of `model` matching `filter`, these columns, in this format.
pub struct ExportPlan {
    pub model: String,
    pub filter: Map<String, JsonValue>,
    pub columns: Vec<String>,
    pub choice: Choice,
    /// `None` writes values as they are stored. Csv and csv.gz only.
    pub notation: Option<Notation>,
    /// The plugin's template and the title of a pdf.
    pub template: Option<String>,
    pub title: Option<String>,
}

/// The file being written: rows one by one, or the pages of a pdf a part at a time.
enum Writer {
    Rows(Box<RowWriter>),
    Pages(Box<aether_document::Parts>),
}

impl Writer {
    async fn write(&mut self, rows: Vec<JsonValue>) -> Result<(), HostError> {
        match self {
            Writer::Rows(writer) => writer.write(&rows).map_err(|e| fail(e.to_string())),
            Writer::Pages(parts) => parts.write(rows).await.map_err(super::document::host_error),
        }
    }

    fn rows(&self) -> u64 {
        match self {
            Writer::Rows(writer) => writer.rows(),
            Writer::Pages(parts) => parts.rows(),
        }
    }

    fn bytes(&self) -> u64 {
        match self {
            Writer::Rows(writer) => writer.bytes(),
            Writer::Pages(parts) => parts.bytes(),
        }
    }

    async fn finish(self) -> Result<Vec<u8>, HostError> {
        match self {
            Writer::Rows(writer) => writer.finish().map_err(|e| fail(e.to_string())),
            Writer::Pages(parts) => parts.finish().await.map_err(super::document::host_error),
        }
    }
}

/// The pages of a pdf export: the plan's template (or the built-in table) with its title and columns.
async fn pages_of(reader: &PluginHostContext, plan: &ExportPlan) -> Result<aether_document::Parts, HostError> {
    let mut job = match &plan.template {
        Some(name) => super::document::template_job(reader, name).await?,
        None => aether_document::Job { name: "table.typ".into(), source: aether_document::TABLE_TEMPLATE.into(), ..Default::default() },
    };
    let defs = model_def_fields(reader, &plan.model)?;
    let label = |name: &String| defs.iter().find(|f| &f.name == name).and_then(|f| f.label.clone()).unwrap_or_else(|| name.clone());
    let columns: Vec<JsonValue> = plan.columns.iter().map(|name| json!({ "field": name, "label": label(name) })).collect();
    let title = plan.title.clone().unwrap_or_else(|| plan.model.replace('_', " "));
    job.data = json!({ "title": title, "columns": columns });
    aether_document::Parts::new(job, Default::default()).map_err(super::document::host_error)
}

/// A finished export file in the plugin's storage.
pub struct WrittenExport {
    pub storage_key: String,
    pub rows: u64,
    pub bytes: u64,
}

/// A number setting, stored as a number or as text.
pub(crate) fn setting(values: &HashMap<String, JsonValue>, key: &str, default: u64) -> u64 {
    values
        .get(key)
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
        .unwrap_or(default)
}

fn rows_of(mut reply: JsonValue) -> Vec<JsonValue> {
    match reply.get_mut("data").map(JsonValue::take) {
        Some(JsonValue::Array(rows)) => rows,
        _ => Vec::new(),
    }
}

/// Writes the export page by page as `reader` (which must hold `db::query`), so record and field rules
/// apply as for a read, and stores the file in the plugin's storage.
pub async fn write_export(reader: &PluginHostContext, plan: &ExportPlan) -> Result<WrittenExport, HostError> {
    write_export_upto(reader, plan, u64::MAX).await
}

/// [`write_export`], failing once more than `max` rows have been written.
pub(crate) async fn write_export_upto(reader: &PluginHostContext, plan: &ExportPlan, max: u64) -> Result<WrittenExport, HostError> {
    let format = plan.choice.format;
    let notation = plan.notation.as_ref().filter(|_| matches!(format, DataFormat::Csv | DataFormat::CsvGz));
    let delimiter = if notation.is_some_and(|n| n.decimal_comma) { ';' } else { ',' };
    let defs = if notation.is_some() { model_def_fields(reader, &plan.model)? } else { Vec::new() };
    let mut writer = if format == DataFormat::Pdf {
        Writer::Pages(Box::new(pages_of(reader, plan).await?))
    } else {
        Writer::Rows(Box::new(RowWriter::delimited(format, plan.columns.clone(), delimiter).map_err(|e| fail(e.to_string()))?))
    };
    let max_mb = setting(&super::settings_read::effective_settings(reader, &["export.max_mb"]).await, "export.max_mb", DEFAULT_MAX_MB);
    let mut after: Option<String> = None;
    loop {
        let mut page = rows_of(super::db::db_find(reader, &json!({ "model": plan.model, "filter": plan.filter, "limit": EXPORT_PAGE, "order": "id", "after": after })).await?);
        // The last id is read before the values are rewritten below.
        let last = page.last().and_then(|r| r.get("id")).and_then(JsonValue::as_str).map(str::to_string);
        if let Some(notation) = notation {
            for row in page.iter_mut().filter_map(JsonValue::as_object_mut) {
                for field in &defs {
                    if let Some(value) = row.get_mut(&field.name) {
                        *value = notation.written(value, field.kind);
                    }
                }
            }
        }
        let done = page.len() < EXPORT_PAGE as usize;
        writer.write(page).await?;
        if writer.rows() > max {
            return Err(fail(format!("more than {max} records match; narrow the filter")));
        }
        if writer.bytes() > max_mb.saturating_mul(1024 * 1024) {
            return Err(fail(format!("the export is larger than {max_mb} MB; narrow the filter or choose fewer fields")));
        }
        after = last;
        if done || after.is_none() {
            break;
        }
    }
    let rows = writer.rows();
    let bytes = writer.finish().await?;
    let mut random = [0u8; 8];
    rand::RngExt::fill(&mut rand::rng(), &mut random);
    let name = format!("exports/{}-{}.{}", plan.model, random.iter().map(|b| format!("{b:02x}")).collect::<String>(), format.extension());
    let key = super::storage::plugin_key(reader, &name)?;
    let size = bytes.len() as u64;
    reader.services()?.media.put(&key, Bytes::from(bytes)).await.map_err(|e| {
        log::error!("export: storage in `{}`: {e}", reader.database);
        fail("storage is unavailable")
    })?;
    Ok(WrittenExport { storage_key: name, rows, bytes: size })
}

/// The answer to a preview: the first rows, the count and the numeric totals over the whole set.
async fn export_preview(reader: &PluginHostContext, plan: &ExportPlan, defs: &[FieldDef], count: u64) -> Result<JsonValue, HostError> {
    let found = rows_of(super::db::db_find(reader, &json!({ "model": plan.model, "filter": plan.filter, "limit": PREVIEW_ROWS, "order": "id" })).await?);
    let rows: Vec<JsonValue> = found
        .iter()
        .map(|row| JsonValue::Object(plan.columns.iter().map(|c| (c.clone(), row.get(c).cloned().unwrap_or(JsonValue::Null))).collect()))
        .collect();
    // A column the caller may not read is left out of the totals, as a read leaves it out of the rows.
    let (hidden, _) = super::guard::field_limits(reader, require_model(reader, &plan.model, false)?).await?;
    let aggs: Map<String, JsonValue> = plan
        .columns
        .iter()
        .filter(|c| !hidden.contains(*c))
        .filter(|c| defs.iter().any(|f| &f.name == *c && matches!(f.kind, FieldType::Int | FieldType::Float | FieldType::Decimal)))
        .map(|c| (c.clone(), json!({ "sum": c })))
        .collect();
    let totals = if aggs.is_empty() {
        JsonValue::Object(Map::new())
    } else {
        let reply = super::db::db_aggregate(reader, &json!({ "model": plan.model, "filter": plan.filter, "aggs": aggs })).await?;
        rows_of(reply).into_iter().next().unwrap_or_else(|| JsonValue::Object(Map::new()))
    };
    Ok(json!({ "ok": true, "data": {
        "preview": true,
        "count": count,
        "format": plan.choice.format.extension(),
        "switched_from": plan.choice.switched_from.map(DataFormat::extension),
        "rows": rows,
        "totals": totals,
    } }))
}

/// `export::run`: the records the caller may see, written to a file in the plugin's storage, or with
/// `preview` the first rows and the totals.
///
/// Values are written as stored (ISO dates, decimals as plain text), so the file can be imported again;
/// field and record rules apply exactly as for a read. The format is the one asked for (`csv` by default)
/// unless it cannot hold that many rows; `auto` picks by the `export.*_max_rows` tiers. At most
/// `export.max_rows` records.
pub async fn export_run(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("export::run")?;
    let req: ExportRequest = parse_req(payload)?;
    let requested = DataFormat::parse(req.format.as_deref().unwrap_or("csv")).map_err(|e| HostError::InvalidPayload(e.to_string()))?;
    let notation = match (req.notation, req.locale.as_deref()) {
        (Some(_), Some(_)) => return Err(HostError::InvalidPayload("give `notation` or `locale`, not both".into())),
        (notation, None) => notation,
        (None, Some(locale)) => Some(Notation::for_locale(locale).ok_or_else(|| {
            HostError::InvalidPayload(format!("there is no notation for the locale `{locale}`; give `notation` instead"))
        })?),
    };
    if requested != Some(DataFormat::Pdf) && (req.template.is_some() || req.title.is_some()) {
        return Err(HostError::InvalidPayload("`template` and `title` are for the pdf format".into()));
    }
    // A wrong name is refused now, not by the background job.
    if let Some(name) = &req.template {
        super::document::template_job(ctx, name).await?;
    }
    let defs = model_def_fields(ctx, &req.model)?;
    let names: Vec<String> = match &req.fields {
        Some(list) => {
            for name in list {
                if !defs.iter().any(|f| &f.name == name) {
                    return Err(HostError::InvalidPayload(format!("`{name}` is not a field of `{}`", req.model)));
                }
            }
            list.clone()
        }
        None => defs
            .iter()
            .filter(|f| !f.deprecated && !matches!(f.kind, FieldType::Many2many | FieldType::Child))
            .map(|f| f.name.clone())
            .collect(),
    };
    let values =
        super::settings_read::effective_settings(ctx, &["export.xlsx_max_rows", "export.csv_max_rows", "export.max_rows", "export.sync_max_rows"]).await;
    let tiers = Tiers {
        xlsx_max_rows: setting(&values, "export.xlsx_max_rows", DEFAULT_XLSX_MAX_ROWS),
        csv_max_rows: setting(&values, "export.csv_max_rows", DEFAULT_CSV_MAX_ROWS),
    };
    let max = setting(&values, "export.max_rows", DEFAULT_MAX_ROWS);
    let sync_max = setting(&values, "export.sync_max_rows", DEFAULT_SYNC_MAX_ROWS);
    if let Some(services) = ctx.services.as_ref() {
        crate::export::job::purge_expired(&ctx.db, services.media.as_ref()).await;
    }

    // Exporting is allowed by `export::run`; the reading it does needs no other capability of the plugin.
    let mut reader = ctx.clone();
    reader.granted_capabilities.insert("db::query".into());
    let count = super::db::db_count(&reader, &json!({ "model": req.model, "filter": req.filter })).await?["data"].as_u64().unwrap_or(0);
    if count > max {
        return Err(fail(format!("more than {max} records match; narrow the filter")));
    }
    // json keeps exact values, so it is refused rather than switched to another format.
    if requested == Some(DataFormat::Json) && count > tiers.csv_max_rows {
        let limit = tiers.csv_max_rows;
        return Err(fail(format!("json exports are limited to {limit} rows; use csv or csv.gz")));
    }
    let plan = ExportPlan {
        columns: req.include_id.then(|| "id".to_string()).into_iter().chain(names).collect(),
        choice: choose_format(requested, count, &tiers),
        model: req.model,
        filter: req.filter,
        notation,
        template: req.template,
        title: req.title,
    };
    if req.preview {
        return export_preview(&reader, &plan, &defs, count).await;
    }
    // Records leaving in a file ask a person who has a second factor to have given it just now.
    ctx.require_recent_factor()?;
    // The background run reads as a person (their rules, from a job); others wait for the file.
    let person = match (&ctx.audit.actor, ctx.audit.actor.id()) {
        (crate::access::audit::Actor::User(_), Some(id)) => Some(id.to_string()),
        _ => None,
    };
    if count > sync_max && person.is_none() {
        return Err(fail(format!(
            "more than {sync_max} records match; an export that is not started by a person can write at most {sync_max} rows; narrow the filter"
        )));
    }
    if let Some(user) = person.as_deref().filter(|_| count > sync_max) {
        let callback = req.on_done.as_ref().map(|function| json!({ "plugin": ctx.plugin_name, "function": function, "ref": req.reference }));
        let ulid = crate::export::job::create(&ctx.db, &ctx.plugin_name, user, &plan, "queued", callback).await?;
        if let Some(scheduler) = ctx.services.as_ref().and_then(|s| s.scheduler.clone()) {
            scheduler.wake(&ctx.database);
        }
        return Ok(json!({ "ok": true, "data": {
            "job": ulid,
            "status": "queued",
            "count": count,
            "format": plan.choice.format.extension(),
            "switched_from": plan.choice.switched_from.map(DataFormat::extension),
        } }));
    }
    let written = write_export(&reader, &plan).await?;
    let owner = ctx.audit.actor.id().unwrap_or_default();
    let ulid = crate::export::job::create(&ctx.db, &ctx.plugin_name, owner, &plan, "done", None).await?;
    crate::export::job::finish(&ctx.db, &ulid, &written).await?;
    let mut data = json!({
        "job": ulid,
        "download": crate::export::job::download_link(&ulid),
        "storage_key": written.storage_key,
        "rows": written.rows,
        "bytes": written.bytes,
        "format": plan.choice.format.extension(),
        "switched_from": plan.choice.switched_from.map(DataFormat::extension),
    });
    // Nobody can download a job without an owner, so no link to it is given.
    if owner.is_empty() {
        if let Some(fields) = data.as_object_mut() {
            fields.remove("job");
            fields.remove("download");
        }
    }
    Ok(json!({ "ok": true, "data": data }))
}

/// `export::status`: an export this plugin wrote for the person asking. Anyone else's job, an unknown
/// one and an expired one get the same answer, so a job id tells nobody else anything.
pub async fn export_status(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("export::run")?;
    let req: JobRequest = parse_req(payload)?;
    let row = match crate::export::job::find(&ctx.db, &req.job).await? {
        Some(row)
            if row["plugin"].as_str() == Some(ctx.plugin_name.as_str())
                && ctx.audit.actor.id().is_some_and(|me| !me.is_empty() && row["user"].as_str() == Some(me))
                && (row["status"].as_str() != Some("done")
                    || crate::export::job::can_download(&row, row["user"].as_str().unwrap_or_default(), chrono::Utc::now())) =>
        {
            row
        }
        _ => return Err(fail("no such export")),
    };
    let done = row["status"].as_str() == Some("done");
    Ok(json!({ "ok": true, "data": {
        "job": req.job,
        "status": row["status"],
        "format": row["format"],
        "rows": row["rows"],
        "bytes": row["bytes"],
        "storage_key": row["storage_key"],
        "download": done.then(|| crate::export::job::download_link(&req.job)),
        "error": row["error"],
    } }))
}
