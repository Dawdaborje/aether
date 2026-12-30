use aether_core_base::request_stats;
use serde_json::Value as JsonValue;

use super::context::PluginHostContext;
use super::db;
use super::error::HostError;
use super::{
    bridge_call, communication, files, graph, http, plugin_call, scheduling, storage, store,
};

/// Dispatch a kernel host command for a plugin, and time it when it is work of the database (see [`request_stats`]).
pub async fn kernel_command(
    ctx: &PluginHostContext,
    command: &str,
    payload: JsonValue,
) -> Result<JsonValue, HostError> {
    if !request_stats::is_database_command(command) {
        return run_command(ctx, command, payload).await;
    }
    let model = payload.get("model").and_then(JsonValue::as_str).unwrap_or("-");
    let name = format!("{} · {model} · {command}", ctx.plugin_name);
    let started = std::time::Instant::now();
    let result = run_command(ctx, command, payload).await;
    request_stats::database(&ctx.audit.request_id, &name, started.elapsed(), result.is_ok());
    result
}

/// Every command path begins with a capability check inside the handler
/// (or here for stub commands).
async fn run_command(
    ctx: &PluginHostContext,
    command: &str,
    payload: JsonValue,
) -> Result<JsonValue, HostError> {
    if ctx.dry_run {
        match in_dry_run(command) {
            DryRun::Run => {}
            DryRun::Skip => return Ok(serde_json::json!({ "ok": true, "data": null })),
            DryRun::Refuse => {
                return Err(HostError::Message(format!("`{command}` is not done in a dry run")));
            }
        }
    }
    match command {
        // Structured DB — no raw SurQL from the plugin.
        "db::get" => db::db_get(ctx, &payload).await.map(|reply| db::omit_fields(&payload, reply)),
        "db::find" | "db::query" => db::db_find(ctx, &payload).await.map(|reply| db::omit_fields(&payload, reply)),
        "db::relate" => {
            let reply = graph::db_relate(ctx, &payload).await;
            bump_org_gen(ctx);
            reply
        }
        "db::unrelate" => {
            let reply = graph::db_unrelate(ctx, &payload).await;
            bump_org_gen(ctx);
            reply
        }
        "db::related" => graph::db_related(ctx, &payload).await,
        "db::transitions" => {
            let reply = super::transitions::db_transitions(ctx, &payload).await;
            bump_org_gen(ctx);
            reply
        }
        "db::tree" => graph::db_tree(ctx, &payload).await,
        "db::count" => db::db_count(ctx, &payload).await,
        "db::aggregate" => db::db_aggregate(ctx, &payload).await,
        "report::query" => super::report::report_query(ctx, &payload).await,
        "report::save" => super::report_saved::save(ctx, &payload).await,
        "report::submit" => super::report_jobs::submit(ctx, &payload).await,
        "report::subscribe" => super::report_jobs::subscribe(ctx, &payload).await,
        "report::board" => super::report_jobs::board(ctx, &payload).await,
        "report::list" => super::report_saved::list(ctx, &payload).await,
        "report::delete" => super::report_saved::delete(ctx, &payload).await,
        "report::run" => super::report_saved::run(ctx, &payload).await,
        "report::snapshot" => super::report_saved::snapshot(ctx, &payload).await,
        "report::snapshots" => super::report_saved::snapshots(ctx, &payload).await,
        "report::export" => super::report::report_export(ctx, &payload).await,
        "document::render" => super::document::render(ctx, &payload).await,
        "report::sources" => super::report::report_sources(ctx, &payload).await,
        "db::search" => db::db_search(ctx, &payload).await,
        "db::create" => {
            let reply = db::db_create(ctx, &payload).await?;
            dry_answer(ctx, &payload, reply, None).await
        }
        "db::update" => {
            let reply = db::db_update(ctx, &payload).await?;
            let id = payload.get("id").and_then(JsonValue::as_str).map(str::to_string);
            dry_answer(ctx, &payload, reply, id).await
        }
        "db::delete" => db::db_delete(ctx, &payload).await,
        "db::increment" => db::db_increment(ctx, &payload).await,
        "db::upsert" => db::db_upsert(ctx, &payload).await,
        "db::mutate" => {
            // Generic mutate entry: expects `{ "op": "create"|"update"|"delete", ... }`
            let op = payload
                .get("op")
                .and_then(|v| v.as_str())
                .unwrap_or("create");
            match op {
                "create" => db::db_create(ctx, &payload).await,
                "update" => db::db_update(ctx, &payload).await,
                "delete" => db::db_delete(ctx, &payload).await,
                other => Err(HostError::InvalidPayload(format!(
                    "unknown db::mutate op `{other}`"
                ))),
            }
        }

        // Other host surfaces — capability-gated stubs until wired to facets.
        "cache::get" => store::cache_get(ctx, &payload),
        "cache::set" => store::cache_set(ctx, &payload),
        "cache::get_row" => store::cache_get_row(ctx, &payload),
        "cache::set_row" => store::cache_set_row(ctx, &payload),
        "cache::invalidate_row" => store::cache_invalidate_row(ctx, &payload),
        "cache::get_list" => store::cache_get_list(ctx, &payload),
        "cache::set_list" => store::cache_set_list(ctx, &payload),
        "cache::get_meta" => store::cache_get_meta(ctx, &payload),
        "cache::set_meta" => store::cache_set_meta(ctx, &payload),
        "cache::set_agg" => store::cache_set_agg(ctx, &payload),
        "cache::invalidate" => store::cache_invalidate(ctx, &payload),
        "cache::clear" => store::cache_clear(ctx, &payload),
        "fs::read" => files::read(ctx, &payload).await,
        "fs::write" => files::write(ctx, &payload).await,
        "fs::list" => files::list(ctx, &payload).await,
        "fs::stat" => files::stat(ctx, &payload).await,
        "fs::rename" => files::rename(ctx, &payload).await,
        "fs::delete" => files::delete(ctx, &payload).await,
        "storage::read" => storage::storage_read(ctx, &payload).await,
        "storage::write" => storage::storage_write(ctx, &payload).await,
        "storage::delete" => storage::storage_delete(ctx, &payload).await,
        "storage::list" => storage::storage_list(ctx, &payload).await,
        "communication::send" => communication::send(ctx, &payload).await,
        "settings::get" => super::settings_cmd::get(ctx, &payload).await,
        "auth::require_recent_mfa" => super::auth_cmd::require_recent_mfa(ctx, &payload),
        "settings::set" => super::settings_cmd::set(ctx, &payload).await,
        "overlay::get" => super::overlay_cmd::get(ctx, &payload).await,
        "overlay::apply" => super::overlay_cmd::apply(ctx, &payload).await,
        "overlay::revert" => super::overlay_cmd::revert(ctx, &payload).await,
        "hook::list" => super::hook_cmd::list(ctx, &payload).await,
        "hook::get" => super::hook_cmd::get(ctx, &payload).await,
        "hook::preview" => super::hook_cmd::preview(ctx, &payload).await,
        "hook::save" => super::hook_cmd::save(ctx, &payload).await,
        "hook::enable" => super::hook_cmd::switch(ctx, &payload, true).await,
        "hook::disable" => super::hook_cmd::switch(ctx, &payload, false).await,
        "org::members" => super::org::members(ctx, &payload).await,
        "org::plugins" => super::org::plugins(ctx).await,
        "org::scoped_role" => super::org::scoped_role(ctx, &payload).await,
        "org::scope_database" => super::org::scope_database(ctx, &payload).await,
        "org::visit_scope" => super::org::visit_scope(ctx, &payload).await,
        "webhooks::subscribe" => super::webhook_cmd::subscribe(ctx, &payload).await,
        "webhooks::unsubscribe" => super::webhook_cmd::unsubscribe(ctx, &payload).await,
        "webhooks::list" => super::webhook_cmd::list(ctx).await,
        "webhooks::deliveries" => super::webhook_cmd::deliveries(ctx, &payload).await,
        "org::create_member" => super::org::create_member(ctx, &payload).await,
        "org::invite" => super::org::invite(ctx, &payload).await,
        "magic_link::create" => super::magic_link::create(ctx, &payload).await,
        "magic_link::revoke" => super::magic_link::revoke(ctx, &payload).await,
        "magic_link::inspect" => super::magic_link::inspect(ctx, &payload).await,
        "media::protect" => super::media_guard::protect(ctx, &payload).await,
        "media::release" => super::media_guard::release(ctx, &payload).await,
        "media::store" => super::media_guard::store(ctx, &payload).await,
        "media::read" => super::media_guard::read(ctx, &payload).await,
        "realtime::publish" => {
            ctx.require_cap(command)?;
            crate::realtime_host::publish(ctx, &payload)
        }
        "realtime::drop" => {
            ctx.require_cap(command)?;
            crate::realtime_host::drop_user(ctx, &payload)
        }
        "realtime::presence" => {
            ctx.require_cap(command)?;
            crate::realtime_host::presence(ctx, &payload)
        }
        "sfu::room" | "sfu::mute" | "sfu::remove" | "sfu::end" | "sfu::lock" => {
            ctx.require_cap(command)?;
            crate::sfu_host::run(ctx, command, &payload).await
        }
        "events::emit" => {
            ctx.require_cap(command)?;
            let answer = emit_ui_event(ctx, &payload)?;
            // The browsers have been told; now the plugins that listen. A failure here does not
            // undo the emit.
            if let Some(event) = payload.get("event").and_then(|event| event.as_str()) {
                let data = payload.get("payload").cloned().unwrap_or(JsonValue::Null);
                if let Err(error) = crate::plugin_events::dispatch(ctx, event, &data).await {
                    log::warn!(
                        "{}: event `{event}` could not be passed to plugins: {error}",
                        ctx.database
                    );
                }
            }
            Ok(answer)
        }
        // Who is calling and where. Needs no capability: it only tells the plugin about
        // the request it is already serving.
        "context::get" => {
            // The roles an administrator gave this person. Visitors and anonymous callers have none.
            let roles = super::guard::roles(ctx).await?.clone();
            // Working company (shell context). Shared masters such as party are not filtered by it.
            let company = match ctx.audit.actor.id() {
                Some(user) if ctx.audit.actor.kind() == "user" => {
                    let choices = match &ctx.caller {
                        Some(caller) => caller.working_choices().await,
                        None => None,
                    };
                    match choices {
                        Some(choices) => {
                            let preferred = crate::company_context::preferred_id(&ctx.db, user).await.unwrap_or_default();
                            crate::company_context::pick(&choices, preferred.as_deref())
                                .map(|c| serde_json::json!({ "id": c.id, "name": c.name, "is_default": c.is_default }))
                                .unwrap_or(serde_json::Value::Null)
                        }
                        None => serde_json::Value::Null,
                    }
                }
                // A visitor sent into a company by its provider (`org::visit_scope`) works in that one.
                _ => ctx.rule_cache.get("scope.visited").unwrap_or(serde_json::Value::Null),
            };
            Ok(serde_json::json!({
            "ok": true,
            "roles": roles,
            "company": company,
            "now": surrealdb::types::Datetime::now().to_string(),
            "plugin": ctx.plugin_name,
            "function": ctx.function,
            "organization": ctx.database,
            "request_id": ctx.audit.request_id,
            "actor": { "kind": ctx.audit.actor.kind(), "id": ctx.audit.actor.id() },
            }))
        }
        // The organization this call runs in: its name and its database name. Needs no capability,
        // like `context::get`; a plugin may already learn the database name from there.
        "organization::get" => {
            use surrealdb::types::SurrealValue;
            #[derive(serde::Deserialize, SurrealValue)]
            struct Row {
                name: String,
                #[serde(default)]
                email: Option<String>,
                #[serde(default)]
                country: Option<String>,
                #[serde(default)]
                currency: Option<String>,
            }
            let row = match ctx.services.as_ref().and_then(|services| services.core.clone()) {
                Some(core) => core
                    .query("SELECT name, email, country, currency FROM organizations WHERE db_name = $db LIMIT 1;")
                    .bind(("db", ctx.database.clone()))
                    .await
                    .ok()
                    .and_then(|response| response.check().ok())
                    .and_then(|mut response| response.take::<Vec<Row>>(0).ok())
                    .and_then(|rows| rows.into_iter().next()),
                None => None,
            };
            let (name, email, country, currency) = match row {
                Some(row) => (row.name, row.email, row.country, row.currency),
                None => (ctx.database.clone(), None, None, None),
            };
            Ok(serde_json::json!({
                "ok": true,
                "data": { "db_name": ctx.database, "name": name, "email": email, "country": country, "currency": currency },
            }))
        }
        "notify::send" => {
            ctx.require_cap(command)?;
            notify_send(ctx, &payload).await
        }
        "events::subscribe" => {
            ctx.require_cap(command)?;
            let event = payload.get("event").and_then(|v| v.as_str()).unwrap_or("");
            let function = payload
                .get("function")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            crate::plugin_events::subscribe(ctx, event, function)
                .await
                .map_err(event_error)?;
            Ok(serde_json::json!({ "ok": true, "data": null }))
        }
        "events::unsubscribe" => {
            ctx.require_cap("events::subscribe")?;
            let event = payload.get("event").and_then(|v| v.as_str()).unwrap_or("");
            let removed = crate::plugin_events::unsubscribe(ctx, event)
                .await
                .map_err(event_error)?;
            Ok(serde_json::json!({ "ok": true, "data": { "removed": removed } }))
        }
        "http::request" => http::http_request(ctx, &payload).await,
        // Text from the plugin's own catalogs. Needs no capability: it only reads the plugin's own text.
        "i18n::t" => {
            let key = payload
                .get("key")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| HostError::InvalidPayload("`key` is required".into()))?;
            let params = payload
                .get("params")
                .and_then(JsonValue::as_object)
                .cloned()
                .unwrap_or_default();
            let locale = payload
                .get("locale")
                .or_else(|| payload.get("options").and_then(|options| options.get("locale")))
                .and_then(JsonValue::as_str);
            let found = match ctx.caller.as_ref() {
                Some(caller) => caller.translate(&ctx.plugin_name, key, &params, locale).await,
                None => None,
            };
            // A key nobody translated is shown as the key, so a gap is visible and never breaks a page.
            Ok(JsonValue::String(found.unwrap_or_else(|| key.to_string())))
        }
        "plugins::call" => plugin_call::plugins_call(ctx, &payload).await,
        "plugins::available" => plugin_call::plugins_available(ctx, &payload).await,
        "bridge::call" => bridge_call::bridge_call(ctx, &payload).await,
        "import::start" => super::import::import_start(ctx, &payload).await,
        "import::status" => super::import::import_status(ctx, &payload).await,
        "import::result" => super::import::import_result(ctx, &payload).await,
        "import::undo" => super::import::import_undo(ctx, &payload).await,
        "import::templates" => super::import::import_templates(ctx, &payload).await,
        "import::guess" => super::import::import_guess(ctx, &payload).await,
        "export::run" => super::import::export_run(ctx, &payload).await,
        "export::status" => super::import::export_status(ctx, &payload).await,
        "mail::thread" => super::mail::mail_thread(ctx, &payload).await,
        "mail::reply" => super::mail::mail_reply(ctx, &payload).await,
        "mail::unmatched" => super::mail::mail_unmatched(ctx, &payload).await,
        "mail::routes" => super::mail::mail_routes(ctx).await,
        "mail::assign" => super::mail::mail_assign(ctx, &payload).await,
        "history::list" => super::history::history_list(ctx, &payload).await,
        "history::diff" => super::history::history_diff(ctx, &payload).await,
        "history::redact" => super::history::history_redact(ctx, &payload).await,
        "history::restore" => {
            let reply = super::history::history_restore(ctx, &payload).await;
            bump_org_gen(ctx);
            reply
        }
        "history::undo" => {
            let reply = super::history::history_undo(ctx, &payload).await;
            bump_org_gen(ctx);
            reply
        }
        "ocr::parse" => super::ocr::ocr_parse(ctx, &payload).await,
        "ocr::status" => super::ocr::ocr_status(ctx, &payload).await,
        "ocr::submit" => super::ocr::ocr_submit(ctx, &payload).await,
        "ocr::result" => super::ocr::ocr_result(ctx, &payload).await,
        "ai::complete" => super::ai::ai_complete(ctx, &payload).await,
        "ai::embed" => super::ai::ai_embed(ctx, &payload).await,
        "ai::index" => super::ai::ai_index(ctx, &payload).await,
        "ai::search" => super::ai::ai_search(ctx, &payload).await,
        "ai::forget" => super::ai::ai_forget(ctx, &payload).await,
        "ai::status" => super::ai::ai_status(ctx, &payload).await,
        "ai::submit" => super::ai::ai_submit(ctx, &payload).await,
        "ai::result" => super::ai::ai_result(ctx, &payload).await,
        "scheduler::enqueue" => scheduling::enqueue(ctx, &payload).await,
        "scheduler::enqueue_many" => scheduling::enqueue_many(ctx, &payload).await,
        "scheduler::job" => scheduling::job(ctx, &payload).await,
        "automation::list" => Box::pin(super::automation_cmd::list(ctx)).await,
        "automation::runs" => Box::pin(super::automation_cmd::runs(ctx, &payload)).await,
        "automation::enable" => Box::pin(super::automation_cmd::switch(ctx, &payload, true)).await,
        "automation::disable" => Box::pin(super::automation_cmd::switch(ctx, &payload, false)).await,
        "automation::repeats" => Box::pin(super::automation_cmd::repeats(ctx, &payload)).await,
        "automation::repeat" => Box::pin(super::automation_cmd::repeat(ctx, &payload)).await,
        "automation::retry" => Box::pin(super::automation_cmd::retry(ctx, &payload)).await,
        "automation::save" => Box::pin(super::automation_cmd::save(ctx, &payload)).await,
        "automation::delete" => Box::pin(super::automation_cmd::delete(ctx, &payload)).await,
        "automation::run" | "automation::simulate" | "automation::sources" => Box::pin(super::automation_cmd::on_server(ctx, command, &payload)).await,
        "approval::pending" | "approval::of" | "approval::answer" | "approval::delegate" | "approval::withdraw"
        | "approval::recheck" | "approval::request" | "approval::away" | "approval::back" => {
            Box::pin(super::automation_cmd::approval(ctx, command, payload)).await
        }
        "scheduler::cancel_job" => scheduling::cancel_job(ctx, &payload).await,
        "scheduler::register" => scheduling::register(ctx, &payload).await,
        "scheduler::cancel" => scheduling::cancel(ctx, &payload).await,
        "db::transaction" => db::db_transaction(ctx, &payload).await,
        other => Err(HostError::UnknownCommand(other.into())),
    }
}

