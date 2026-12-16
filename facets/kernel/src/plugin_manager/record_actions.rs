//! Built-in record actions every list and detail page offers: delete, archive and unarchive, and
//! (for a model that keeps a history) undo.
//!
//! They are reserved plugin function names (`kernel.delete_records`, `kernel.archive_records`,
//! `kernel.unarchive_records`) handled by the kernel itself, not by the plugin's code. They run
//! through the plugin's host context, so the caller's model grants, the model's `rules/` and the
//! data-access audit apply exactly as if the plugin had made the same `db::delete` / `db::update`
//! call: a model whose rules do not allow `delete` refuses it, per record, with the reason.
//!
//! Payload: `{ "model": "po", "ids": ["…"] }`. Answer: `{ "done": [...], "failed": [{ "id", "error" }] }`.
//! Archiving sets the model's `active` field (a bool); a model without one cannot be archived.
//!
//! `kernel.import_start`, `_status`, `_result`, `_undo`, `_templates` and `_guess` are the list's
//! Import screen: the same payloads and answers (the `data` part) as the `import::*` commands, for
//! models whose file says `import` (the others are the plugin's own to fill). `kernel.import_ready`
//! `{ model }` answers `{ importable }`, so a list knows whether to offer Import.
//!
//! `kernel.export_run`, `_status` and `_ready` are the same for Export, for models whose file says
//! `"export": true`. `_run` takes only what says which records and how to write them.

use serde_json::{Value, json};

use crate::kernel::{PluginHostContext, kernel_command};

/// Most records one action may touch.
const MAX_IDS: usize = 200;

pub const DELETE: &str = "kernel.delete_records";
pub const ARCHIVE: &str = "kernel.archive_records";
pub const UNARCHIVE: &str = "kernel.unarchive_records";
/// Take back the caller's own last change to each record (`history::undo`).
pub const UNDO: &str = "kernel.undo_records";

/// The importer behind every list's Import screen: `kernel.import_<op>` is `import::<op>`.
const IMPORT_OPS: [&str; 6] = ["start", "status", "result", "undo", "templates", "guess"];

/// The `import::*` command a reserved `kernel.import_*` name stands for.
fn import_command(function: &str) -> Option<String> {
    let op = function.strip_prefix("kernel.import_")?;
    (IMPORT_OPS.contains(&op) || op == "ready").then(|| format!("import::{op}"))
}

/// The `export::*` command a reserved `kernel.export_*` name stands for.
fn export_command(function: &str) -> Option<String> {
    let op = function.strip_prefix("kernel.export_")?;
    ["run", "status", "ready"].contains(&op).then(|| format!("export::{op}"))
}

/// The keys of `export::run` a browser may send. Never `on_done`: it would let the caller choose a
/// function of the plugin for the kernel to run.
const EXPORT_KEYS: [&str; 7] = ["model", "filter", "fields", "format", "include_id", "notation", "locale"];

/// Whether the model the payload names takes imports from its lists (`import` in its model file).
fn importable(host: &PluginHostContext, payload: &Value) -> bool {
    let model = payload.get("model").and_then(Value::as_str).unwrap_or_default();
    host.model(model).and_then(|grant| grant.schema.as_ref()).is_some_and(|schema| schema.import.is_some())
}

/// Whether the model the payload names offers Export (`"export": true` in its model file).
fn exportable(host: &PluginHostContext, payload: &Value) -> bool {
    let model = payload.get("model").and_then(Value::as_str).unwrap_or_default();
    host.model(model).and_then(|grant| grant.schema.as_ref()).is_some_and(|schema| schema.export)
}

/// `Some(answer)` when `function` is one of the built-in record actions, `None` otherwise.
pub async fn run(
    host: &PluginHostContext,
    function: &str,
    payload: &Value,
) -> Option<Result<Value, String>> {
    if let Some(command) = import_command(function) {
        return Some(import(host, &command, payload).await);
    }
    if let Some(command) = export_command(function) {
        return Some(export(host, &command, payload).await);
    }
    let archived = match function {
        DELETE => None,
        ARCHIVE => Some(true),
        UNARCHIVE => Some(false),
        UNDO => return Some(undo(host, payload).await),
        _ => return None,
    };
    Some(apply(host, payload, archived).await)
}

async fn apply(
    host: &PluginHostContext,
    payload: &Value,
    archived: Option<bool>,
) -> Result<Value, String> {
    let model = payload
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .ok_or("name the model of the records")?;
    let ids: Vec<&str> = payload
        .get("ids")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if ids.is_empty() {
        return Err("select at least one record".into());
    }
    if ids.len() > MAX_IDS {
        return Err(format!("an action takes at most {MAX_IDS} records at a time"));
    }
    let mut done = Vec::new();
    let mut failed = Vec::new();
    for id in ids {
        let outcome = match archived {
            None => kernel_command(host, "db::delete", json!({ "model": model, "id": id })).await,
            Some(flag) => {
                kernel_command(
                    host,
                    "db::update",
                    json!({ "model": model, "id": id, "data": { "active": !flag } }),
                )
                .await
            }
        };
        match outcome {
            Ok(_) => done.push(json!(id)),
            Err(error) => failed.push(json!({ "id": id, "error": error.to_string() })),
        }
    }
    Ok(json!({ "done": done, "failed": failed }))
}

