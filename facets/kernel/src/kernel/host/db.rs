use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue};

use crate::data_model::query::{Unchecked, compile_ranked};
use crate::data_model::{Aggregate, Filter};

use super::context::{ModelGrant, PluginHostContext};
use super::error::HostError;
use super::guard;
use crate::data_model::Operation;

/// Soft TTL for ACL-safe active row fills from `db::get`.
const ROW_CACHE_TTL: Duration = Duration::from_secs(600);

/// Soft TTL for cached `db::find` / `db::count` / `db::aggregate` results. Writes through the
/// host bump the table generation; the TTL only covers writes made outside this process.
const QUERY_CACHE_TTL: Duration = Duration::from_secs(120);

/// The cache namespace of a plugin's reads of `model`: the organization, and for a model kept per company the company too,
/// so one company's cached answer is never served to another.
fn plugin_cache_ns(ctx: &PluginHostContext, model: &str) -> String {
    let part = ctx
        .models
        .get(model)
        .and_then(|grant| cache_db(ctx, &grant.table))
        .unwrap_or_else(|| ctx.database.clone());
    format!("plugin:{part}:{}", ctx.plugin_name)
}

/// What the cache calls the database `table` lives in: the organization's name, or for a table kept per company
/// `<organization>#<company key>`. `None` while a company table has no company known yet (nothing is cached then).
fn cache_db(ctx: &PluginHostContext, table: &str) -> Option<String> {
    let spec = ctx
        .models
        .values()
        .find(|grant| grant.table == table)
        .and_then(|grant| grant.schema.as_ref())
        .and_then(|schema| schema.scope.as_deref());
    let Some(spec) = spec else {
        // Records every organization shares have one cache of their own.
        let shared = ctx
            .models
            .values()
            .any(|grant| grant.table == table && grant.schema.as_ref().is_some_and(|schema| schema.shared));
        return Some(if shared { "@platform".to_string() } else { ctx.database.clone() });
    };
    match ctx.rule_cache.get(&format!("scope.{spec}.current"))? {
        JsonValue::String(key) if !key.is_empty() => Some(format!("{}#{key}", ctx.database)),
        _ => None,
    }
}

/// Only cache full rows when the caller has no row-scope SQL and no hidden fields.
fn row_cache_safe(scope_sql: &str, hidden: &std::collections::HashSet<String>) -> bool {
    scope_sql.is_empty() && hidden.is_empty()
}

/// One key for a row, whether the caller passed `key` or `table:key`.
/// A form route uses the bare key; a saved record's `id` is `table:key`. Those
/// must hit the same cache entry or a write leaves the form on a stale row.
fn row_cache_id(table: &str, id: &str) -> String {
    format!("{table}:{}", strip_table_prefix(id, table))
}

/// Spellings to drop: the canonical id, the id the caller passed, and the bare key.
fn row_cache_keys(table: &str, id: &str) -> Vec<String> {
    let canonical = row_cache_id(table, id);
    let mut keys = vec![canonical.clone()];
    if id != canonical {
        keys.push(id.to_string());
    }
    let bare = strip_table_prefix(id, table);
    if bare != canonical && bare != id {
        keys.push(bare.to_string());
    }
    keys
}

/// Current write generation of `table` in this organization. Cached rows and query results carry
/// the generation they were read at; any write bumps it, so a stale entry can never be served,
/// whichever plugin (or code path) did the write.
fn table_gen(ctx: &PluginHostContext, table: &str) -> Option<u64> {
    let services = ctx.services().ok()?;
    Some(services.cache.table_gen(&cache_db(ctx, table)?, table))
}

/// A cached read, with what the audit trail needs to record it again on a hit.
struct Cached {
    data: JsonValue,
    /// `table:key` of every record the original read returned.
    ids: Vec<String>,
    /// Rows the original statement produced (`record_count` of the audit row).
    n: usize,
}

fn gen_wrap(stamp: u64, data: &JsonValue, ids: &[String], n: usize) -> Option<Vec<u8>> {
    serde_json::to_vec(&serde_json::json!({ "g": stamp, "d": data, "ids": ids, "n": n })).ok()
}

fn gen_unwrap(bytes: &[u8], stamp: u64) -> Option<Cached> {
    let mut value: JsonValue = serde_json::from_slice(bytes).ok()?;
    if value.get("g").and_then(JsonValue::as_u64)? != stamp {
        return None;
    }
    let ids = value
        .get("ids")?
        .as_array()?
        .iter()
        .filter_map(|id| id.as_str().map(str::to_string))
        .collect();
    let n = value.get("n").and_then(JsonValue::as_u64)? as usize;
    Some(Cached {
        data: value.get_mut("d")?.take(),
        ids,
        n,
    })
}

/// Record a read that was answered from Mantle. Same row as an uncached read writes, minus the
/// `SELECT`; if it cannot be written the read fails, exactly as an uncached one would.
async fn audit_cached(
    ctx: &PluginHostContext,
    model: &str,
    table: &str,
    cached: &Cached,
) -> Result<(), HostError> {
    let db = db_for_model(ctx, model).await?;
    let query = db
        .query(
            r#"
            CREATE data_access SET
                request_id = $__audit_request,
                actor_type = $__audit_actor_type,
                actor_id = $__audit_actor_id,
                on_behalf_of = $__audit_on_behalf_of,
                plugin = $__audit_plugin,
                function_name = $__audit_function,
                model = $__audit_model,
                table_name = $__audit_table,
                operation = 'read',
                record_ids = array::map($__ids, |$i| type::record($i)),
                record_count = $__count,
                ip = $__audit_ip;
            "#,
        )
        .bind(("__audit_request", ctx.audit.request_id.clone()))
        .bind(("__audit_actor_type", ctx.audit.actor.kind().to_string()))
        .bind(("__audit_actor_id", ctx.audit.actor.id().map(str::to_string)))
        .bind(("__audit_on_behalf_of", ctx.audit.actor.on_behalf_of().map(str::to_string)))
        .bind(("__audit_plugin", ctx.plugin_name.clone()))
        .bind(("__audit_function", ctx.function.clone()))
        .bind(("__audit_model", model.to_string()))
        .bind(("__audit_table", table.to_string()))
        .bind(("__ids", cached.ids.clone()))
        .bind(("__count", cached.n as i64))
        .bind(("__audit_ip", ctx.audit.ip.clone()));
    checked(query.await.map_err(map_db_error)?)?;
    Ok(())
}

/// Ids of the records in `rows`, as the audit row stores them.
pub(super) fn record_ids_of(rows: &[JsonValue]) -> Vec<String> {
    rows.iter()
        .filter_map(|row| record_id_of(row).map(str::to_string))
        .collect()
}

/// Wait for any fill of `key` already under way (and re-check the cache afterwards).
async fn flight(ctx: &PluginHostContext, key: &str) -> Option<crate::cache::Flight> {
    let services = ctx.services().ok()?;
    Some(services.cache.flight(key).await)
}

fn mantle_get_row(
    ctx: &PluginHostContext,
    model: &str,
    table: &str,
    id: &str,
) -> Option<Cached> {
    let services = ctx.services().ok()?;
    let stamp = table_gen(ctx, table)?;
    let value = services
        .cache
        .get_row(&plugin_cache_ns(ctx, model), model, &row_cache_id(table, id))
        .ok()??;
    gen_unwrap(value.as_slice(), stamp)
}

fn mantle_put_row(
    ctx: &PluginHostContext,
    model: &str,
    table: &str,
    id: &str,
    stamp: u64,
    data: &JsonValue,
    ids: &[String],
    n: usize,
) {
    let Ok(services) = ctx.services() else {
        return;
    };
    let Some(bytes) = gen_wrap(stamp, data, ids, n) else {
        return;
    };
    let _ = services.cache.set_row(
        &plugin_cache_ns(ctx, model),
        model,
        &row_cache_id(table, id),
        bytes,
        Some(ROW_CACHE_TTL),
    );
}

/// Other nodes keep their own L1: tell them this table changed.
pub(super) fn announce(ctx: &PluginHostContext, table: &str) {
    let Ok(services) = ctx.services() else {
        return;
    };
    if !services.cache.coherence_signals() {
        return;
    }
    if let Some(core) = &services.core
        && let Some(part) = cache_db(ctx, table)
    {
        crate::plugin_manager::mantle_signals::announce_table_write(core.clone(), &part, table);
    }
}

/// A write to `table`: bump its generation (every cached row, list and aggregate of the table,
/// in every plugin, is now stale) and drop the written row's own entries.
fn mantle_bust_row(ctx: &PluginHostContext, model: &str, table: &str, id: Option<&str>) {
    let Ok(services) = ctx.services() else {
        return;
    };
    if let Some(part) = cache_db(ctx, table) {
        services.cache.bump_table_gen(&part, table);
    }
    announce(ctx, table);
    // A written child row also rewrites the totals of the records it belongs to.
    if let Some(schema) = ctx.models.get(model).and_then(|grant| grant.schema.as_ref()) {
        for link in &schema.parents {
            if let Some(part) = cache_db(ctx, &link.schema.table) {
                services.cache.bump_table_gen(&part, &link.schema.table);
            }
            announce(ctx, &link.schema.table);
        }
    }
    let Some(id) = id else {
        return;
    };
    let ns = plugin_cache_ns(ctx, model);
    for key in row_cache_keys(table, id) {
        let _ = services.cache.invalidate_row(&ns, model, &key);
    }
}