/// A write that cannot be pinned to one table: treat every cached query of the org as stale.
fn bump_org_gen(ctx: &PluginHostContext) {
    if let Ok(services) = ctx.services() {
        services.cache.bump_org_gen(&ctx.database);
        super::db::announce(ctx, "*");
    }
}

fn event_error(error: crate::plugin_events::EventError) -> HostError {
    match error {
        crate::plugin_events::EventError::Db(error) => HostError::Db(error),
        crate::plugin_events::EventError::Refused(message) => HostError::InvalidPayload(message),
    }
}

/// `notify::send`: store a notification and push it to whoever is connected.
///
/// Payload: `{ "title", "body"?, "link"?, "level"?, "payload"?, "expires_in_secs"?,
/// "audience"? }`. The audience is `"members"` (the default), `"caller"` (whoever made
/// this request), `{ "actors": ["users:…", "visitors:…"] }`, or `"everyone"`, which also
/// needs the `notify::public` capability.
async fn notify_send(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    use crate::notifications::{Audience, Level, NewNotification, NotifyError};

    let text = |key: &str| {
        payload
            .get(key)
            .and_then(JsonValue::as_str)
            .map(str::to_string)
    };
    let title = text("title")
        .ok_or_else(|| HostError::InvalidPayload("notify::send requires a title".into()))?;
    let level = match text("level") {
        None => Level::Info,
        Some(raw) => Level::parse(&raw)
            .ok_or_else(|| HostError::InvalidPayload(format!("unknown level `{raw}`")))?,
    };
    let audience = match payload.get("audience") {
        None => Audience::Members,
        Some(JsonValue::String(name)) => match name.as_str() {
            "members" => Audience::Members,
            "everyone" => {
                ctx.require_cap("notify::public")?;
                Audience::Everyone
            }
            "caller" => match ctx.audit.actor.id() {
                Some(actor) => Audience::Actors {
                    actors: vec![actor.to_string()],
                },
                None => {
                    return Err(HostError::InvalidPayload(
                        "this call has no caller to notify".into(),
                    ));
                }
            },
            other => {
                return Err(HostError::InvalidPayload(format!(
                    "unknown audience `{other}`"
                )));
            }
        },
        Some(other) => serde_json::from_value::<Audience>(serde_json::json!({
            "kind": "actors",
            "actors": other.get("actors").cloned().unwrap_or(JsonValue::Null),
        }))
        .map_err(|error| HostError::InvalidPayload(format!("invalid audience: {error}")))?,
    };

    let stored = crate::notifications::send(
        &ctx.db,
        &ctx.notifications,
        &ctx.database,
        NewNotification {
            source: ctx.plugin_name.clone(),
            level,
            title,
            body: text("body"),
            link: text("link"),
            payload: payload
                .get("payload")
                .cloned()
                .filter(|value| !value.is_null()),
            audience,
            expires_in_secs: payload.get("expires_in_secs").and_then(JsonValue::as_u64),
        },
    )
    .await
    .map_err(|error| match error {
        NotifyError::Invalid(message) => HostError::InvalidPayload(message),
        NotifyError::Database(error) => HostError::Db(error),
    })?;
    Ok(serde_json::json!({ "ok": true, "id": stored.id }))
}

