//! `document::render`: a Typst template of the plugin and data it already has, as a PDF. The template is a
//! `.typ` file in the plugin's `documents/` folder and may load only the files of that folder and the ones
//! named in `files`. Nothing is read from the database here (see `docs/architecture/document_generation.md`).
//!
//! A long table of records is printed with `export::run` (`format: "pdf"`), which reads the rows itself.

use std::collections::BTreeMap;

use aether_document::{DocumentError, Job, Limits};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};

use super::context::PluginHostContext;
use super::db::parse_req;
use super::error::HostError;
use crate::plugin_manager::revisions;

/// The folder of a plugin that holds its templates and what they load.
pub const DOCUMENTS_DIR: &str = "documents";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenderRequest {
    template: String,
    #[serde(default)]
    data: JsonValue,
    /// Pictures and other files for the template: the name it loads them by, and the media key.
    #[serde(default)]
    files: BTreeMap<String, String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    filename: Option<String>,
}

pub(super) fn host_error(error: DocumentError) -> HostError {
    match error {
        DocumentError::Template(message) => HostError::InvalidPayload(message),
        other => HostError::Message(other.to_string()),
    }
}

/// A job for the plugin's template `name`, with every file of its `documents/` folder.
pub(super) async fn template_job(ctx: &PluginHostContext, name: &str) -> Result<Job, HostError> {
    if !name.ends_with(".typ") {
        return Err(HostError::InvalidPayload(format!("`{name}` is not a template that can be rendered; use a `.typ` file")));
    }
    let services = ctx.services()?;
    let (Some((layout, version)), Some(core)) = (&services.package, &services.core) else {
        return Err(HostError::Message("the plugin's templates cannot be read here".into()));
    };
    let mut response = core
        .query("SELECT VALUE revision ?? version FROM plugins WHERE name = $name AND version = $version AND is_active = true LIMIT 1;")
        .bind(("name", ctx.plugin_name.clone()))
        .bind(("version", version.clone()))
        .await?
        .check()?;
    let folder = response.take::<Vec<String>>(0)?.into_iter().next().unwrap_or_else(|| version.clone());
    let unreadable = |error: String| {
        log::error!("documents of `{}` {version}: {error}", ctx.plugin_name);
        HostError::Message("the plugin's templates cannot be read".into())
    };
    let index = revisions::read_index(layout, &ctx.plugin_name, &folder).await.map_err(|e| unreadable(e.to_string()))?;
    let mut files = BTreeMap::new();
    for (path, entry) in index.iter().flat_map(|index| &index.files) {
        // Only names from the plugin's own index are opened, so a request cannot reach another path.
        if let Some(short) = path.strip_prefix(DOCUMENTS_DIR).and_then(|rest| rest.strip_prefix('/')) {
            let file = layout.root().join(revisions::relative_path(&ctx.plugin_name, entry, path));
            files.insert(short.to_string(), tokio::fs::read(&file).await.map_err(|e| unreadable(format!("{}: {e}", file.display())))?);
        }
    }
    let source = files
        .get(name)
        .ok_or_else(|| HostError::InvalidPayload(format!("the plugin has no template `{DOCUMENTS_DIR}/{name}`")))
        .and_then(|bytes| String::from_utf8(bytes.clone()).map_err(|_| HostError::InvalidPayload(format!("`{name}` is not UTF-8 text"))))?;
    Ok(Job { name: name.to_string(), source, files, ..Job::default() })
}

/// A download name made of safe characters, ending in `.pdf`.
fn pdf_name(wanted: Option<&str>, template: &str) -> String {
    let stem = template.rsplit('/').next().unwrap_or(template).trim_end_matches(".typ");
    let wanted = wanted.map(|name| name.strip_suffix(".pdf").unwrap_or(name)).unwrap_or(stem);
    let safe: String = wanted.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '-' }).take(120).collect();
    let safe = safe.trim_matches([' ', '.', '-']);
    format!("{}.pdf", if safe.is_empty() { "document" } else { safe })
}

/// `document::render { template, data, files?, format?, filename? }`: `{ filename, content_type, data }`, the
/// file in base64, as `report::export` answers.
pub async fn render(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("document::render")?;
    let req: RenderRequest = parse_req(payload)?;
    if let Some(format) = req.format.as_deref().filter(|format| *format != "pdf") {
        return Err(HostError::InvalidPayload(format!("format must be pdf, not `{format}`")));
    }
    let mut job = template_job(ctx, &req.template).await?;
    job.data = req.data;
    for (name, key) in req.files {
        // The plugin's own rights on the file, and its `media::read` capability, apply.
        let read = super::media_guard::read(ctx, &json!({ "key": key })).await?;
        let bytes = STANDARD.decode(read["data"]["base64"].as_str().unwrap_or_default()).map_err(|e| HostError::Message(e.to_string()))?;
        job.files.insert(name, bytes);
    }
    let filename = pdf_name(req.filename.as_deref(), &req.template);
    let done = aether_document::render(job, Limits::default()).await.map_err(host_error)?;
    Ok(json!({ "ok": true, "data": {
        "filename": filename,
        "content_type": "application/pdf",
        "data": STANDARD.encode(&done.pdf),
    } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_download_name_is_safe_and_ends_in_pdf() {
        assert_eq!(pdf_name(None, "invoices/standard.typ"), "standard.pdf");
        assert_eq!(pdf_name(Some("INV-0042.pdf"), "a.typ"), "INV-0042.pdf");
        assert_eq!(pdf_name(Some("../a\"b\r\n"), "a.typ"), "a-b.pdf");
        assert_eq!(pdf_name(Some("///"), "a.typ"), "document.pdf");
    }
}