/// Stable key for a query: the exact SQL, its binds and the fields hidden from the caller.
/// Two callers get the same entry only when they would run the same statement and see the
/// same fields, so the row-scope rules stay respected.
pub(super) fn query_hash(
    table: &str,
    body: &str,
    binds: &[(String, JsonValue)],
    hidden: &std::collections::HashSet<String>,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hidden: Vec<&String> = hidden.iter().collect();
    hidden.sort();
    let mut hasher = Sha256::new();
    hasher.update(table.as_bytes());
    hasher.update([0]);
    hasher.update(body.as_bytes());
    hasher.update([0]);
    hasher.update(serde_json::to_vec(binds).unwrap_or_default());
    hasher.update([0]);
    hasher.update(serde_json::to_vec(&hidden).unwrap_or_default());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn mantle_get_list(
    ctx: &PluginHostContext,
    model: &str,
    table: &str,
    hash: &str,
) -> Option<Cached> {
    let services = ctx.services().ok()?;
    let stamp = table_gen(ctx, table)?;
    let value = services
        .cache
        .get_list(&plugin_cache_ns(ctx, model), model, hash)
        .ok()??;
    gen_unwrap(value.as_slice(), stamp)
}

fn mantle_put_list(
    ctx: &PluginHostContext,
    model: &str,
    hash: &str,
    stamp: u64,
    data: &JsonValue,
    ids: &[String],
    n: usize,
) {
    let Ok(services) = ctx.services() else {
        return;
    };
    let Some(bytes) = gen_wrap(stamp, data, ids, n) else {
        return;
    };
    let _ = services.cache.set_list(
        &plugin_cache_ns(ctx, model),
        model,
        hash,
        bytes,
        Some(QUERY_CACHE_TTL),
    );
}

fn mantle_get_agg(
    ctx: &PluginHostContext,
    model: &str,
    table: &str,
    name: &str,
    hash: &str,
) -> Option<Cached> {
    let services = ctx.services().ok()?;
    let stamp = table_gen(ctx, table)?;
    let value = services
        .cache
        .get_agg(&plugin_cache_ns(ctx, model), model, name, hash)
        .ok()??;
    gen_unwrap(value.as_slice(), stamp)
}

fn mantle_put_agg(
    ctx: &PluginHostContext,
    model: &str,
    name: &str,
    hash: &str,
    stamp: u64,
    data: &JsonValue,
    n: usize,
) {
    let Ok(services) = ctx.services() else {
        return;
    };
    let Some(bytes) = gen_wrap(stamp, data, &[], n) else {
        return;
    };
    let _ = services.cache.set_agg(
        &plugin_cache_ns(ctx, model),
        model,
        name,
        hash,
        bytes,
        Some(QUERY_CACHE_TTL),
    );
}

/// Newest write generation among `tables`. A write to any of them raises it, because a bump
/// always lands above every value handed out before.
fn tables_stamp(ctx: &PluginHostContext, tables: &[&str]) -> Option<u64> {
    let services = ctx.services().ok()?;
    let mut newest = None;
    for table in tables {
        let stamp = services.cache.table_gen(&cache_db(ctx, table)?, table);
        newest = newest.max(Some(stamp));
    }
    newest
}

/// Run a read that touches several tables behind Mantle: serve a fresh entry (still auditing
/// the read), let one caller fill a missing one, and stamp the result with the generation seen
/// *before* the query. `fill` returns the data to cache, the ids read and the row count.
pub(super) async fn cached_read<F, Fut>(
    ctx: &PluginHostContext,
    model: &str,
    audit_table: &str,
    tables: &[&str],
    name: &'static str,
    hash: &str,
    fill: F,
) -> Result<JsonValue, HostError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(JsonValue, Vec<String>, usize), HostError>>,
{
    let Some(services) = ctx.services().ok() else {
        return Ok(fill().await?.0);
    };
    let ns = plugin_cache_ns(ctx, model);
    let lookup = |stamp: u64| -> Option<Cached> {
        let value = services.cache.get_agg(&ns, model, name, hash).ok()??;
        gen_unwrap(value.as_slice(), stamp)
    };
    let Some(stamp) = tables_stamp(ctx, tables) else {
        return Ok(fill().await?.0);
    };
    if let Some(cached) = lookup(stamp) {
        audit_cached(ctx, model, audit_table, &cached).await?;
        return Ok(cached.data);
    }
    let _flight = services
        .cache
        .flight(&format!("{ns}|agg|{model}|{name}|{hash}"))
        .await;
    // Re-read after waiting: whoever held the flight has stored it, or a write moved on.
    let stamp = tables_stamp(ctx, tables).unwrap_or(stamp);
    if let Some(cached) = lookup(stamp) {
        audit_cached(ctx, model, audit_table, &cached).await?;
        return Ok(cached.data);
    }
    let (data, ids, n) = fill().await?;
    if let Some(bytes) = gen_wrap(stamp, &data, &ids, n) {
        let _ = services
            .cache
            .set_agg(&ns, model, name, hash, bytes, Some(QUERY_CACHE_TTL));
    }
    Ok(data)
}

/// `"omit": [field, …]` on `db::get` and `db::query`: those fields (or `field.inner` ones) are left out of the records answered. A
/// plugin that needs a record's small fields and not a large one (a salary structure's definition) does not pay
/// to read the large one into its WebAssembly. Up to 32 names; the rest of the request is unchanged.
pub fn omit_fields(payload: &JsonValue, mut reply: JsonValue) -> JsonValue {
    let Some(names) = payload.get("omit").and_then(JsonValue::as_array) else { return reply };
    let names: Vec<&str> = names.iter().take(32).filter_map(JsonValue::as_str).collect();
    if names.is_empty() {
        return reply;
    }
    // `a.b` leaves out `b` inside the object field `a` (a batch's `totals.sums`), the rest of `a` kept.
    let strip = |row: &mut JsonValue| {
        for name in &names {
            let mut path = name.split('.').peekable();
            let mut at = &mut *row;
            while let Some(part) = path.next() {
                let Some(fields) = at.as_object_mut() else { break };
                if path.peek().is_none() {
                    fields.remove(part);
                    break;
                }
                match fields.get_mut(part) {
                    Some(inner) => at = inner,
                    None => break,
                }
            }
        }
    };
    match reply.get_mut("data") {
        Some(JsonValue::Array(rows)) => rows.iter_mut().for_each(strip),
        Some(row @ JsonValue::Object(_)) => strip(row),
        _ => {}
    }
    reply
}

#[derive(Debug, Deserialize)]
pub struct GetRequest {
    pub model: String,
    pub id: String,
    /// Child fields whose rows to include.
    #[serde(default)]
    pub expand: Vec<String>,
    /// Read the record as it was then: a time (RFC 3339) or `{ "seq": n }`. Needs the model's
    /// `history`; see `history.rs`.
    #[serde(default)]
    pub as_of: Option<JsonValue>,
}

#[derive(Debug, Deserialize)]
pub struct FindRequest {
    pub model: String,
    #[serde(default)]
    pub filter: Map<String, JsonValue>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: Option<u32>,
    #[serde(default)]
    pub order: Option<String>,
    /// Only the records after this record id, in id order: the next page of a long list. As fast for the
    /// last page as for the first, unlike `offset` or a filter on `id`, which read every record before it.
    #[serde(default)]
    pub after: Option<String>,
    /// Child fields whose rows to include.
    #[serde(default)]
    pub expand: Vec<String>,
    /// Find the records as they were then: a time (RFC 3339). Needs the model's `history`; takes
    /// `filter` and `limit` only. See `history.rs`.
    #[serde(default)]
    pub as_of: Option<JsonValue>,
}

#[derive(Debug, Deserialize)]
pub struct CreateRequest {
    pub model: String,
    pub data: Map<String, JsonValue>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateRequest {
    pub model: String,
    pub id: String,
    pub data: Map<String, JsonValue>,
    /// Fields the record must still hold for the write to happen (`null`: the field is empty). Checked in the
    /// write's own transaction, so a caller that read a record, worked something out and writes it back is
    /// refused when someone else changed it in between, instead of overwriting their change.
    #[serde(default)]
    pub expect: Option<Map<String, JsonValue>>,
}

#[derive(Debug, Deserialize)]
pub struct IncrementRequest {
    pub model: String,
    pub id: String,
    pub field: String,
    /// What to add; negative subtracts. Defaults to one. A decimal field takes text (`"0.5"`)
    /// or a number.
    #[serde(default = "one")]
    pub by: JsonValue,
}

fn one() -> JsonValue {
    JsonValue::from(1)
}

#[derive(Debug, Deserialize)]
pub struct DeleteRequest {
    pub model: String,
    pub id: String,
}

#[derive(Debug, Serialize)]
pub struct DbResponse {
    pub ok: bool,
    pub data: JsonValue,
}

pub(super) fn require_model<'a>(
    ctx: &'a PluginHostContext,
    name: &str,
    write: bool,
) -> Result<&'a ModelGrant, HostError> {
    let grant = ctx
        .model(name)
        .ok_or_else(|| HostError::ModelDenied(name.to_string()))?;
    if write {
        if !grant.can_write {
            return Err(HostError::ModelPermission(name.to_string(), "write"));
        }
    } else if !grant.can_read {
        return Err(HostError::ModelPermission(name.to_string(), "read"));
    }
    validate_ident(&grant.table)?;
    if RESERVED_TABLES.contains(&grant.table.as_str()) {
        return Err(HostError::ReservedTable(grant.table.clone()));
    }
    Ok(grant)
}

pub(super) fn validate_ident(name: &str) -> Result<(), HostError> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(HostError::InvalidPayload(format!(
            "invalid identifier `{name}`"
        )));
    }
    Ok(())
}

fn validate_field_name(name: &str) -> Result<(), HostError> {
    validate_ident(name)
}

pub(super) fn parse_req<T: serde::de::DeserializeOwned>(
    payload: &JsonValue,
) -> Result<T, HostError> {
    serde_json::from_value(payload.clone()).map_err(|e| HostError::InvalidPayload(e.to_string()))
}

/// Rows a single `db::find` may return, whatever limit the plugin asks for.
pub const MAX_ROWS_PER_FIND: u32 = 1000;

/// Tables the kernel owns in every organization database. A plugin cannot map
/// a model onto one of them.
const RESERVED_TABLES: &[&str] = &[
    "aether_sequence",
    "audit_chain_head",
    "audit_checkpoints",
    "audit_keys",
    "audit_verifications",
    "export_jobs",
    "history_redactions",
    "import_jobs",
    "import_rows",
    "inbound_cursors",
    "inbound_hooks",
    "inbound_messages",
    "mail_inbox",
    "mail_threads",
    "webhook_deliveries",
    "webhook_subscriptions",
    "bridge_configs",
    "chatter_followers",
    "chatter_messages",
    "data_access",
    "group_roles",
    "groups",
    "installed_plugin_depends_on",
    "installed_plugins",
    "invitations",
    "media",
    "model_schema",
    "notification_reads",
    "notifications",
    "org_user_groups",
    "org_user_roles",
    "org_users",
    "organizations",
    "page_visits",
    "permissions",
    "plugin_calls",
    "record_versions",
    "role_grants",
    "role_permissions",
    "roles",
    "scheduled_tasks",
    "jobs",
    "schema_migrations",
    "settings_group_items",
    "settings_groups",
    "settings_items",
    "storage_backends",
    "ui_theme_config",
    "ui_themes",
    "visitors",
];

/// Index of the `RETURN $rows` statement in a plain audited transaction: `BEGIN`, the work, the
/// audit insert, then the return. Each statement [`Extra`] adds moves it by one.
const RETURN_INDEX: usize = 3;

/// Statements run in the same transaction as the work, before it and after the audit row.
/// Every entry must be exactly one statement, so the return index can be counted.
#[derive(Default)]
pub(super) struct Extra {
    pub(super) before: Vec<String>,
    pub(super) after: Vec<String>,
    /// The record-version statements ([`history_extra`]). They run first of the "before" ones and
    /// last of the "after" ones, so a version sees the record as everything else left it.
    pub(super) history_before: Vec<String>,
    pub(super) history_after: Vec<String>,
}