fn emit_ui_event(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    let event = payload
        .get("event")
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|event| !event.is_empty() && event.len() <= 128)
        .ok_or_else(|| {
            HostError::InvalidPayload(
                "events::emit requires a non-empty event (max 128 bytes)".into(),
            )
        })?;
    let data = payload.get("payload").cloned().unwrap_or(JsonValue::Null);
    let serialized = serde_json::to_vec(&data)
        .map_err(|err| HostError::InvalidPayload(format!("invalid event payload: {err}")))?;
    if serialized.len() > 65_536 {
        return Err(HostError::InvalidPayload(
            "event payload exceeds 65536 bytes".into(),
        ));
    }

    ctx.notifications.publish(
        &ctx.database,
        crate::notifications::HubMessage::Event(std::sync::Arc::new(
            crate::notifications::UiEvent {
                plugin: ctx.plugin_name.clone(),
                event: event.to_string(),
                payload: data,
            },
        )),
    );

    Ok(serde_json::json!({ "ok": true }))
}

/// A dry-run write keeps nothing, so the database has no record to answer with. The caller gets the
/// record as it would be instead, so a function that writes once and answers the record works the
/// same in a dry run: a create answers its data with the placeholder id `<table>:dry_run`, an update
/// the current record (read under the caller's rules) with the changes applied.
async fn dry_answer(
    ctx: &PluginHostContext,
    payload: &JsonValue,
    reply: JsonValue,
    updated: Option<String>,
) -> Result<JsonValue, HostError> {
    if !ctx.dry_run || !reply.get("data").is_some_and(JsonValue::is_null) {
        return Ok(reply);
    }
    let model = payload.get("model").and_then(JsonValue::as_str).unwrap_or_default();
    let changes = payload.get("data").and_then(JsonValue::as_object).cloned().unwrap_or_default();
    let record = match updated {
        None => {
            let table = ctx.model(model).map_or(model.to_string(), |grant| grant.table.clone());
            let mut record = changes;
            record.insert("id".into(), JsonValue::String(format!("{table}:dry_run")));
            JsonValue::Object(record)
        }
        Some(id) => {
            let current = db::db_get(ctx, &serde_json::json!({ "model": model, "id": id })).await?;
            match current.get("data").and_then(JsonValue::as_object) {
                Some(found) => {
                    let mut record = found.clone();
                    record.extend(changes);
                    JsonValue::Object(record)
                }
                None => JsonValue::Null,
            }
        }
    };
    Ok(serde_json::json!({ "ok": true, "data": record }))
}