/// Import is the kernel's own action, like undo: the plugin need not declare `import::run`. Every row
/// is still written as the person, through the plugin's model grants and the model's rules, and a
/// job is only ever visible to the person who started it.
async fn import(host: &PluginHostContext, command: &str, payload: &Value) -> Result<Value, String> {
    if command == "import::ready" {
        return Ok(json!({ "importable": importable(host, payload) }));
    }
    // A job (status, result, undo) is only ever the person's own; the rest name a model.
    let about_a_job = matches!(command, "import::status" | "import::result" | "import::undo");
    if !about_a_job && !importable(host, payload) {
        let model = payload.get("model").and_then(Value::as_str).unwrap_or_default();
        return Err(format!("`{model}` does not take imports"));
    }
    let mut host = host.clone();
    host.granted_capabilities.insert("import::run".into());
    // Not the caller's to choose: the kernel would run whatever function `on_done` named.
    let mut payload = payload.clone();
    if let Some(map) = payload.as_object_mut() {
        map.remove("on_done");
        map.remove("ref");
    }
    let reply = kernel_command(&host, command, payload)
        .await
        .map_err(|e| e.to_string())?;
    Ok(reply.get("data").cloned().unwrap_or(reply))
}

/// Export from a list is the kernel's own action too: it reads through the person's grants and the
/// model's rules, and a job is only ever visible to the person who started it.
async fn export(host: &PluginHostContext, command: &str, payload: &Value) -> Result<Value, String> {
    if command == "export::ready" {
        return Ok(json!({ "exportable": exportable(host, payload) }));
    }
    let mut payload = payload.clone();
    if command == "export::run" {
        if !exportable(host, &payload) {
            let model = payload.get("model").and_then(Value::as_str).unwrap_or_default();
            return Err(format!("`{model}` does not offer export"));
        }
        if let Some(map) = payload.as_object_mut() {
            map.retain(|key, _| EXPORT_KEYS.contains(&key.as_str()));
        }
    }
    let mut host = host.clone();
    host.granted_capabilities.insert("export::run".into());
    let reply = kernel_command(&host, command, payload).await.map_err(|e| e.to_string())?;
    Ok(reply.get("data").cloned().unwrap_or(reply))
}

/// Undo is the kernel's own action, so it may use `history::undo` without the plugin declaring the
/// capability; the model grants, the model's rules and the audit still apply, because the undo is
/// an ordinary update made through the same context.
async fn undo(host: &PluginHostContext, payload: &Value) -> Result<Value, String> {
    let model = payload
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .ok_or("name the model of the records")?;
    let ids: Vec<&str> = payload
        .get("ids")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if ids.is_empty() {
        return Err("select at least one record".into());
    }
    if ids.len() > MAX_IDS {
        return Err(format!("an action takes at most {MAX_IDS} records at a time"));
    }
    let mut host = host.clone();
    host.granted_capabilities.insert("history::restore".into());
    let mut done = Vec::new();
    let mut failed = Vec::new();
    for id in ids {
        match kernel_command(&host, "history::undo", json!({ "model": model, "id": id })).await {
            Ok(_) => done.push(json!(id)),
            Err(error) => failed.push(json!({ "id": id, "error": error.to_string() })),
        }
    }
    Ok(json!({ "done": done, "failed": failed }))
}

#[cfg(test)]
mod tests {
    use super::{export_command, import_command};

    #[test]
    fn only_the_known_export_names_reach_the_exporter() {
        assert_eq!(export_command("kernel.export_run").as_deref(), Some("export::run"));
        assert_eq!(export_command("kernel.export_ready").as_deref(), Some("export::ready"));
        assert_eq!(export_command("kernel.export_delete"), None);
        assert_eq!(export_command("export_run"), None);
    }

    #[test]
    fn only_the_known_import_names_reach_the_importer() {
        assert_eq!(
            import_command("kernel.import_guess").as_deref(),
            Some("import::guess")
        );
        assert_eq!(
            import_command("kernel.import_start").as_deref(),
            Some("import::start")
        );
        assert_eq!(import_command("kernel.import_ready").as_deref(), Some("import::ready"));
        assert_eq!(import_command("kernel.import_run"), None);
        assert_eq!(import_command("kernel.delete_records"), None);
        assert_eq!(import_command("import_guess"), None);
    }
}