impl Extra {
    /// The statements that run before the write, in order.
    fn before_text(&self) -> String {
        self.history_before
            .iter()
            .chain(&self.before)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The statements that run after the audit row, in order.
    fn after_text(&self) -> String {
        self.after
            .iter()
            .chain(&self.history_after)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// How many statements this adds to a write.
    fn statements(&self) -> usize {
        self.before.len() + self.after.len() + self.history_before.len() + self.history_after.len()
    }

    fn return_index(&self) -> usize {
        RETURN_INDEX + self.statements()
    }

    /// Label the version this write makes as a restore to version `from` (`history::restore`).
    fn mark_restore(&mut self, from: u64) {
        for statement in &mut self.history_after {
            if statement.contains("op = 'update'") {
                *statement = statement.replace(
                    "op = 'update'",
                    &format!("op = 'restore', restored_from = {from}"),
                );
            }
        }
    }
}

/// The version rows of a model with `history` on, as statements for the same transaction as the
/// write (and its audit row), so a version exists if and only if the write committed. A model
/// without history gets nothing. Each entry is exactly one statement.
///
/// A version always records what changed (the fields that changed to a value, and the ones that
/// became empty); the first one and every Nth also hold a full snapshot to read from. A record that had no version yet gets a `baseline`
/// first, so its past is not lost to the first write history sees.
fn history_extra(grant: &ModelGrant, operation: &str) -> Result<Extra, HostError> {
    let mut extra = Extra::default();
    let Some(keep) = grant.schema.as_ref().and_then(|schema| schema.history.as_ref()) else {
        return Ok(extra);
    };
    let every = keep.snapshot_every.max(1);
    // Fields the version keeps: an object holding just those of `row`.
    let pick = |row: &str| -> Result<String, HostError> {
        let Some(ids) = &keep.field_ids else {
            return Ok(row.to_string());
        };
        let mut quoted = Vec::new();
        for id in ids {
            validate_field_name(id)?;
            quoted.push(format!("'{id}'"));
        }
        Ok(format!(
            "object::from_entries(array::map(array::intersect(object::keys({row}), [{}]), \
             |$k| [$k, {row}[$k]]))",
            quoted.join(", ")
        ))
    };
    let key = "<string> record::id($rows[0].id)";
    let who = format!(
        "actor = $__cm_author, plugin = $__audit_plugin, request_id = $__audit_request{}",
        keep.keep_days
            .map(|days| format!(", keep_days = {days}"))
            .unwrap_or_default()
    );
    let last = format!(
        "LET $__hv_last = (SELECT VALUE seq FROM record_versions WHERE model_id = $__table \
         AND record_key = {key} ORDER BY seq DESC LIMIT 1)[0] ?? 0;"
    );
    let baseline = |row: &str| -> Result<(String, String), HostError> {
        Ok((
            format!(
                "IF $__hv_last = 0 AND {row} != NONE {{ CREATE record_versions SET model_id = $__table, \
                 record_key = {key}, seq = 1, op = 'baseline', {who}, snapshot = {}; }};",
                pick(row)?
            ),
            "LET $__hv_last = IF $__hv_last = 0 AND $__hv_b != NONE THEN 1 ELSE $__hv_last END;"
                .to_string(),
        ))
    };
    match operation {
        "create" => {
            extra
                .history_after
                .push("LET $__hv_a = (SELECT * FROM ONLY $rows[0].id);".into());
            extra.history_after.push(format!(
                "CREATE record_versions SET model_id = $__table, record_key = {key}, seq = 1, \
                 op = 'create', {who}, snapshot = {};",
                pick("$__hv_a")?
            ));
        }
        "update" => {
            extra.history_before.push(
                "LET $__hv_b = (SELECT * FROM ONLY type::record($__table, $__key));".into(),
            );
            let keys = "array::complement(array::union(object::keys($__hv_a ?? {}), \
                        object::keys($__hv_b ?? {})), ['id'])"
                .to_string();
            let keys = match &keep.field_ids {
                None => keys,
                Some(ids) => {
                    let mut quoted = Vec::new();
                    for id in ids {
                        validate_field_name(id)?;
                        quoted.push(format!("'{id}'"));
                    }
                    format!("array::intersect({keys}, [{}])", quoted.join(", "))
                }
            };
            let (baseline_row, baseline_last) = baseline("$__hv_b")?;
            extra
                .history_after
                .push("LET $__hv_a = (SELECT * FROM ONLY $rows[0].id);".into());
            extra.history_after.push(format!("LET $__hv_keys = {keys};"));
            extra.history_after.push(
                "LET $__hv_changed = array::filter($__hv_keys, |$k| $__hv_b[$k] != $__hv_a[$k]);"
                    .into(),
            );
            extra.history_after.push(last);
            extra.history_after.push(baseline_row);
            extra.history_after.push(baseline_last);
            extra.history_after.push(format!(
                "IF array::len($__hv_changed) > 0 {{ CREATE record_versions SET model_id = $__table, \
                 record_key = {key}, seq = $__hv_last + 1, op = 'update', {who}, \
                 snapshot = IF $__hv_last % {every} = 0 THEN {} ELSE NONE END, \
                 delta = object::from_entries(array::map(\
                 array::filter($__hv_changed, |$k| $__hv_a[$k] != NONE), |$k| [$k, $__hv_a[$k]])), \
                 cleared = array::filter($__hv_changed, |$k| $__hv_a[$k] = NONE); }};",
                pick("$__hv_a")?
            ));
        }
        "delete" => {
            // The deleted row is the write's own result (`RETURN BEFORE`).
            extra
                .history_after
                .push("LET $__hv_b = $rows[0];".into());
            let (baseline_row, baseline_last) = baseline("$__hv_b")?;
            extra.history_after.push(last);
            extra.history_after.push(baseline_row);
            extra.history_after.push(baseline_last);
            extra.history_after.push(format!(
                "CREATE record_versions SET model_id = $__table, record_key = {key}, \
                 seq = $__hv_last + 1, op = 'delete', {who};"
            ));
        }
        _ => {}
    }
    Ok(extra)
}

/// What a model's chatter records about a write, as statements for the same transaction as the
/// write itself, so a change cannot be made without its record (and a failed write leaves none).
/// Nothing is added unless the model switched chatter on.
fn chatter_extra(grant: &ModelGrant, operation: &str) -> Result<Extra, HostError> {
    let mut extra = chatter_lines(grant, operation)?;
    let history = history_extra(grant, operation)?;
    extra.history_before = history.history_before;
    extra.history_after = history.history_after;
    Ok(extra)
}

/// The line a record's creation, change or removal leaves in its parent's thread (`chatter.log_to`).
fn log_to_parent(grant: &ModelGrant, operation: &str, extra: &mut Extra) -> Result<(), HostError> {
    let Some(schema) = &grant.schema else {
        return Ok(());
    };
    let Some(log) = &schema.log_to else {
        return Ok(());
    };
    let verb = match operation {
        "create" => "Added",
        "update" => "Updated",
        "delete" => "Removed",
        _ => return Ok(()),
    };
    validate_field_name(&log.column)?;
    let quoted = |text: &str| format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"));
    let title = match &schema.title_column {
        Some(column) => {
            validate_field_name(column)?;
            format!("<string> ($rows[0].{column} ?? '')")
        }
        None => "''".to_string(),
    };
    // Two entries, one statement each: the return index of a write is counted from the entries.
    extra.after.push(format!("LET $__lt_title = {title};"));
    extra.after.push(format!(
        "IF $rows[0].{column} != NONE {{ CREATE chatter_messages SET ulid = rand::ulid(), \
         model_id = {table}, author = $__cm_author, plugin = $__audit_plugin, \
         record_key = string::split(<string> $rows[0].{column}, ':')[1], kind = 'system', \
         body = string::concat({prefix}, IF $__lt_title != '' {{ string::concat(': ', $__lt_title) }} ELSE {{ '' }}); }};",
        column = log.column,
        table = quoted(&log.table),
        prefix = quoted(&format!("{verb} {}", log.what)),
    ));
    Ok(())
}

fn chatter_lines(grant: &ModelGrant, operation: &str) -> Result<Extra, HostError> {
    let Some(schema) = &grant.schema else {
        return Ok(Extra::default());
    };
    let Some(chatter) = &schema.chatter else {
        let mut extra = Extra::default();
        log_to_parent(grant, operation, &mut extra)?;
        return Ok(extra);
    };
    let line = "CREATE chatter_messages SET ulid = rand::ulid(), model_id = $__table, \
                author = $__cm_author, plugin = $__audit_plugin";
    let mut extra = Extra::default();
    match operation {
        "create" => {
            let key = "<string> record::id($rows[0].id)";
            extra.after.push(format!(
                "{line}, record_key = {key}, kind = 'system', body = 'created';"
            ));
            if chatter.followers {
                extra.after.push(format!(
                    "IF $__cm_author != 'system' {{ CREATE chatter_followers SET model_id = $__table, \
                     record_key = {key}, actor = $__cm_author, reason = 'creator'; }};"
                ));
            }
        }
        "update" if !schema.tracked.is_empty() => {
            let mut ids = Vec::new();
            for id in &schema.tracked {
                validate_field_name(id)?;
                ids.push(format!("'{id}'"));
            }
            let ids = ids.join(", ");
            extra.before.push(
                "LET $__before = (SELECT * FROM ONLY type::record($__table, $__key));".into(),
            );
            extra.after.push(format!(
                "LET $__changed = array::filter([{ids}], |$k| $__before[$k] != $rows[0][$k]);"
            ));
            extra.after.push(format!(
                "IF array::len($__changed) > 0 {{ {line}, record_key = $__key, kind = 'change', \
                 before = object::from_entries(array::map($__changed, |$k| [$k, $__before[$k]])), \
                 after = object::from_entries(array::map($__changed, |$k| [$k, $rows[0][$k]])); }};"
            ));
        }
        "delete" => {
            extra.after.push(
                "UPDATE chatter_messages SET record_deleted_at = time::now() \
                 WHERE model_id = $__table AND record_key = $__key AND record_deleted_at = NONE;"
                    .into(),
            );
            extra.after.push(
                "DELETE chatter_followers WHERE model_id = $__table AND record_key = $__key;"
                    .into(),
            );
        }
        _ => {}
    }
    log_to_parent(grant, operation, &mut extra)?;
    Ok(extra)
}

pub(super) struct Access<'a> {
    pub(super) operation: &'static str,
    pub(super) model: String,
    pub(super) table: &'a str,
}

/// Run `body` (which must `LET $rows = …;`) and record the access in
/// `data_access` inside one transaction. If the audit row cannot be written,
/// nothing is applied and the call fails. `ids` is the SurrealQL expression for
/// the record ids touched.
pub(super) async fn run_audited(
    ctx: &PluginHostContext,
    access: Access<'_>,
    body: &str,
    ids: &str,
    binds: Vec<(String, JsonValue)>,
    extra: Extra,
) -> Result<Vec<JsonValue>, HostError> {
    let (before, after) = (extra.before_text(), extra.after_text());
    // A dry run takes back what is written; what is read is read for real.
    let dry = ctx.dry_run && mutate_op(access.operation).is_some();
    let end = end_of_transaction(dry);
    let surql = format!(
        r#"
        BEGIN TRANSACTION;
        {before}
        {body}
        CREATE data_access SET
            request_id = $__audit_request,
            actor_type = $__audit_actor_type,
            actor_id = $__audit_actor_id,
            on_behalf_of = $__audit_on_behalf_of,
            plugin = $__audit_plugin,
            function_name = $__audit_function,
            model = $__audit_model,
            table_name = $__audit_table,
            operation = $__audit_operation,
            record_ids = {ids},
            record_count = array::len($rows),
            ip = $__audit_ip;
        {after}
        RETURN $rows;
        {end}
        "#
    );
    let db = db_for_model(ctx, &access.model).await?;
    let mut query = db
        .query(surql)
        .bind(("__audit_request", ctx.audit.request_id.clone()))
        .bind(("__audit_actor_type", ctx.audit.actor.kind().to_string()))
        .bind(("__audit_actor_id", ctx.audit.actor.id().map(str::to_string)))
        .bind(("__audit_on_behalf_of", ctx.audit.actor.on_behalf_of().map(str::to_string)))
        .bind(("__audit_plugin", ctx.plugin_name.clone()))
        .bind(("__audit_function", ctx.function.clone()))
        .bind(("__audit_model", access.model))
        .bind(("__audit_table", access.table.to_string()))
        .bind(("__audit_operation", access.operation.to_string()))
        .bind(("__audit_ip", ctx.audit.ip.clone()))
        .bind((
            "__cm_author",
            ctx.audit.actor.id().unwrap_or("system").to_string(),
        ));
    for (name, value) in binds {
        query = query.bind((name, value));
    }
    let response = query.await.map_err(map_db_error)?;
    if dry {
        checked_dry(response)?;
        return Ok(Vec::new());
    }
    let mut response = checked(response)?;
    Ok(response.take(extra.return_index())?)
}

/// How a write's transaction ends: kept, or taken back for a dry run.
fn end_of_transaction(dry: bool) -> &'static str {
    if dry {
        "CANCEL TRANSACTION;"
    } else {
        "COMMIT TRANSACTION;"
    }
}

/// The outcome of a write that was taken back: every statement that would have worked reports
/// "not executed due to a cancelled transaction", so that alone means success, and anything else is
/// what the database refused.
fn checked_dry(mut response: surrealdb::IndexedResults) -> Result<(), HostError> {
    let errors = response.take_errors();
    let mut ordered: Vec<(usize, surrealdb::Error)> = errors.into_iter().collect();
    ordered.sort_by_key(|(index, _)| *index);
    match ordered
        .iter()
        .position(|(_, error)| !error.to_string().contains("not executed"))
    {
        None => Ok(()),
        Some(culprit) => Err(map_db_error(ordered.swap_remove(culprit).1)),
    }
}

/// A rule the kernel enforces inside a write (`THROW 'aether: …'`) reaches the plugin as a plain
/// message about its own request, not as a database failure.
pub(super) fn map_db_error(error: surrealdb::Error) -> HostError {
    let text = error.to_string();
    if let Some((_, message)) = text.split_once("aether-denied: ") {
        return HostError::Denied(message.trim_end_matches(['\'', '"']).to_string());
    }
    match text.split_once("aether: ") {
        Some((_, message)) => {
            HostError::InvalidPayload(message.trim_end_matches(['\'', '"']).to_string())
        }
        None => HostError::Db(error),
    }
}

/// A response with every statement succeeded. When one fails inside a transaction the others
/// come back as "not executed", so the statement that actually failed is the one to report.
fn checked(
    mut response: surrealdb::IndexedResults,
) -> Result<surrealdb::IndexedResults, HostError> {
    let errors = response.take_errors();
    if errors.is_empty() {
        return Ok(response);
    }
    let mut ordered: Vec<(usize, surrealdb::Error)> = errors.into_iter().collect();
    ordered.sort_by_key(|(index, _)| *index);
    let culprit = ordered
        .iter()
        .position(|(_, error)| !error.to_string().contains("not executed"))
        .unwrap_or(0);
    let (_, error) = ordered.swap_remove(culprit);
    Err(map_db_error(error))
}

/// Before a write to one record: refuse it, and undo nothing because nothing has happened yet,
/// unless the record is one the model's rules let the caller change.
fn add_record_check(
    extra: &mut Extra,
    binds: &mut Vec<(String, JsonValue)>,
    scope: guard::Scope,
    model: &str,
    what: &str,
) {
    if scope.sql.is_empty() {
        return;
    }
    extra.before.insert(
        0,
        format!(
            "IF array::len((SELECT VALUE id FROM type::record($__table, $__key) WHERE {})) = 0 \
             {{ THROW 'aether-denied: you may not {what} this `{model}` record'; }};",
            scope.sql
        ),
    );
    binds.extend(scope.binds);
}

pub(super) fn record_binds(grant: &ModelGrant, id: &str) -> Vec<(String, JsonValue)> {
    vec![
        (
            "__table".to_string(),
            JsonValue::String(grant.table.clone()),
        ),
        (
            "__key".to_string(),
            JsonValue::String(strip_table_prefix(id, &grant.table).to_string()),
        ),
    ]
}

pub(super) const RECORD_ID: &str = "[type::record($__table, $__key)]";

/// One write, ready to run: the statement, what it binds, and the audit facts about it. A single
/// command runs one plan in its own transaction; `db::transaction` runs several in one.
pub(super) struct Plan<'a> {
    pub(super) access: Access<'a>,
    pub(super) grant: &'a ModelGrant,
    pub(super) body: String,
    pub(super) ids: String,
    pub(super) binds: Vec<(String, JsonValue)>,
    pub(super) extra: Extra,
}

/// How a write differs when it is one row of a record's child field.
#[derive(Default)]
pub(super) struct Options {
    /// The link of the row that points at its record, filled in by the kernel from this SurrealQL
    /// value (the record's id, which is not known yet when both are created together).
    pub(super) inject: Option<Injection>,
    /// A write with nothing to set is fine (the kernel adds what is missing).
    pub(super) allow_empty: bool,
    /// The record's totals are brought up to date by the caller, once, after all the rows.
    pub(super) skip_parent_refresh: bool,
    /// The model's checks are run by the caller, after all the rows are written.
    pub(super) defer_checks: bool,
    /// The write puts the record back to this version (`history::restore`): its version is
    /// labelled so.
    pub(super) restore_of: Option<u64>,
    /// An update happens only while the record still holds these values (see [`UpdateRequest::expect`]).
    pub(super) expect: Option<Map<String, JsonValue>>,
}

pub(super) struct Injection {
    pub(super) field: String,
    pub(super) column: String,
    pub(super) value_sql: String,
}

/// Tell connected browsers that a model row changed (transient SSE; no plugin listeners).
fn publish_data_changed(ctx: &PluginHostContext, model: &str, op: &str, id: Option<&str>) {
    if ctx.database.is_empty() || model.is_empty() {
        return;
    }
    ctx.notifications.publish(
        &ctx.database,
        crate::notifications::HubMessage::Event(std::sync::Arc::new(
            crate::notifications::UiEvent {
                plugin: "aether".into(),
                event: "data.changed".into(),
                payload: serde_json::json!({
                    "model": model,
                    "op": op,
                    "id": id,
                }),
            },
        )),
    );
}