/// What a dry run does with a command.
#[derive(Debug, PartialEq, Eq)]
enum DryRun {
    /// Reads, and writes the database takes back.
    Run,
    /// Effects nobody may see from a dry run (events, notifications, live updates, the cache):
    /// answered as done, not done.
    Skip,
    /// Everything else with an effect outside the database: refused.
    Refuse,
}

/// How a dry run treats `command` (see `PluginHostContext::dry_run`). Only commands known to be
/// safe run; a new command is refused until it is listed here.
fn in_dry_run(command: &str) -> DryRun {
    match command {
        "db::get" | "db::find" | "db::query" | "db::related" | "db::transitions" | "db::tree" | "db::count"
        | "db::aggregate" | "db::search" | "report::query" | "report::sources" | "report::list" | "report::run"
        | "report::snapshots"
        | "report::board" | "db::create" | "db::update"
        | "db::upsert" | "db::increment" | "db::transaction" | "cache::get" | "cache::get_row"
        | "cache::get_list" | "cache::get_meta" | "fs::read" | "fs::list" | "fs::stat" | "storage::read"
        | "storage::list" | "settings::get" | "overlay::get" | "hook::list" | "hook::get" | "org::members"
        | "org::plugins" | "org::scoped_role" | "media::read" | "context::get" | "organization::get"
        | "plugins::call" | "plugins::available" | "history::list" | "history::diff" | "mail::thread"
        | "webhooks::list" | "webhooks::deliveries" | "auth::require_recent_mfa" | "automation::list"
        | "automation::runs" | "automation::simulate" | "automation::sources" | "approval::pending"
        | "approval::of" => DryRun::Run,
        "events::emit" | "notify::send" | "realtime::publish" | "cache::set" | "cache::set_row"
        | "cache::invalidate_row" | "cache::set_list" | "cache::set_meta" | "cache::set_agg"
        | "cache::invalidate" | "cache::clear" => DryRun::Skip,
        _ => DryRun::Refuse,
    }
}

#[cfg(test)]
mod dry_run_tests {
    use super::{DryRun, in_dry_run};

    #[test]
    fn a_dry_run_reads_and_takes_writes_back_but_reaches_nothing_outside() {
        assert_eq!(in_dry_run("db::find"), DryRun::Run);
        assert_eq!(in_dry_run("db::create"), DryRun::Run);
        assert_eq!(in_dry_run("plugins::call"), DryRun::Run, "the called plugin runs dry too");
        assert_eq!(in_dry_run("events::emit"), DryRun::Skip);
        assert_eq!(in_dry_run("notify::send"), DryRun::Skip);
        for effect in ["http::request", "bridge::call", "communication::send", "scheduler::enqueue", "db::relate", "db::delete", "storage::write", "import::start"] {
            assert_eq!(in_dry_run(effect), DryRun::Refuse, "{effect}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::host::context::{ModelGrant, PluginHostContext};
    use crate::kernel::host::test_support::{dummy_ctx, in_memory_media, with_services};
    use std::collections::{HashMap, HashSet};
    use surrealdb::Surreal;
    use surrealdb::engine::any::Any as Client;

    #[tokio::test]
    async fn denies_without_capability() {
        let ctx = dummy_ctx(&[]);
        let err = kernel_command(
            &ctx,
            "db::find",
            serde_json::json!({ "model": "partner", "filter": {} }),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, HostError::Capability(_)));
    }

    #[tokio::test]
    async fn emits_events_to_the_plugin_database_scope() {
        let mut ctx = dummy_ctx(&["events::emit"]);
        ctx.database = "org_acme".into();
        let mut receiver = ctx.notifications.subscribe("org_acme");

        let result = kernel_command(
            &ctx,
            "events::emit",
            serde_json::json!({ "event": "toast", "payload": { "message": "Saved" } }),
        )
        .await;
        assert_eq!(result.unwrap(), serde_json::json!({ "ok": true }));

        let crate::notifications::HubMessage::Event(event) = receiver.recv().await.unwrap() else {
            panic!("expected a transient event");
        };
        assert_eq!(event.plugin, "test");
        assert_eq!(event.event, "toast");
        assert_eq!(event.payload["message"], "Saved");
    }

    /// The capability each command asks for is whatever it refuses a plugin without; every
    /// one of them must be in the catalog that manifests are checked against.
    #[tokio::test]
    async fn i18n_t_needs_no_capability_and_falls_back_to_the_key() {
        let ctx = dummy_ctx(&[]);
        let text = kernel_command(&ctx, "i18n::t", serde_json::json!({ "key": "note.empty" }))
            .await
            .unwrap();
        assert_eq!(text, serde_json::json!("note.empty"));
        let refused = kernel_command(&ctx, "i18n::t", serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(matches!(refused, HostError::InvalidPayload(_)), "{refused:?}");
    }

    #[tokio::test]
    async fn every_capability_a_command_checks_is_in_the_catalog() {
        let catalog = aether_security::capabilities::CapabilityCatalog::builtin().unwrap();
        let commands = [
            "db::get",
            "db::find",
            "db::query",
            "db::count",
            "db::aggregate",
            "db::search",
            "report::query",
            "report::export",
            "document::render",
            "db::relate",
            "db::unrelate",
            "db::related",
            "db::transitions",
            "db::tree",
            "db::create",
            "db::update",
            "db::delete",
            "db::increment",
            "db::upsert",
            "db::mutate",
            "db::transaction",
            "cache::get",
            "cache::set",
            "cache::invalidate",
            "cache::clear",
            "storage::read",
            "storage::write",
            "storage::delete",
            "storage::list",
            "fs::read",
            "fs::write",
            "fs::list",
            "fs::stat",
            "fs::rename",
            "fs::delete",
            "communication::send",
            "magic_link::create",
            "magic_link::revoke",
            "magic_link::inspect",
            "org::members",
            "org::plugins",
            "org::scoped_role",
            "org::scope_database",
            "org::visit_scope",
            "org::create_member",
            "org::invite",
            "webhooks::subscribe",
            "webhooks::unsubscribe",
            "webhooks::list",
            "webhooks::deliveries",
            "events::emit",
            "events::subscribe",
            "events::unsubscribe",
            "http::request",
            "plugins::call",
            "plugins::available",
            "bridge::call",
            "import::start",
            "import::status",
            "import::result",
            "import::undo",
            "import::templates",
            "import::guess",
            "export::run",
            "auth::require_recent_mfa",
            "export::status",
            "mail::thread",
            "mail::reply",
            "mail::unmatched",
            "mail::routes",
            "mail::assign",
            "history::list",
            "history::diff",
            "history::restore",
            "history::undo",
            "history::redact",
            "ocr::parse",
            "ocr::status",
            "ocr::submit",
            "ocr::result",
            "ai::complete",
            "ai::embed",
            "ai::index",
            "ai::search",
            "ai::forget",
            "ai::status",
            "ai::submit",
            "ai::result",
            "scheduler::register",
            "scheduler::cancel",
            "scheduler::enqueue",
            "scheduler::enqueue_many",
            "scheduler::job",
            "scheduler::cancel_job",
            "notify::send",
            "overlay::get",
            "overlay::apply",
            "overlay::revert",
            "report::save",
            "report::submit",
            "report::subscribe",
            "report::board",
            "report::list",
            "report::delete",
            "report::run",
            "report::snapshot",
            "report::snapshots",
            "hook::list",
            "hook::get",
            "hook::preview",
            "hook::save",
            "hook::enable",
            "hook::disable",
            "automation::list",
            "automation::runs",
            "automation::run",
            "automation::simulate",
            "automation::enable",
            "automation::disable",
            "automation::repeats",
            "automation::repeat",
            "automation::retry",
            "automation::save",
            "automation::delete",
            "automation::sources",
            "approval::pending",
            "approval::of",
            "approval::answer",
            "approval::delegate",
            "approval::withdraw",
            "approval::recheck",
            "approval::request",
            "approval::away",
            "approval::back",
        ];
        let ctx = dummy_ctx(&[]);
        for command in commands {
            let refused = kernel_command(&ctx, command, serde_json::json!({}))
                .await
                .unwrap_err();
            let HostError::Capability(aether_security::capabilities::CapabilityError::Denied(key)) =
                refused
            else {
                panic!("{command} should be refused without a capability, got {refused:?}");
            };
            assert!(
                catalog.contains(&key),
                "`{key}` (needed by {command}) is not in capabilities/"
            );
        }
        // The one that is only checked for some audiences.
        assert!(catalog.contains("notify::public"));
    }

    #[tokio::test]
    async fn context_tells_a_plugin_who_is_calling_without_any_capability() {
        let mut ctx = dummy_ctx(&[]);
        ctx.database = "org_acme".into();
        let context = kernel_command(&ctx, "context::get", serde_json::json!({}))
            .await
            .unwrap();
        assert_eq!(context["plugin"], "test");
        assert_eq!(context["organization"], "org_acme");
        assert_eq!(context["actor"]["kind"], "anonymous");
        assert!(context["actor"]["id"].is_null());
    }

    #[tokio::test]
    async fn raw_surql_does_not_exist() {
        // Every plugin database access goes through the structured, model-checked
        // commands; there is no way to send a query of one's own, whatever the capabilities.
        let ctx = dummy_ctx(&["db::query", "db::mutate", "db::surql"]);
        let err = kernel_command(
            &ctx,
            "db::surql",
            serde_json::json!({ "query": "SELECT * FROM person" }),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, HostError::UnknownCommand(_)));
    }

    #[tokio::test]
    async fn denies_unknown_model() {
        let ctx = dummy_ctx(&["db::query"]);
        let err = kernel_command(
            &ctx,
            "db::find",
            serde_json::json!({ "model": "secret", "filter": {} }),
        )
        .await
        .unwrap_err();
        // Will fail at model check before DB — or capability passed then model denied.
        // Without live DB, use_scoped_db may fail first if we get past model — model is checked first.
        assert!(matches!(err, HostError::ModelDenied(_)) || matches!(err, HostError::Db(_)));
    }

    #[tokio::test]
    async fn cache_round_trips_json_and_is_private_to_each_plugin() {
        let caps = [
            "cache::get",
            "cache::set",
            "cache::invalidate",
            "cache::clear",
        ];
        let first = with_services(dummy_ctx(&caps), in_memory_media());
        let mut second = first.clone();
        second.plugin_name = "other".into();

        let value = serde_json::json!({ "n": 1, "list": [1, 2] });
        kernel_command(
            &first,
            "cache::set",
            serde_json::json!({ "key": "k", "value": value }),
        )
        .await
        .unwrap();
        let got = kernel_command(&first, "cache::get", serde_json::json!({ "key": "k" }))
            .await
            .unwrap();
        assert_eq!(got["data"], value);
        let other = kernel_command(&second, "cache::get", serde_json::json!({ "key": "k" }))
            .await
            .unwrap();
        assert!(
            other["data"].is_null(),
            "another plugin must not see the entry"
        );

        kernel_command(&second, "cache::clear", serde_json::json!({}))
            .await
            .unwrap();
        let still = kernel_command(&first, "cache::get", serde_json::json!({ "key": "k" }))
            .await
            .unwrap();
        assert_eq!(still["data"], value, "clearing is per plugin");
        let gone = kernel_command(
            &first,
            "cache::invalidate",
            serde_json::json!({ "key": "k" }),
        )
        .await
        .unwrap();
        assert_eq!(gone["data"]["removed"], 1);
    }

    #[tokio::test]
    async fn cache_refuses_bad_requests() {
        let ctx = with_services(dummy_ctx(&["cache::get", "cache::set"]), in_memory_media());
        let zero = kernel_command(
            &ctx,
            "cache::set",
            serde_json::json!({ "key": "k", "value": 1, "ttl_secs": 0 }),
        )
        .await;
        assert!(matches!(zero, Err(HostError::InvalidPayload(_))));
        let empty = kernel_command(&ctx, "cache::get", serde_json::json!({ "key": "" })).await;
        assert!(matches!(empty, Err(HostError::InvalidPayload(_))));
        let big = "x".repeat(2000);
        let too_big = kernel_command(
            &ctx,
            "cache::set",
            serde_json::json!({ "key": "k", "value": big }),
        )
        .await;
        assert!(matches!(too_big, Err(HostError::Message(_))));
    }

    #[tokio::test]
    async fn storage_keeps_each_plugin_in_its_own_folder() {
        let caps = [
            "storage::read",
            "storage::write",
            "storage::delete",
            "storage::list",
        ];
        let media = in_memory_media();
        let first = with_services(dummy_ctx(&caps), media.clone());
        let mut second = first.clone();
        second.plugin_name = "other".into();

        kernel_command(
            &first,
            "storage::write",
            serde_json::json!({ "key": "a/b.txt", "text": "hello" }),
        )
        .await
        .unwrap();
        let read = kernel_command(
            &first,
            "storage::read",
            serde_json::json!({ "key": "a/b.txt" }),
        )
        .await
        .unwrap();
        assert_eq!(read["data"]["text"], "hello");
        // Stored under the plugin's folder, invisible to another plugin.
        assert!(
            media
                .exists(&aether_storage::MediaKey::parse("plugins/test/a/b.txt").unwrap())
                .await
                .unwrap()
        );
        let hidden = kernel_command(
            &second,
            "storage::read",
            serde_json::json!({ "key": "a/b.txt" }),
        )
        .await
        .unwrap();
        assert!(
            hidden["data"].is_null(),
            "another plugin's file is simply not there"
        );
        let theirs = kernel_command(&second, "storage::list", serde_json::json!({}))
            .await
            .unwrap();
        assert_eq!(theirs["data"], serde_json::json!([]));
        let mine = kernel_command(&first, "storage::list", serde_json::json!({}))
            .await
            .unwrap();
        assert_eq!(
            mine["data"],
            serde_json::json!([{ "key": "a/b.txt", "size": 5 }])
        );

        for bad in ["../other/x", "a/../../x", "/x", ""] {
            let refused = kernel_command(
                &first,
                "storage::write",
                serde_json::json!({ "key": bad, "text": "x" }),
            )
            .await;
            assert!(
                matches!(refused, Err(HostError::InvalidPayload(_))),
                "{bad}: {refused:?}"
            );
        }

        kernel_command(
            &first,
            "storage::write",
            serde_json::json!({ "key": "bin", "base64": "AAEC" }),
        )
        .await
        .unwrap();
        let bin = kernel_command(
            &first,
            "storage::read",
            serde_json::json!({ "key": "bin", "encoding": "base64" }),
        )
        .await
        .unwrap();
        assert_eq!(bin["data"]["base64"], "AAEC");
        kernel_command(
            &first,
            "storage::delete",
            serde_json::json!({ "key": "bin" }),
        )
        .await
        .unwrap();
        let gone = kernel_command(&first, "storage::read", serde_json::json!({ "key": "bin" }))
            .await
            .unwrap();
        assert!(gone["data"].is_null());
    }

    #[tokio::test]
    async fn storage_and_cache_say_so_when_the_call_has_no_services() {
        let ctx = dummy_ctx(&["storage::list", "cache::get"]);
        assert!(matches!(
            kernel_command(&ctx, "storage::list", serde_json::json!({})).await,
            Err(HostError::Message(_))
        ));
        assert!(matches!(
            kernel_command(&ctx, "cache::get", serde_json::json!({ "key": "k" })).await,
            Err(HostError::Message(_))
        ));
    }
}