/// A record that reports to a parent thread (`chatter.log_to`) changed that thread: tell browsers showing the parent
/// (the employee page) so its log reloads without a refresh.
fn publish_parent_changed(ctx: &PluginHostContext, grant: &ModelGrant) {
    if let Some(log) = grant.schema.as_ref().and_then(|schema| schema.log_to.as_ref())
        && !log.model.is_empty()
    {
        publish_data_changed(ctx, &log.model, "update", None);
    }
}

fn mutate_op(operation: &str) -> Option<&'static str> {
    match operation {
        "create" => Some("create"),
        "update" => Some("update"),
        "delete" => Some("delete"),
        _ => None,
    }
}

pub(super) fn record_id_of(data: &JsonValue) -> Option<&str> {
    data.get("id").and_then(JsonValue::as_str)
}

async fn run_plan(ctx: &PluginHostContext, plan: Plan<'_>) -> Result<JsonValue, HostError> {
    let model = plan.access.model.clone();
    let operation = plan.access.operation;
    let op = mutate_op(operation);
    let grant = plan.grant;
    let rows = run_audited(
        ctx,
        plan.access,
        &plan.body,
        &plan.ids,
        plan.binds,
        plan.extra,
    )
    .await?;
    let (hidden, _) = guard::field_limits(ctx, grant).await?;
    let data = rows
        .into_iter()
        .next()
        .map(|row| guard::strip(&hidden, decode(grant, row)));
    if let Some(op) = op
        && !ctx.dry_run
    {
        let id = data.as_ref().and_then(record_id_of);
        publish_data_changed(ctx, &model, op, id);
        publish_parent_changed(ctx, grant);
        mantle_bust_row(ctx, &model, &grant.table, id);
    }
    if !ctx.dry_run
        && matches!(operation, "create" | "update")
        && let Some(record) = data.as_ref()
    {
        super::hooks::after_save(ctx, grant, &model, operation == "create", record).await;
    }
    Ok(serde_json::json!({ "ok": true, "data": data }))
}

/// A record as the plugin sees it: field names, not the ids it is stored under.
pub(super) fn decode(grant: &ModelGrant, row: JsonValue) -> JsonValue {
    match &grant.schema {
        Some(schema) => schema.decode(&row),
        None => row,
    }
}

pub async fn db_get(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::query")?;
    let req: GetRequest = parse_req(payload)?;
    if let Some(as_of) = &req.as_of {
        if !req.expand.is_empty() {
            return Err(HostError::InvalidPayload(
                "`expand` cannot be combined with `as_of`".into(),
            ));
        }
        return super::history::get_as_of(ctx, &req.model, &req.id, as_of).await;
    }
    let grant = require_model(ctx, &req.model, false)?;

    // A record the rules do not let the caller read is answered as if it were not there.
    let Some(scope) = guard::scope(ctx, grant, Operation::Read, "r").await? else {
        return Ok(serde_json::json!({ "ok": true, "data": JsonValue::Null }));
    };
    let (hidden, _) = guard::field_limits(ctx, grant).await?;
    // ACL-safe Mantle hit: unrestricted row scope, no hidden fields, no expand.
    let cacheable = req.expand.is_empty() && row_cache_safe(&scope.sql, &hidden);
    let mut _flight = None;
    if cacheable {
        if let Some(cached) = mantle_get_row(ctx, &req.model, &grant.table, &req.id) {
            audit_cached(ctx, &req.model, &grant.table, &cached).await?;
            return Ok(serde_json::json!({ "ok": true, "data": cached.data }));
        }
        // One caller fills the entry; the rest wait and find it.
        let key = format!(
            "{}|row|{}|{}",
            plugin_cache_ns(ctx, &req.model),
            req.model,
            row_cache_id(&grant.table, &req.id)
        );
        _flight = flight(ctx, &key).await;
        if _flight.is_some()
            && let Some(cached) = mantle_get_row(ctx, &req.model, &grant.table, &req.id)
        {
            audit_cached(ctx, &req.model, &grant.table, &cached).await?;
            return Ok(serde_json::json!({ "ok": true, "data": cached.data }));
        }
    }
    // Read the generation before the query: a write that lands meanwhile makes the entry stale.
    let stamp_before = table_gen(ctx, &grant.table);
    let mut binds = record_binds(grant, &req.id);
    binds.extend(scope.binds);
    let body = if scope.sql.is_empty() {
        "LET $rows = SELECT * FROM type::record($__table, $__key);".to_string()
    } else {
        format!(
            "LET $rows = SELECT * FROM type::record($__table, $__key) WHERE {};",
            scope.sql
        )
    };
    let rows = run_audited(
        ctx,
        Access {
            operation: "read",
            model: req.model.clone(),
            table: &grant.table,
        },
        &body,
        RECORD_ID,
        binds,
        Extra::default(),
    )
    .await?;
    let mut records: Vec<JsonValue> = rows
        .into_iter()
        .take(1)
        .map(|row| guard::strip(&hidden, decode(grant, row)))
        .collect();
    if let (Some(schema), false) = (&grant.schema, req.expand.is_empty()) {
        super::nested::expand(ctx, schema, &mut records, &req.expand).await?;
    }
    let data = records.into_iter().next();
    if let Some(ref row) = data {
        if req.expand.is_empty() && row_cache_safe(&scope.sql, &hidden) && !row.is_null() {
            if let Some(stamp) = stamp_before {
                let ids = record_ids_of(std::slice::from_ref(row));
                mantle_put_row(ctx, &req.model, &grant.table, &req.id, stamp, row, &ids, 1);
            }
        }
    }
    Ok(serde_json::json!({ "ok": true, "data": data }))
}

/// The `WHERE` condition for a filter over `grant`'s model, with the values it binds (the table
/// is always bound as `$__table`), narrowed by what the model's rules let the caller read. The
/// condition is empty when everything matches. `None`: the rules let the caller read nothing.
/// Also answers which fields the caller may not see.
pub(super) async fn guarded_condition(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    model: &str,
    filter: &Map<String, JsonValue>,
) -> Result<
    Option<(
        String,
        Vec<(String, JsonValue)>,
        std::collections::HashSet<String>,
    )>,
    HostError,
> {
    Ok(guarded_search(ctx, grant, model, filter).await?.map(|(condition, binds, hidden, _)| (condition, binds, hidden)))
}

/// [`guarded_condition`], and how many `search` terms of the filter are numbered for `search::score`.
async fn guarded_search(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    model: &str,
    filter: &Map<String, JsonValue>,
) -> Result<
    Option<(
        String,
        Vec<(String, JsonValue)>,
        std::collections::HashSet<String>,
        usize,
    )>,
    HostError,
> {
    let parsed = Filter::parse(filter)?;
    let (hidden, _) = guard::field_limits(ctx, grant).await?;
    guard::check_unreadable(&hidden, parsed.fields(), model)?;
    let compiled = match &grant.schema {
        Some(schema) => compile_ranked(&parsed, schema.as_ref(), "f")?,
        None => compile_ranked(&parsed, &Unchecked, "f")?,
    };
    let searches = compiled.searches.unwrap_or(0);
    let Some(scope) = guard::scope(ctx, grant, Operation::Read, "r").await? else {
        return Ok(None);
    };
    let mut binds = vec![(
        "__table".to_string(),
        JsonValue::String(grant.table.clone()),
    )];
    binds.extend(compiled.binds);
    binds.extend(scope.binds);
    let condition = match (compiled.sql.is_empty(), scope.sql.is_empty()) {
        (true, true) => String::new(),
        (false, true) => compiled.sql,
        (true, false) => scope.sql,
        (false, false) => format!("({}) AND ({})", compiled.sql, scope.sql),
    };
    Ok(Some((condition, binds, hidden, searches)))
}

#[derive(Debug, Deserialize)]
pub struct CountRequest {
    pub model: String,
    #[serde(default)]
    pub filter: Map<String, JsonValue>,
}

#[derive(Debug, Deserialize)]
pub struct SearchRequest {
    pub model: String,
    /// Free-text needle; expanded to `or` of `{ field: { like: q } }` over `fields`, or `search` for a field with a
    /// `fulltext_partial` index.
    #[serde(default)]
    pub q: Option<String>,
    /// Fields to search when `q` is set. Empty + non-empty `q` is an error.
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub filter: Map<String, JsonValue>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: Option<u32>,
    #[serde(default)]
    pub order: Option<String>,
    #[serde(default)]
    pub expand: Vec<String>,
}

/// Merge a free-text `q` into a filter as an OR of case-insensitive `like` clauses, or `search` for the fields
/// that are `partial`: a plain word index does not serve somebody who is still typing the word.
///
/// Empty / whitespace `q` leaves `filter` unchanged. Non-empty `q` with no `fields` is an error.
pub fn expand_search_filter(
    filter: Map<String, JsonValue>,
    q: Option<&str>,
    fields: &[String],
    partial: impl Fn(&str) -> bool,
) -> Result<Map<String, JsonValue>, HostError> {
    let needle = q.map(str::trim).filter(|v| !v.is_empty());
    let Some(needle) = needle else {
        return Ok(filter);
    };
    if fields.is_empty() {
        return Err(HostError::InvalidPayload(
            "db::search: `q` is set but `fields` is empty".into(),
        ));
    }
    for field in fields {
        let trimmed = field.trim();
        if trimmed.is_empty() {
            return Err(HostError::InvalidPayload(
                "db::search: empty field name in `fields`".into(),
            ));
        }
        validate_field_name(trimmed)?;
    }
    let likes: Vec<JsonValue> = fields
        .iter()
        .map(|field| {
            let name = field.trim();
            let op = if partial(name) { "search" } else { "like" };
            serde_json::json!({ name: { op: needle } })
        })
        .collect();
    if filter.is_empty() {
        return Ok(Map::from_iter([(
            "or".to_string(),
            JsonValue::Array(likes),
        )]));
    }
    let text_clause = JsonValue::Object(Map::from_iter([(
        "or".to_string(),
        JsonValue::Array(likes),
    )]));
    // AND the caller's filter with the free-text OR group.
    Ok(Map::from_iter([(
        "and".to_string(),
        JsonValue::Array(vec![JsonValue::Object(filter), text_clause]),
    )]))
}

#[derive(Debug, Deserialize)]
pub struct AggregateRequest {
    pub model: String,
    #[serde(default)]
    pub filter: Map<String, JsonValue>,
    #[serde(default)]
    pub group_by: Vec<String>,
    pub aggs: Map<String, JsonValue>,
}

/// How many records match a filter, without reading them.
pub async fn db_count(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::query")?;
    let req: CountRequest = parse_req(payload)?;
    let grant = require_model(ctx, &req.model, false)?;
    let Some((condition, binds, _)) =
        guarded_condition(ctx, grant, &req.model, &req.filter).await?
    else {
        return Ok(serde_json::json!({ "ok": true, "data": 0 }));
    };
    let mut body = String::from("LET $rows = SELECT count() AS n FROM type::table($__table)");
    if !condition.is_empty() {
        body.push_str(" WHERE ");
        body.push_str(&condition);
    }
    body.push_str(" GROUP ALL;");
    let hash = query_hash(
        &grant.table,
        &body,
        &binds,
        &std::collections::HashSet::new(),
    );
    if let Some(cached) = mantle_get_agg(ctx, &req.model, &grant.table, "count", &hash) {
        audit_cached(ctx, &req.model, &grant.table, &cached).await?;
        return Ok(serde_json::json!({ "ok": true, "data": cached.data }));
    }
    let flight_key = format!("{}|agg|{}|count|{hash}", plugin_cache_ns(ctx, &req.model), req.model);
    let _flight = flight(ctx, &flight_key).await;
    if _flight.is_some()
        && let Some(cached) = mantle_get_agg(ctx, &req.model, &grant.table, "count", &hash)
    {
        audit_cached(ctx, &req.model, &grant.table, &cached).await?;
        return Ok(serde_json::json!({ "ok": true, "data": cached.data }));
    }
    let stamp_before = table_gen(ctx, &grant.table);
    let rows = run_audited(
        ctx,
        Access {
            operation: "read",
            model: req.model.clone(),
            table: &grant.table,
        },
        &body,
        "[]",
        binds,
        Extra::default(),
    )
    .await?;
    // No matching record leaves no group at all.
    let count = rows
        .first()
        .and_then(|row| row.get("n"))
        .and_then(JsonValue::as_u64)
        .unwrap_or(0);
    if let Some(stamp) = stamp_before {
        mantle_put_agg(
            ctx,
            &req.model,
            "count",
            &hash,
            stamp,
            &JsonValue::from(count),
            rows.len(),
        );
    }
    Ok(serde_json::json!({ "ok": true, "data": count }))
}

/// Grouped figures over the records that match a filter: counts, sums, averages, minimums and
/// maximums, per value of the `group_by` fields (or one row for the whole set).
pub async fn db_aggregate(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::query")?;
    let req: AggregateRequest = parse_req(payload)?;
    let grant = require_model(ctx, &req.model, false)?;
    let Some((condition, binds, hidden)) =
        guarded_condition(ctx, grant, &req.model, &req.filter).await?
    else {
        return Ok(serde_json::json!({ "ok": true, "data": [] }));
    };
    let aggregate = Aggregate::parse(&req.group_by, &req.aggs)?;
    guard::check_unreadable(&hidden, aggregate.fields(), &req.model)?;
    let (select, group) = match &grant.schema {
        Some(schema) => aggregate.compile(schema.as_ref())?,
        None => aggregate.compile(&Unchecked)?,
    };
    let decimals = match &grant.schema {
        Some(schema) => aggregate.decimal_results(schema.as_ref()),
        None => Vec::new(),
    };
    let mut body = format!("LET $rows = SELECT {select} FROM type::table($__table)");
    if !condition.is_empty() {
        body.push_str(" WHERE ");
        body.push_str(&condition);
    }
    body.push_str(&format!(" {group} LIMIT {MAX_ROWS_PER_FIND};"));
    let hash = query_hash(&grant.table, &body, &binds, &hidden);
    if let Some(cached) = mantle_get_agg(ctx, &req.model, &grant.table, "aggregate", &hash) {
        audit_cached(ctx, &req.model, &grant.table, &cached).await?;
        return Ok(serde_json::json!({ "ok": true, "data": cached.data }));
    }
    let flight_key = format!("{}|agg|{}|aggregate|{hash}", plugin_cache_ns(ctx, &req.model), req.model);
    let _flight = flight(ctx, &flight_key).await;
    if _flight.is_some()
        && let Some(cached) = mantle_get_agg(ctx, &req.model, &grant.table, "aggregate", &hash)
    {
        audit_cached(ctx, &req.model, &grant.table, &cached).await?;
        return Ok(serde_json::json!({ "ok": true, "data": cached.data }));
    }
    let stamp_before = table_gen(ctx, &grant.table);
    let rows = run_audited(
        ctx,
        Access {
            operation: "read",
            model: req.model.clone(),
            table: &grant.table,
        },
        &body,
        "[]",
        binds,
        Extra::default(),
    )
    .await?;
    let produced = rows.len();
    let rows: Vec<JsonValue> = rows
        .into_iter()
        .map(|mut row| {
            for (name, scale) in &decimals {
                if let Some(value) = row.get(name) {
                    let shown = crate::data_model::decimal::present(value, *scale);
                    row[name.as_str()] = shown;
                }
            }
            row
        })
        .collect();
    let data = JsonValue::Array(rows);
    if let Some(stamp) = stamp_before {
        mantle_put_agg(ctx, &req.model, "aggregate", &hash, stamp, &data, produced);
    }
    Ok(serde_json::json!({ "ok": true, "data": data }))
}

pub async fn db_find(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::query")?;
    let req: FindRequest = parse_req(payload)?;
    if let Some(as_of) = &req.as_of {
        return super::history::find_as_of(ctx, &req, as_of).await;
    }
    let mut reply = find_records(ctx, payload).await?;
    if !req.expand.is_empty() {
        let grant = require_model(ctx, &req.model, false)?;
        if let Some(schema) = &grant.schema {
            let mut rows: Vec<JsonValue> = reply
                .get("data")
                .and_then(JsonValue::as_array)
                .cloned()
                .unwrap_or_default();
            super::nested::expand(ctx, schema, &mut rows, &req.expand).await?;
            reply["data"] = JsonValue::Array(rows);
        }
    }
    Ok(reply)
}

/// Faceted / free-text list helper: expand `q` over `fields`, then find + count.
///
/// Returns `{ ok: true, data: { rows, total } }`.
pub async fn db_search(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::query")?;
    let req: SearchRequest = parse_req(payload)?;
    let schema = require_model(ctx, &req.model, false)?.schema.clone();
    let partial = |field: &str| schema.as_ref().is_some_and(|schema| schema.is_fulltext_partial(field));
    let filter = expand_search_filter(req.filter, req.q.as_deref(), &req.fields, partial)?;
    // Best matches first, when every field searched can be ranked and no order was asked.
    let typed = req.q.as_deref().is_some_and(|q| !q.trim().is_empty());
    let ranked = typed && req.fields.iter().all(|field| partial(field.trim()));
    let order = req.order.or_else(|| ranked.then(|| RELEVANCE.to_string()));
    let find_payload = serde_json::json!({
        "model": req.model,
        "filter": filter,
        "limit": req.limit,
        "offset": req.offset,
        "order": order,
        "expand": req.expand,
    });
    let count_payload = serde_json::json!({
        "model": find_payload["model"],
        "filter": find_payload["filter"],
    });
    let find_reply = db_find(ctx, &find_payload).await?;
    let count_reply = db_count(ctx, &count_payload).await?;
    let rows = find_reply
        .get("data")
        .cloned()
        .unwrap_or(JsonValue::Array(vec![]));
    let total = count_reply
        .get("data")
        .cloned()
        .unwrap_or(JsonValue::from(0));
    Ok(serde_json::json!({
        "ok": true,
        "data": { "rows": rows, "total": total }
    }))
}

/// The `order` that puts the best matches of the filter's `search` terms first.
const RELEVANCE: &str = "relevance";

/// `db::find` without the rows of child fields.
pub(super) async fn find_records(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::query")?;
    let req: FindRequest = parse_req(payload)?;
    let grant = require_model(ctx, &req.model, false)?;

    if req.after.is_some() && req.order.as_deref().is_some_and(|order| order != "id") {
        return Err(HostError::InvalidPayload("`after` pages by record id; leave `order` out or give `id`".into()));
    }
    let Some((condition, mut binds, hidden, searches)) =
        guarded_search(ctx, grant, &req.model, &req.filter).await?
    else {
        return Ok(serde_json::json!({ "ok": true, "data": [] }));
    };
    // The database starts reading a range at its first record. Compared in the condition instead, the id is
    // checked on every record of the table.
    let from = match &req.after {
        Some(after) => {
            binds.push(("__after".into(), JsonValue::String(strip_table_prefix(after, &grant.table).to_string())));
            "type::record($__table, $__after>..)"
        }
        None => "type::table($__table)",
    };
    // A model with a field of that name is sorted by the field.
    let ranked = req.order.as_deref() == Some(RELEVANCE)
        && !grant.schema.as_ref().is_some_and(|schema| schema.column_id(RELEVANCE).is_ok());
    if ranked && !Filter::parse(&req.filter)?.searches() {
        return Err(HostError::InvalidPayload("`order: relevance` needs a `search` in the filter".into()));
    }
    let score: Vec<String> = (1..=searches).map(|n| format!("search::score({n})")).collect();
    let mut body = match ranked && searches > 0 {
        true => format!("LET $rows = SELECT *, {} AS _score FROM {from}", score.join(" + ")),
        false => format!("LET $rows = SELECT * FROM {from}"),
    };
    if !condition.is_empty() {
        body.push_str(" WHERE ");
        body.push_str(&condition);
    }
    if ranked {
        // By id between equals, so pages do not overlap.
        body.push_str(if searches > 0 { " ORDER BY _score DESC, id" } else { " ORDER BY id" });
    } else if let Some(order) = req.order.as_ref().filter(|_| req.after.is_none()) {
        // A range is read in id order already; asked to sort it, the database reads all of it first.
        // A leading `-` sorts the other way (`-rate_date`: newest first).
        let (name, direction) = match order.strip_prefix('-') {
            Some(name) => (name, " DESC"),
            None => (order.as_str(), ""),
        };
        guard::check_unreadable(&hidden, [name], &req.model)?;
        // `id` is the record id, not a model field. Lists sort `-id` for newest first.
        let column = if name == "id" {
            "id".to_string()
        } else {
            match &grant.schema {
                Some(schema) => schema.column_id(name)?.to_string(),
                None => name.to_string(),
            }
        };
        validate_field_name(&column)?;
        body.push_str(&format!(" ORDER BY {column}{direction}"));
    }
    let limit = req
        .limit
        .map_or(MAX_ROWS_PER_FIND, |limit| limit.min(MAX_ROWS_PER_FIND));
    body.push_str(&format!(" LIMIT {limit}"));
    if let Some(offset) = req.offset {
        body.push_str(&format!(" START {offset}"));
    }
    body.push(';');

    let hash = query_hash(&grant.table, &body, &binds, &hidden);
    if let Some(cached) = mantle_get_list(ctx, &req.model, &grant.table, &hash) {
        audit_cached(ctx, &req.model, &grant.table, &cached).await?;
        return Ok(serde_json::json!({ "ok": true, "data": cached.data }));
    }
    let flight_key = format!("{}|list|{}|{hash}", plugin_cache_ns(ctx, &req.model), req.model);
    let _flight = flight(ctx, &flight_key).await;
    if _flight.is_some()
        && let Some(cached) = mantle_get_list(ctx, &req.model, &grant.table, &hash)
    {
        audit_cached(ctx, &req.model, &grant.table, &cached).await?;
        return Ok(serde_json::json!({ "ok": true, "data": cached.data }));
    }
    let stamp_before = table_gen(ctx, &grant.table);

    let rows = run_audited(
        ctx,
        Access {
            operation: "read",
            model: req.model.clone(),
            table: &grant.table,
        },
        &body,
        "$rows.id",
        binds,
        Extra::default(),
    )
    .await?;
    let rows: Vec<JsonValue> = rows
        .into_iter()
        .map(|row| guard::strip(&hidden, decode(grant, row)))
        .collect();
    let ids = record_ids_of(&rows);
    let n = rows.len();
    let data = JsonValue::Array(rows);
    if let Some(stamp) = stamp_before {
        mantle_put_list(ctx, &req.model, &hash, stamp, &data, &ids, n);
    }
    Ok(serde_json::json!({ "ok": true, "data": data }))
}

pub async fn db_create(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::mutate")?;
    let req: CreateRequest = parse_req(payload)?;
    if let Some(reply) = super::nested::create(ctx, &req).await? {
        return Ok(reply);
    }
    run_plan(
        ctx,
        plan_create_with(ctx, req.model, req.data, Options::default()).await?,
    )
    .await
}

/// Create the record, or update the one that has these `key` values. Payload:
/// `{ "model", "key": { field: value, … }, "data": { … } }`. The key fields are written on create
/// (and never changed on update). The write is an ordinary `db::create` or `db::update`, so rules,
/// checks, audit and chatter all apply; two callers racing to create the same key are stopped by
/// a unique index (or `unique_when`) on it, as for any create. More than one record with the key
/// is refused rather than guessed. The reply is the write's, with `created: true | false`.
pub async fn db_upsert(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::mutate")?;
    ctx.require_cap("db::query")?;
    let model = payload
        .get("model")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| HostError::InvalidPayload("`model` is required".into()))?;
    let key = payload
        .get("key")
        .and_then(JsonValue::as_object)
        .filter(|k| !k.is_empty() && k.len() <= 8)
        .ok_or_else(|| HostError::InvalidPayload("`key` is 1 to 8 fields".into()))?;
    let data = match payload.get("data") {
        Some(JsonValue::Object(map)) => map.clone(),
        None | Some(JsonValue::Null) => Map::new(),
        _ => return Err(HostError::InvalidPayload("`data` must be an object".into())),
    };
    let found = find_records(
        ctx,
        &serde_json::json!({ "model": model, "filter": key, "limit": 2 }),
    )
    .await?;
    let rows = found
        .get("data")
        .and_then(JsonValue::as_array)
        .cloned()
        .unwrap_or_default();
    let mut reply = match rows.as_slice() {
        [] => {
            let mut full = data;
            for (name, value) in key {
                full.insert(name.clone(), value.clone());
            }
            let mut reply =
                db_create(ctx, &serde_json::json!({ "model": model, "data": full })).await?;
            reply["created"] = JsonValue::Bool(true);
            reply
        }
        [row] => {
            let id = record_id_of(row)
                .ok_or_else(|| HostError::InvalidPayload("the record has no id".into()))?
                .to_string();
            let mut changes = data;
            for name in key.keys() {
                changes.remove(name);
            }
            let mut reply = if changes.is_empty() {
                serde_json::json!({ "ok": true, "data": row })
            } else {
                db_update(ctx, &serde_json::json!({ "model": model, "id": id, "data": changes })).await?
            };
            reply["created"] = JsonValue::Bool(false);
            reply
        }
        _ => {
            return Err(HostError::InvalidPayload(format!(
                "more than one `{model}` record has that key; it is not unique"
            )))
        }
    };
    if reply.get("ok").is_none() {
        reply["ok"] = JsonValue::Bool(true);
    }
    Ok(reply)
}

async fn plan_create<'a>(
    ctx: &'a PluginHostContext,
    payload: &JsonValue,
) -> Result<Plan<'a>, HostError> {
    let req: CreateRequest = parse_req(payload)?;
    plan_create_with(ctx, req.model, req.data, Options::default()).await
}

/// Check that the records `values` links to exist. A model kept in the organization's database whose links stay there
/// is checked in the write's own transaction; one kept elsewhere (a company's database, the platform's shared one), or
/// linking a shared model, is checked before the write, in each database the target may be in.
async fn check_links(
    ctx: &PluginHostContext,
    schema: &crate::data_model::ModelSchema,
    model: &str,
    values: &Map<String, JsonValue>,
    binds: &mut Vec<(String, JsonValue)>,
    extra: &mut Extra,
) -> Result<(), HostError> {
    let links_shared = schema.links.iter().any(|link| {
        ctx.models
            .values()
            .any(|grant| grant.table == link.table && grant.schema.as_ref().is_some_and(|target| target.shared))
    });
    if schema.scope.is_none() && !schema.shared && !links_shared {
        super::graph::link_checks(schema, values, binds, extra);
        return Ok(());
    }
    let mut places = vec![db_for_model(ctx, model).await?, ctx.db.clone()];
    if links_shared {
        places.push(shared_db(ctx).await?);
    }
    super::graph::check_links_across(schema, values, &places).await
}

/// The platform's database of the records every organization shares.
async fn shared_db(ctx: &PluginHostContext) -> Result<crate::databases::Db, HostError> {
    ctx.services()?
        .databases
        .as_ref()
        .ok_or_else(|| HostError::Message("this call has no databases attached".into()))?
        .shared()
        .await
        .map_err(HostError::Db)
}

/// [`db_for_model`] for a caller that knows only the table (the model of a record's history rows).
pub(super) async fn db_for_table(ctx: &PluginHostContext, table: &str) -> Result<crate::databases::Db, HostError> {
    match ctx.models.values().find(|grant| grant.table == table) {
        Some(grant) => db_for_model(ctx, &grant.name).await,
        None => Ok(ctx.db.clone()),
    }
}

/// The database `model`'s records live in: the current company's for a model kept per company (a plugin's `[data]`
/// names a scope), the organization's for any other. A company model with no company selected is refused: there is
/// nowhere to read from or write to.
pub(super) async fn db_for_model(ctx: &PluginHostContext, model: &str) -> Result<crate::databases::Db, HostError> {
    let schema = ctx.models.get(model).and_then(|grant| grant.schema.as_ref());
    if schema.is_some_and(|schema| schema.shared) {
        return shared_db(ctx).await;
    }
    let Some(scope) = schema.and_then(|schema| schema.scope.as_deref()) else {
        return Ok(ctx.db.clone());
    };
    let key = guard::current_scope(ctx, scope).await?.ok_or_else(|| {
        HostError::Message(format!("`{model}` is kept per company and no company is selected: choose the company to work in"))
    })?;
    let databases = ctx
        .services()?
        .databases
        .as_ref()
        .ok_or_else(|| HostError::Message("this call has no databases attached".into()))?;
    databases.company(&ctx.database, &key).await.map_err(HostError::Db)
}

pub(super) async fn plan_create_with<'a>(
    ctx: &'a PluginHostContext,
    model: String,
    mut given: Map<String, JsonValue>,
    options: Options,
) -> Result<Plan<'a>, HostError> {
    ctx.require_cap("db::mutate")?;
    let grant = require_model(ctx, &model, true)?;
    // The organization's save hooks first: what they set is checked like the caller's own values.
    super::hooks::before_save(ctx, grant, &model, None, &mut given).await?;
    if given.is_empty() && !options.allow_empty {
        return Err(HostError::InvalidPayload("data must not be empty".into()));
    }
    let (_, locked) = guard::field_limits(ctx, grant).await?;
    guard::check_locked(&locked, given.keys(), &model)?;
    let scope = guard::scope(ctx, grant, Operation::Create, "d8")
        .await?
        .ok_or_else(|| guard::denied(&model, "create"))?;
    // Checked against the model and keyed by field id, or (without one) as given.
    let data = match (&grant.schema, &options.inject) {
        (Some(schema), Some(inject)) => schema.encode_create_row(&given, &inject.field)?,
        (Some(schema), None) => schema.encode_create(&given)?,
        (None, _) => given,
    };
    for key in data.keys() {
        validate_field_name(key)?;
    }

    let mut binds = vec![
        (
            "__table".to_string(),
            JsonValue::String(grant.table.clone()),
        ),
        ("__data".to_string(), JsonValue::Object(data.clone())),
    ];
    let mut extra = chatter_extra(grant, "create")?;
    let mut content = "$__data".to_string();
    if let Some(schema) = &grant.schema {
        super::graph::create_extra(schema, &data, &mut binds, &mut extra);
        check_links(ctx, schema, &model, &data, &mut binds, &mut extra).await?;
        let injected = options
            .inject
            .as_ref()
            .map(|i| (i.column.as_str(), i.value_sql.as_str()));
        content =
            super::integrity::create_content(schema, &data, injected, &mut binds, &mut extra)?;
        // A record of a model kept per person belongs to whoever makes it.
        if schema.owned
            && let crate::access::audit::Actor::User(user) = &ctx.audit.actor
        {
            binds.push(("__owner".to_string(), JsonValue::String(user.clone())));
            content = format!(
                "object::from_entries(array::concat(object::entries({content}), [['{}', $__owner]]))",
                crate::data_model::OWNER_COLUMN
            );
        }
        super::integrity::derived_fields(schema, &mut extra)?;
        if !options.defer_checks {
            super::integrity::model_checks(schema, "$rows", &mut binds, &mut extra)?;
        }
        if !options.skip_parent_refresh {
            super::integrity::refresh_parents(schema, &mut extra)?;
        }
    }
    let only_approved = guard::approval_targets(grant);
    if let (false, Some(schema), Some(workflow)) =
        (only_approved.is_empty(), &grant.schema, grant.rules.as_ref().and_then(|rules| rules.workflow.as_ref()))
    {
        // Nobody creates a record in a state only an approval reaches, administrators included.
        let column = schema.column_id(&workflow.field)?;
        validate_field_name(column)?;
        extra.after.push(format!(
            "IF array::len((SELECT VALUE id FROM $rows[0].id WHERE {column} IN $d30015)) > 0 {{ THROW $d30016; }};"
        ));
        binds.push((
            "d30016".to_string(),
            JsonValue::String(format!("aether-denied: a new `{model}` record cannot start in a state only an approval reaches")),
        ));
        binds.push(("d30015".to_string(), JsonValue::Array(only_approved.into_iter().map(JsonValue::String).collect())));
    }
    if let (Some((field, states)), Some(schema)) =
        (guard::workflow_initial(ctx, grant).await?, &grant.schema)
    {
        let column = schema.column_id(&field)?;
        validate_field_name(column)?;
        extra.after.push(format!(
            "IF array::len((SELECT VALUE id FROM $rows[0].id WHERE {column} IN $d30010)) = 0 {{ THROW $d30011; }};"
        ));
        binds.push((
            "d30011".to_string(),
            JsonValue::String(format!(
                "aether-denied: a new `{model}` record starts as {}",
                states.join(" or ")
            )),
        ));
        binds.push((
            "d30010".to_string(),
            JsonValue::Array(states.into_iter().map(JsonValue::String).collect()),
        ));
    }
    if !scope.sql.is_empty() {
        // The new record must be one the rules let this person create; if not, the whole write is undone.
        extra.after.push(format!(
            "IF array::len((SELECT VALUE id FROM $rows[0].id WHERE {})) = 0 {{ THROW 'aether-denied: you may not create `{}` records like this'; }};",
            scope.sql, model
        ));
        binds.extend(scope.binds);
    }
    super::outbox::add(ctx, grant, "create", &mut extra, &mut binds).await?;
    Ok(Plan {
        access: Access {
            operation: "create",
            model: model,
            table: &grant.table,
        },
        grant,
        body: format!("LET $rows = (CREATE type::table($__table) CONTENT {content} RETURN AFTER);"),
        ids: "$rows.id".into(),
        binds,
        extra,
    })
}

pub async fn db_update(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::mutate")?;
    let req: UpdateRequest = parse_req(payload)?;
    if let Some(reply) = super::nested::update(ctx, &req).await? {
        bust_model_row(ctx, &req.model, &req.id);
        return Ok(reply);
    }
    let model = req.model.clone();
    let id = req.id.clone();
    let out = run_plan(
        ctx,
        plan_update_with(ctx, req.model, req.id, req.data, Options::default()).await?,
    )
    .await?;
    // The returned row id and the id the caller passed can differ (`key` vs `table:key`).
    bust_model_row(ctx, &model, &id);
    Ok(out)
}

/// Put a record back to the values of an earlier version: an ordinary update (checks, workflow,
/// field and record rules all apply), whose version is labelled a restore.
pub(super) async fn restore_write(
    ctx: &PluginHostContext,
    model: String,
    id: String,
    data: Map<String, JsonValue>,
    from_seq: u64,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::mutate")?;
    let options = Options {
        restore_of: Some(from_seq),
        ..Options::default()
    };
    let out = run_plan(
        ctx,
        plan_update_with(ctx, model.clone(), id.clone(), data, options).await?,
    )
    .await?;
    bust_model_row(ctx, &model, &id);
    Ok(out)
}

async fn plan_update<'a>(
    ctx: &'a PluginHostContext,
    payload: &JsonValue,
) -> Result<Plan<'a>, HostError> {
    let req: UpdateRequest = parse_req(payload)?;
    let options = Options { expect: req.expect, ..Options::default() };
    plan_update_with(ctx, req.model, req.id, req.data, options).await
}

/// The guard of an update with `expect`: refuse it, in the same transaction and before the change, unless the
/// record still holds every expected value.
fn expect_unchanged(
    schema: Option<&crate::data_model::ModelSchema>,
    expect: &Map<String, JsonValue>,
    model: &str,
    binds: &mut Vec<(String, JsonValue)>,
    extra: &mut Extra,
) -> Result<(), HostError> {
    if expect.is_empty() {
        return Ok(());
    }
    // Stored the way a write stores them, so a value read from the record compares equal to what is there.
    let (set, clear) = match schema {
        Some(schema) => schema.encode_update(expect)?,
        None => {
            let mut set = Map::new();
            let mut clear = Vec::new();
            for (key, value) in expect {
                if value.is_null() {
                    clear.push(key.clone());
                } else {
                    set.insert(key.clone(), value.clone());
                }
            }
            (set, clear)
        }
    };
    let mut terms = Vec::new();
    for (index, (column, value)) in set.into_iter().enumerate() {
        validate_field_name(&column)?;
        terms.push(format!("{column} = $ex{index}"));
        binds.push((format!("ex{index}"), value));
    }
    for column in &clear {
        validate_field_name(column)?;
        terms.push(format!("{column} = NONE"));
    }
    extra.before.push(format!(
        "IF array::len((SELECT VALUE id FROM type::record($__table, $__key) WHERE {})) = 0 {{ THROW $ex_changed; }};",
        terms.join(" AND ")
    ));
    binds.push((
        "ex_changed".to_string(),
        JsonValue::String(format!("aether: the `{model}` record changed since it was read; read it again and retry")),
    ));
    Ok(())
}

pub(super) async fn plan_update_with<'a>(
    ctx: &'a PluginHostContext,
    model: String,
    id: String,
    mut data: Map<String, JsonValue>,
    options: Options,
) -> Result<Plan<'a>, HostError> {
    ctx.require_cap("db::mutate")?;
    let grant = require_model(ctx, &model, true)?;
    // The organization's save hooks first: what they set is checked like the caller's own values.
    super::hooks::before_save(ctx, grant, &model, Some(&id), &mut data).await?;
    let (_, locked) = guard::field_limits(ctx, grant).await?;
    guard::check_locked(&locked, data.keys(), &model)?;
    let scope = guard::scope(ctx, grant, Operation::Write, "d8")
        .await?
        .ok_or_else(|| guard::denied(&model, "change"))?;
    let mut binds = record_binds(grant, &id);
    let mut extra = chatter_extra(grant, "update")?;
    if let Some(from) = options.restore_of {
        extra.mark_restore(from);
    }
    add_record_check(&mut extra, &mut binds, scope, &model, "change");
    if let Some(expect) = &options.expect {
        expect_unchanged(grant.schema.as_deref(), expect, &model, &mut binds, &mut extra)?;
    }
    let body = match &grant.schema {
        Some(schema) => {
            // One statement that sets the changed columns (by id) and clears the ones set to null.
            let (set, clear) = schema.encode_update(&data)?;
            workflow_move(
                ctx, grant, schema, &set, &clear, &model, &mut binds, &mut extra,
            )
            .await?;
            super::graph::update_extra(schema, &set, &clear, &mut binds, &mut extra);
            check_links(ctx, schema, &model, &set, &mut binds, &mut extra).await?;
            super::integrity::derived_fields(schema, &mut extra)?;
            if !options.defer_checks {
                super::integrity::model_checks(schema, "$rows", &mut binds, &mut extra)?;
            }
            if !options.skip_parent_refresh {
                super::integrity::refresh_parents(schema, &mut extra)?;
            }
            if !schema.dependents.is_empty() {
                let touched: Vec<&str> = set
                    .iter()
                    .map(|(column, _)| column.as_str())
                    .chain(clear.iter().map(|c| c.as_str()))
                    .collect();
                super::integrity::propagate_copies(schema, &touched, &mut extra)?;
            }
            let mut assignments =
                super::integrity::assign_on_update(schema, &set, &mut binds, &mut extra)?;
            for (index, (column, value)) in set.into_iter().enumerate() {
                validate_field_name(&column)?;
                assignments.push(format!("{column} = $d{index}"));
                binds.push((format!("d{index}"), value));
            }
            for column in &clear {
                validate_field_name(column)?;
                assignments.push(format!("{column} = NONE"));
            }
            let clause = if assignments.is_empty() {
                String::new()
            } else {
                format!(" SET {}", assignments.join(", "))
            };
            format!("LET $rows = (UPDATE type::record($__table, $__key){clause} RETURN AFTER);")
        }
        None => {
            for key in data.keys() {
                validate_field_name(key)?;
            }
            binds.push(("__data".to_string(), JsonValue::Object(data)));
            "LET $rows = (UPDATE type::record($__table, $__key) MERGE $__data RETURN AFTER);"
                .to_string()
        }
    };
    super::outbox::add(ctx, grant, "update", &mut extra, &mut binds).await?;
    Ok(Plan {
        access: Access {
            operation: "update",
            model: model,
            table: &grant.table,
        },
        grant,
        body,
        ids: RECORD_ID.into(),
        binds,
        extra,
    })
}

/// A write that sets the workflow field is a move: refused unless a transition the caller may make
/// leads to the new state from the record's state as it is now (checked in the write's own
/// transaction, before the change).
#[allow(clippy::too_many_arguments)]
async fn workflow_move(
    ctx: &PluginHostContext,
    grant: &ModelGrant,
    schema: &crate::data_model::ModelSchema,
    set: &Map<String, JsonValue>,
    clear: &[String],
    model: &str,
    binds: &mut Vec<(String, JsonValue)>,
    extra: &mut Extra,
) -> Result<(), HostError> {
    let Some(workflow) = grant
        .rules
        .as_ref()
        .and_then(|rules| rules.workflow.as_ref())
    else {
        return Ok(());
    };
    let column = schema.column_id(&workflow.field)?.to_string();
    let refuse =
        |to: &str| HostError::Denied(format!("you may not move this `{model}` record to `{to}`"));
    if clear.contains(&column) {
        return match guard::workflow_scope(ctx, grant, "", "d9").await? {
            Some(scope) if scope.sql.is_empty() => Ok(()),
            _ => Err(refuse("(nothing)")),
        };
    }
    let Some(to) = set.get(&column).and_then(JsonValue::as_str) else {
        return Ok(());
    };
    // Checked before anyone's exemption: administrators and the kernel's jobs are held to it too.
    if let Some(scope) = guard::approval_scope(grant, ctx, to, "d9a")? {
        extra.before.push(format!(
            "IF array::len((SELECT VALUE id FROM type::record($__table, $__key) WHERE {})) = 0 {{ THROW $d30013; }};",
            scope.sql
        ));
        binds.extend(scope.binds);
        binds.push((
            "d30013".to_string(),
            JsonValue::String(format!(
                "aether-denied: a `{model}` record moves to `{to}` only through its approval: request approval instead"
            )),
        ));
        return Ok(());
    }
    let Some(scope) = guard::workflow_scope(ctx, grant, to, "d9").await? else {
        return Err(refuse(to));
    };
    if scope.sql.is_empty() {
        return Ok(());
    }
    extra.before.push(format!(
        "IF array::len((SELECT VALUE id FROM type::record($__table, $__key) WHERE {})) = 0 {{ THROW $d30012; }};",
        scope.sql
    ));
    binds.extend(scope.binds);
    binds.push((
        "d30012".to_string(),
        JsonValue::String(format!(
            "aether-denied: you may not move this `{model}` record to `{to}` from its state now"
        )),
    ));
    Ok(())
}

/// Add to a number field in place. The addition happens in the database, in one statement, so two
/// callers incrementing at once both count: use it for counters and sequences, never read, add and
/// write back.
pub async fn db_increment(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    run_plan(ctx, plan_increment(ctx, payload).await?).await
}

async fn plan_increment<'a>(
    ctx: &'a PluginHostContext,
    payload: &JsonValue,
) -> Result<Plan<'a>, HostError> {
    ctx.require_cap("db::mutate")?;
    let req: IncrementRequest = parse_req(payload)?;
    let grant = require_model(ctx, &req.model, true)?;
    let (column, by) = match &grant.schema {
        Some(schema) => (
            schema.numeric_column(&req.field)?.to_string(),
            schema.increment_by(&req.field, &req.by)?,
        ),
        None => (req.field.clone(), req.by.clone()),
    };
    let number = by.as_f64().filter(|n| n.is_finite());
    let Some(number) = number else {
        return Err(HostError::InvalidPayload(
            "`by` must be a finite number".into(),
        ));
    };
    validate_field_name(&column)?;
    let (_, locked) = guard::field_limits(ctx, grant).await?;
    guard::check_locked(&locked, [&req.field], &req.model)?;
    let scope = guard::scope(ctx, grant, Operation::Write, "d8")
        .await?
        .ok_or_else(|| guard::denied(&req.model, "change"))?;
    let mut binds = record_binds(grant, &req.id);
    // A whole `by` stays a whole number in the database.
    let by = if number.fract() == 0.0 && number.abs() < 9e15 {
        JsonValue::from(number as i64)
    } else {
        JsonValue::from(number)
    };
    binds.push(("__by".to_string(), by));
    let body = format!(
        "LET $rows = (UPDATE type::record($__table, $__key) SET {column} = ({column} ?? 0) + $__by RETURN AFTER);"
    );
    let mut extra = chatter_extra(grant, "update")?;
    add_record_check(&mut extra, &mut binds, scope, &req.model, "change");
    super::outbox::add(ctx, grant, "update", &mut extra, &mut binds).await?;
    Ok(Plan {
        access: Access {
            operation: "update",
            model: req.model,
            table: &grant.table,
        },
        grant,
        body,
        ids: RECORD_ID.into(),
        binds,
        extra,
    })
}

pub async fn db_delete(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::mutate")?;
    let req: DeleteRequest = parse_req(payload)?;
    if let Some(reply) = super::nested::delete(ctx, &req).await? {
        bust_model_row(ctx, &req.model, &req.id);
        return Ok(reply);
    }
    let model = req.model.clone();
    let id = req.id.clone();
    let out = run_plan(
        ctx,
        plan_delete_with(ctx, req.model, req.id, Options::default()).await?,
    )
    .await?;
    bust_model_row(ctx, &model, &id);
    Ok(out)
}

async fn plan_delete<'a>(
    ctx: &'a PluginHostContext,
    payload: &JsonValue,
) -> Result<Plan<'a>, HostError> {
    let req: DeleteRequest = parse_req(payload)?;
    plan_delete_with(ctx, req.model, req.id, Options::default()).await
}

pub(super) async fn plan_delete_with<'a>(
    ctx: &'a PluginHostContext,
    model: String,
    id: String,
    options: Options,
) -> Result<Plan<'a>, HostError> {
    ctx.require_cap("db::mutate")?;
    let grant = require_model(ctx, &model, true)?;
    let scope = guard::scope(ctx, grant, Operation::Delete, "d8")
        .await?
        .ok_or_else(|| guard::denied(&model, "delete"))?;
    let mut binds = record_binds(grant, &id);
    let mut extra = chatter_extra(grant, "delete")?;
    if let Some(schema) = &grant.schema {
        super::graph::delete_extra(schema, &mut extra);
        if !options.skip_parent_refresh {
            super::integrity::refresh_parents(schema, &mut extra)?;
        }
    }
    add_record_check(&mut extra, &mut binds, scope, &model, "delete");
    super::outbox::add(ctx, grant, "delete", &mut extra, &mut binds).await?;
    Ok(Plan {
        access: Access {
            operation: "delete",
            model: model,
            table: &grant.table,
        },
        grant,
        body: "LET $rows = (DELETE type::record($__table, $__key) RETURN BEFORE);".into(),
        ids: RECORD_ID.into(),
        binds,
        extra,
    })
}

/// Most writes one `db::transaction` may hold. Each write is a handful of statements in one query, so a
/// batch job can write a few hundred rows (one per person) and its report together.
pub const MAX_TRANSACTION_OPS: usize = 500;

/// Variables each write declares for itself. In a transaction every write gets its own copy
/// (`$rows_0`, `$rows_1`, …) so one cannot overwrite another's.
const PER_WRITE_VARIABLES: &[&str] = &[
    "__ob_b",
    "__ob_a",
    "__ob_changed",
    "rows",
    "__table",
    "__key",
    "__data",
    "__by",
    "__before",
    "__changed",
    "__hv_a",
    "__hv_b",
    "__hv_keys",
    "__hv_changed",
    "__hv_last",
    "__audit_model",
    "__audit_table",
    "__audit_operation",
];

fn is_per_write(name: &str) -> bool {
    let numbered = |prefix: &str| {
        name.len() > prefix.len()
            && name.starts_with(prefix)
            && name[prefix.len()..].bytes().all(|byte| byte.is_ascii_digit())
    };
    // `$ex0`… and `$ex_changed` are an update's `expect` guard: two guarded writes in one transaction
    // must not share them.
    PER_WRITE_VARIABLES.contains(&name) || name == "ex_changed" || numbered("d") || numbered("ex")
}

/// `text` with every per-write variable (`$rows`, `$__table`, `$d0`, …) renamed by `suffix`.
fn rename_variables(text: &str, suffix: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(dollar) = rest.find('$') {
        out.push_str(&rest[..=dollar]);
        rest = &rest[dollar + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let (name, tail) = rest.split_at(end);
        out.push_str(name);
        if is_per_write(name) {
            out.push_str(suffix);
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// Several writes, applied together or not at all. Payload:
/// `{ "ops": [ { "op": "create" | "update" | "delete" | "increment", "model": …, … }, … ] }`
/// where each entry has the fields the single command takes. Every write is checked against the
/// plugin's capabilities and model grants exactly as when sent alone, and each leaves its own
/// audit row (and chatter entries), all inside the one transaction. The answer's `data` lists
/// each write's record, in order; with `"quiet": true` it is only `{ written }`.
pub async fn db_transaction(
    ctx: &PluginHostContext,
    payload: &JsonValue,
) -> Result<JsonValue, HostError> {
    ctx.require_cap("db::transaction")?;
    let ops = payload
        .get("ops")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| HostError::InvalidPayload("`ops` must be a list of writes".into()))?;
    if ops.is_empty() || ops.len() > MAX_TRANSACTION_OPS {
        return Err(HostError::InvalidPayload(format!(
            "a transaction holds 1 to {MAX_TRANSACTION_OPS} writes, not {}",
            ops.len()
        )));
    }

    let mut plans = Vec::with_capacity(ops.len());
    for (index, op) in ops.iter().enumerate() {
        let name = op.get("op").and_then(JsonValue::as_str).unwrap_or_default();
        let plan = match name {
            "create" => plan_create(ctx, op).await,
            "update" => plan_update(ctx, op).await,
            "delete" => plan_delete(ctx, op).await,
            "increment" => plan_increment(ctx, op).await,
            other => Err(HostError::InvalidPayload(format!(
                "write {index}: `op` must be create, update, delete or increment, not `{other}`"
            ))),
        }
        .map_err(|error| match error {
            HostError::InvalidPayload(message) => {
                HostError::InvalidPayload(format!("write {index}: {message}"))
            }
            other => other,
        })?;
        plans.push(plan);
    }

    let data = run_composed(ctx, &plans).await?;
    // `quiet`: the caller does not want the records back (a batch writing hundreds of rows), only how many.
    if payload.get("quiet").and_then(JsonValue::as_bool) == Some(true) {
        return Ok(serde_json::json!({ "ok": true, "data": { "written": data.len() } }));
    }
    Ok(serde_json::json!({ "ok": true, "data": data }))
}

/// Run several writes in one transaction, each with its own copy of the per-write variables, and
/// answer each write's record (or null), decoded as the plugin sees it.
pub(super) async fn run_composed(
    ctx: &PluginHostContext,
    plans: &[Plan<'_>],
) -> Result<Vec<JsonValue>, HostError> {
    let mut hiddens = Vec::with_capacity(plans.len());
    for plan in plans {
        hiddens.push(guard::field_limits(ctx, plan.grant).await?.0);
    }
    let mut statements = String::from("BEGIN TRANSACTION;\n");
    let mut binds: Vec<(String, JsonValue)> = Vec::new();
    let mut statement_count = 1; // BEGIN
    let mut returned = Vec::with_capacity(plans.len());
    for (index, plan) in plans.iter().enumerate() {
        let suffix = format!("_{index}");
        let before = rename_variables(&plan.extra.before_text(), &suffix);
        let after = rename_variables(&plan.extra.after_text(), &suffix);
        let body = rename_variables(&plan.body, &suffix);
        let ids = rename_variables(&plan.ids, &suffix);
        statements.push_str(&format!(
            "{before}\n{body}\n\
             CREATE data_access SET request_id = $__audit_request, actor_type = $__audit_actor_type, \
             actor_id = $__audit_actor_id,
             on_behalf_of = $__audit_on_behalf_of, plugin = $__audit_plugin, function_name = $__audit_function, \
             model = $__audit_model{suffix}, table_name = $__audit_table{suffix}, \
             operation = $__audit_operation{suffix}, record_ids = {ids}, \
             record_count = array::len($rows{suffix}), ip = $__audit_ip;\n{after}\n"
        ));
        statement_count += plan.extra.statements() + 2;
        returned.push(format!("$rows{suffix}"));
        for (name, value) in &plan.binds {
            let name = if is_per_write(name) {
                format!("{name}{suffix}")
            } else {
                name.clone()
            };
            binds.push((name, value.clone()));
        }
        binds.push((
            format!("__audit_model{suffix}"),
            JsonValue::String(plan.access.model.clone()),
        ));
        binds.push((
            format!("__audit_table{suffix}"),
            JsonValue::String(plan.access.table.to_string()),
        ));
        binds.push((
            format!("__audit_operation{suffix}"),
            JsonValue::String(plan.access.operation.to_string()),
        ));
    }
    statements.push_str(&format!(
        "RETURN [{}];\n{}",
        returned.join(", "),
        end_of_transaction(ctx.dry_run)
    ));

    // One transaction is in one database: writes to company models and to organization models, or to two companies,
    // cannot be made together.
    let db = db_for_model(ctx, &plans[0].access.model).await?;
    for plan in &plans[1..] {
        if !std::sync::Arc::ptr_eq(&db, &db_for_model(ctx, &plan.access.model).await?) {
            return Err(HostError::InvalidPayload(
                "a transaction cannot write models kept in different databases (a company's and the organization's, or two companies')"
                    .into(),
            ));
        }
    }
    let mut query = db
        .query(statements)
        .bind(("__audit_request", ctx.audit.request_id.clone()))
        .bind(("__audit_actor_type", ctx.audit.actor.kind().to_string()))
        .bind(("__audit_actor_id", ctx.audit.actor.id().map(str::to_string)))
        .bind(("__audit_on_behalf_of", ctx.audit.actor.on_behalf_of().map(str::to_string)))
        .bind(("__audit_plugin", ctx.plugin_name.clone()))
        .bind(("__audit_function", ctx.function.clone()))
        .bind(("__audit_ip", ctx.audit.ip.clone()))
        .bind((
            "__cm_author",
            ctx.audit.actor.id().unwrap_or("system").to_string(),
        ));
    for (name, value) in binds {
        query = query.bind((name, value));
    }
    let response = query.await.map_err(map_db_error)?;
    if ctx.dry_run {
        checked_dry(response)?;
        return Ok(vec![JsonValue::Null; plans.len()]);
    }
    let mut response = checked(response)?;
    let results: Vec<Vec<JsonValue>> = response.take(statement_count)?;
    let data: Vec<JsonValue> = results
        .into_iter()
        .zip(plans)
        .zip(&hiddens)
        .map(|((rows, plan), hidden)| {
            rows.into_iter().next().map_or(JsonValue::Null, |row| {
                guard::strip(hidden, decode(plan.grant, row))
            })
        })
        .collect();
    for (plan, row) in plans.iter().zip(&data) {
        if let Some(op) = mutate_op(plan.access.operation) {
            let id = if row.is_null() {
                None
            } else {
                record_id_of(row)
            };
            publish_data_changed(ctx, &plan.access.model, op, id);
            publish_parent_changed(ctx, plan.grant);
            mantle_bust_row(ctx, &plan.access.model, plan.access.table, id);
        }
    }
    // After the transaction is kept: each written record's after_save hooks, in write order.
    for (plan, row) in plans.iter().zip(&data) {
        let operation = plan.access.operation;
        if matches!(operation, "create" | "update") && !row.is_null() {
            super::hooks::after_save(ctx, plan.grant, &plan.access.model, operation == "create", row).await;
        }
    }
    Ok(data)
}

fn bust_model_row(ctx: &PluginHostContext, model: &str, id: &str) {
    let Ok(grant) = require_model(ctx, model, true) else {
        return;
    };
    let table = grant.table.clone();
    mantle_bust_row(ctx, model, &table, Some(id));
}

pub(super) fn strip_table_prefix<'a>(id: &'a str, table: &str) -> &'a str {
    id.strip_prefix(&format!("{table}:")).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omit_leaves_the_named_fields_out_of_one_record_or_many() {
        let payload = serde_json::json!({ "model": "m", "omit": ["definition", "nope"] });
        let one = omit_fields(&payload, serde_json::json!({ "ok": true, "data": { "id": "a", "definition": { "big": 1 }, "hash": "h" } }));
        assert_eq!(one["data"], serde_json::json!({ "id": "a", "hash": "h" }));
        let many = omit_fields(&payload, serde_json::json!({ "ok": true, "data": [{ "id": "a", "definition": 1 }, { "id": "b" }] }));
        assert_eq!(many["data"], serde_json::json!([{ "id": "a" }, { "id": "b" }]));
        let untouched = serde_json::json!({ "ok": true, "data": { "definition": 1 } });
        assert_eq!(omit_fields(&serde_json::json!({ "model": "m" }), untouched.clone()), untouched);
        assert_eq!(omit_fields(&payload, serde_json::json!({ "ok": true, "data": null }))["data"], JsonValue::Null);
        let nested = serde_json::json!({ "model": "m", "omit": ["totals.sums", "totals.nope.deeper"] });
        let row = omit_fields(&nested, serde_json::json!({ "ok": true, "data": [{ "totals": { "net": "1.00", "sums": { "s": "1,2" } } }] }));
        assert_eq!(row["data"][0], serde_json::json!({ "totals": { "net": "1.00" } }));
    }

    /// The statements in `sql`: the `;` outside quotes and outside `{ }` blocks (an `IF … { …; }` is one).
    fn statements_in(sql: &str) -> usize {
        let (mut depth, mut quote, mut escaped, mut count) = (0usize, false, false, 0usize);
        for c in sql.chars() {
            match (quote, c) {
                (true, _) if escaped => escaped = false,
                (true, '\\') => escaped = true,
                (true, '\'') => quote = false,
                (true, _) => {}
                (false, '\'') => quote = true,
                (false, '{') => depth += 1,
                (false, '}') => depth = depth.saturating_sub(1),
                (false, ';') if depth == 0 => count += 1,
                _ => {}
            }
        }
        count
    }

    /// A model like `payslip`: its own chatter (when `enabled`) and a line in its employee's thread (`log_to`).
    fn grant_logging_to_parent(enabled: bool) -> ModelGrant {
        let mut model: crate::data_model::ModelDef = serde_json::from_value(serde_json::json!({
            "model_id": "mdl_slip000001", "name": "slip", "title_field": "label",
            "chatter": { "enabled": enabled, "log_to": "employee" },
            "fields": [
                { "name": "label", "type": "string" },
                { "name": "amount", "type": "int", "track": true },
                { "name": "employee", "type": "link", "target": "hr.employee", "target_id": "mdl_emp0000001" }
            ]
        }))
        .unwrap();
        crate::data_model::sync_ids(&mut model);
        let mut grant = ModelGrant::from_access("slip", &["read".into(), "write".into()], Some("mdl_slip000001"));
        grant.schema = crate::data_model::ModelSchema::new(&model, std::slice::from_ref(&model)).map(std::sync::Arc::new);
        assert!(grant.schema.as_ref().is_some_and(|s| s.log_to.is_some()), "the test model must report to its parent");
        grant
    }

    /// The return index of a write is counted from the entries (`Extra::statements`), and a transaction takes
    /// each write's result by that index. An entry holding two statements shifted it by one: the write
    /// committed, then reading its result failed ("Expected array<any>, got none").
    #[test]
    fn every_chatter_entry_of_a_write_is_exactly_one_statement() {
        for enabled in [false, true] {
            let grant = grant_logging_to_parent(enabled);
            for operation in ["create", "update", "delete"] {
                let extra = chatter_extra(&grant, operation).unwrap();
                let entries: Vec<&String> = extra.before.iter().chain(&extra.after).chain(&extra.history_before).chain(&extra.history_after).collect();
                assert_eq!(entries.len(), extra.statements());
                assert!(
                    entries.iter().any(|e| e.contains("chatter_messages") && (e.contains("Added") || e.contains("Updated") || e.contains("Removed"))),
                    "chatter {enabled}, {operation}: the line for the parent's thread is missing"
                );
                for entry in entries {
                    assert_eq!(statements_in(entry), 1, "chatter {enabled}, {operation}: an entry must be exactly one statement: {entry}");
                }
            }
        }
    }

    #[test]
    fn the_statement_counter_sees_blocks_and_quotes() {
        assert_eq!(statements_in("LET $a = 1;"), 1);
        assert_eq!(statements_in("LET $a = 1; IF $a { CREATE x; };"), 2);
        assert_eq!(statements_in("IF $a { CREATE x SET b = 'a;b'; };"), 1);
        assert_eq!(statements_in("CREATE x SET b = 'it\\'s; ok';"), 1);
    }

    #[test]
    fn each_write_in_a_transaction_gets_its_own_variables() {
        let text = "LET $rows = (UPDATE type::record($__table, $__key) SET a = $d0, b = $d12 RETURN AFTER); \
                    $rows[0].id; $__cm_author; $__audit_plugin; |$k| $__before[$k]; $d; $data";
        let renamed = rename_variables(text, "_3");
        assert!(renamed.contains(
            "LET $rows_3 = (UPDATE type::record($__table_3, $__key_3) SET a = $d0_3, b = $d12_3"
        ));
        assert!(renamed.contains("$rows_3[0].id"));
        assert!(
            renamed.contains("$__before_3[$k]"),
            "lambda variables are not renamed"
        );
        for shared in ["$__cm_author;", "$__audit_plugin;", "$d;", "$data"] {
            assert!(
                renamed.contains(shared),
                "{shared} must stay as it is: {renamed}"
            );
        }
    }

    #[test]
    fn an_expect_guard_gets_its_own_variables_in_a_transaction() {
        let renamed = rename_variables("WHERE next = $ex0 AND state = $ex12 {{ THROW $ex_changed; }} $ex $exit", "_2");
        assert!(renamed.contains("$ex0_2") && renamed.contains("$ex12_2") && renamed.contains("$ex_changed_2"));
        assert!(renamed.contains("$ex ") && renamed.contains("$exit"), "{renamed}");
    }

    #[test]
    fn row_cache_id_is_the_same_for_a_bare_key_and_a_record_id() {
        let table = "mdl_employee";
        let bare = "422r544m9rghrhuwbgya";
        let full = format!("{table}:{bare}");
        assert_eq!(row_cache_id(table, bare), full);
        assert_eq!(row_cache_id(table, &full), full);
        let keys = row_cache_keys(table, &full);
        assert!(keys.contains(&full));
        assert!(keys.contains(&bare.to_string()));
    }

    #[test]
    fn field_and_table_names_must_be_plain_identifiers() {
        for good in ["body", "created_at", "chat_message", "A1"] {
            assert!(validate_ident(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "a b",
            "a;b",
            "a.b",
            "a-b",
            "x) OR true --",
            "type::table",
        ] {
            assert!(validate_ident(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn empty_q_leaves_the_filter_alone() {
        let filter = Map::from_iter([("status".into(), JsonValue::String("active".into()))]);
        let fields = vec!["name".into()];
        let expanded = expand_search_filter(filter.clone(), Some("  "), &fields, |_| false).unwrap();
        assert_eq!(expanded, filter);
        let expanded = expand_search_filter(filter.clone(), None, &fields, |_| false).unwrap();
        assert_eq!(expanded, filter);
    }

    #[test]
    fn q_without_fields_is_rejected() {
        let err = expand_search_filter(Map::new(), Some("ann"), &[], |_| false).unwrap_err();
        assert!(matches!(err, HostError::InvalidPayload(_)));
    }

    #[test]
    fn q_becomes_an_or_of_likes_or_searches_anded_with_the_caller_filter() {
        let filter = Map::from_iter([("status".into(), JsonValue::String("active".into()))]);
        let fields = vec!["name".into(), "email".into()];
        let expanded = expand_search_filter(filter, Some("ann"), &fields, |field| field == "email").unwrap();
        assert_eq!(
            JsonValue::Object(expanded),
            serde_json::json!({
                "and": [
                    { "status": "active" },
                    { "or": [
                        { "name": { "like": "ann" } },
                        { "email": { "search": "ann" } }
                    ] }
                ]
            })
        );
    }

    #[tokio::test]
    async fn publish_data_changed_reaches_org_subscribers() {
        use crate::kernel::host::test_support::dummy_ctx;
        use crate::notifications::HubMessage;

        let mut ctx = dummy_ctx(&[]);
        ctx.database = "org_acme".into();
        let mut receiver = ctx.notifications.subscribe("org_acme");

        publish_data_changed(&ctx, "employee", "create", Some("employee:1"));

        let HubMessage::Event(event) = receiver.recv().await.unwrap() else {
            panic!("expected a transient event");
        };
        assert_eq!(event.plugin, "aether");
        assert_eq!(event.event, "data.changed");
        assert_eq!(event.payload["model"], "employee");
        assert_eq!(event.payload["op"], "create");
        assert_eq!(event.payload["id"], "employee:1");
    }

    #[test]
    fn mutate_op_maps_writes_only() {
        assert_eq!(mutate_op("create"), Some("create"));
        assert_eq!(mutate_op("update"), Some("update"));
        assert_eq!(mutate_op("delete"), Some("delete"));
        assert_eq!(mutate_op("read"), None);
    }
}
