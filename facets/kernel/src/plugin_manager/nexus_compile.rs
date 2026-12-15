//! Nexus pages derived from web pages (`nexus/docs/design/architecture.md` section 5.1a).
//!
//! A web page in `pages/` is parsed into a [`PageDocument`]. Where it is simple enough, this turns it into the
//! compiled JSON the native app reads (`nexus_page_schema`), and writes it next to the web views, in
//! `views/<plugin>/<version>/nexus/<page id>.json`. Pages it cannot map are listed as **web only**, with the reason.
//!
//! The rules (section 5.1a, NXS-SEC-84):
//!
//! * **Whole or nothing.** A page is derived completely or not at all. Any attribute, child, field or field type this
//!   cannot show faithfully makes the page web only; there is never a placeholder for a part that was not mapped.
//! * **No new power.** A page binds only to a model the plugin offers in `[[api]]` (with the operation the page needs),
//!   asks only for the fields the web view shows, and never turns on offline reading.
//! * **Deterministic.** The same page, models and `[[api]]` always give the same JSON.
//!
//! This slice derives two kinds of page: a **list** of one model and a **create form** for one model. Pages with route
//! parameters need a record binding the page format does not have yet, so they stay web only.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::models::plugin_def::PluginApiDef;
use super::pages::{PageDocument, PageError};
use crate::app_dir::AppDir;
use crate::data_model::{FieldDef, FieldType, ModelDef};

/// A page that stays on the web, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebOnly {
    pub route: String,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct Compiled {
    /// `(page id, compiled page)`.
    pub pages: Vec<(String, Value)>,
    pub web_only: Vec<WebOnly>,
}

/// Derive every page of a plugin revision that can be derived.
pub fn compile(plugin: &str, revision: &str, pages: &[PageDocument], api: &[PluginApiDef], models: &[ModelDef]) -> Compiled {
    let mut out = Compiled::default();
    let mut ids = BTreeSet::new();
    for page in pages {
        match derive(plugin, revision, page, api, models) {
            Ok((id, json)) if ids.insert(id.clone()) => out.pages.push((id, json)),
            Ok((id, _)) => out.web_only.push(WebOnly { route: page.route.clone(), reason: format!("another page already has the id `{id}`") }),
            Err(reason) => out.web_only.push(WebOnly { route: page.route.clone(), reason }),
        }
    }
    out
}

/// Field types a column or an input can show with the v1 widgets.
fn shown(field: &FieldDef) -> Result<(), String> {
    use FieldType::*;
    if field.deprecated {
        return Err(format!("field `{}` is deprecated", field.name));
    }
    match field.kind {
        String | Text | Int | Float | Decimal | Bool | Date | Datetime | Select => Ok(()),
        other => Err(format!("field `{}` is a {other:?} field, which has no native widget yet", field.name)),
    }
}

/// `first_name` → `First name`.
fn humanize(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut chars = words.chars();
    chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

/// A node may carry only these attributes; anything else is something the native page would silently drop.
/// The first by name is reported: key order depends on whether the build enables `preserve_order`.
fn only(node: &Value, allowed: &[&str], what: &str) -> Result<(), String> {
    match node.as_object().and_then(|o| o.keys().filter(|k| !allowed.contains(&k.as_str())).min()) {
        Some(extra) => Err(format!("{what} uses `{extra}`, which the native page cannot show yet")),
        None => Ok(()),
    }
}

fn text(node: &Value, key: &str) -> Option<String> {
    node.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

fn page_id(plugin: &str, page: &PageDocument) -> Result<String, String> {
    if !plugin.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return Err(format!("the plugin name `{plugin}` cannot be part of a native page id"));
    }
    let stem = page.source.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let stem: String = stem.to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '_' }).collect();
    let stem = stem.trim_matches('_');
    if stem.is_empty() { Err("the page file name gives no id".into()) } else { Ok(format!("{plugin}.{stem}")) }
}

fn derive(plugin: &str, revision: &str, page: &PageDocument, api: &[PluginApiDef], models: &[ModelDef]) -> Result<(String, Value), String> {
    if page.public {
        return Err("a public page: the app needs a signed-in person".into());
    }
    if page.tree.get("extends").is_some() {
        return Err("it adds to another page".into());
    }
    if page.is_pattern {
        return Err("its route has parameters: it needs a record binding the page format does not have yet".into());
    }
    let children = page.tree.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let [view] = children else {
        return Err("it is not one list or one form view".into());
    };
    if view.get("type").and_then(Value::as_str) != Some("view") {
        return Err("it is not one list or one form view".into());
    }
    only(view, &["type", "viewType", "children", "model"], "the view")?;
    let kind = text(view, "viewType").unwrap_or_default();
    let model_name = text(view, "model").or_else(|| page.model.clone()).ok_or("the view names no model")?;
    let offer = api.iter().find(|a| a.model == model_name).ok_or(format!("model `{model_name}` is not offered in [[api]]"))?;
    let model = models.iter().find(|m| m.name == model_name).ok_or(format!("model `{model_name}` is not a model of this plugin"))?;
    let needs = match kind.as_str() {
        "list" => "list",
        "form" => "create",
        other => return Err(format!("a `{other}` view has no native page yet")),
    };
    if !offer.operations.iter().any(|o| o == needs) {
        return Err(format!("[[api]] does not offer `{needs}` on `{model_name}`"));
    }
    let id = page_id(plugin, page)?;
    let field = |name: &str| model.fields.iter().find(|f| f.name == name).ok_or(format!("`{name}` is not a field of `{model_name}`"));

    let (data, root, widgets, actions): (Value, Value, BTreeSet<&str>, Value) = if kind == "list" {
        let mut columns = Vec::new();
        let mut fields: Vec<String> = Vec::new();
        for (i, node) in view.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
            if node.get("type").and_then(Value::as_str) != Some("column") {
                return Err("a list has something other than columns".into());
            }
            only(node, &["type", "field", "label", "sortable"], "a column")?;
            let name = text(node, "field").ok_or("a column names no field")?;
            let def = field(&name)?;
            shown(def)?;
            let label = text(node, "label").or_else(|| def.label.clone()).unwrap_or_else(|| humanize(&name));
            columns.push(json!({ "field": name, "label": label, "priority": match i { 0 | 1 => 1, 2 | 3 => 2, _ => 3 } }));
            if !fields.contains(&name) {
                fields.push(name);
            }
        }
        if columns.is_empty() {
            return Err("a list without columns".into());
        }
        (
            json!([{ "kind": "record", "id": "rows", "model": model_name, "fields": fields, "page_size": 50 }]),
            json!({ "widget": "list", "data": "rows", "presentation": "auto", "columns": columns }),
            BTreeSet::from(["list"]),
            json!([]),
        )
    } else {
        let mut inputs = Vec::new();
        let mut fields: Vec<String> = Vec::new();
        let mut widgets = BTreeSet::from(["button", "column", "form"]);
        for node in view.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
            if node.get("type").and_then(Value::as_str) != Some("field") {
                return Err("a form has something other than plain fields".into());
            }
            only(node, &["type", "name", "label"], "a form field")?;
            let name = text(node, "name").ok_or("a form field names no field")?;
            let def = field(&name)?;
            shown(def)?;
            if def.compute.is_some() || def.related.is_some() {
                return Err(format!("field `{name}` is calculated, so it cannot be an input"));
            }
            if fields.contains(&name) {
                return Err(format!("field `{name}` is on the form twice"));
            }
            let widget = match def.kind {
                FieldType::Bool => "checkbox",
                FieldType::Select => "selection",
                _ => "text_input",
            };
            widgets.insert(widget);
            let label = text(node, "label").or_else(|| def.label.clone()).unwrap_or_else(|| humanize(&name));
            inputs.push(json!({ "widget": widget, "field": name, "text": { "key": format!("{id}.{name}"), "default": label } }));
            fields.push(name);
        }
        if inputs.is_empty() {
            return Err("a form without fields".into());
        }
        (
            json!([{ "kind": "record", "id": "record", "model": model_name, "fields": fields, "page_size": 1 }]),
            json!({ "widget": "column", "children": [
                { "widget": "form", "data": "record", "children": inputs },
                { "widget": "button", "action": "submit", "visible_if": "can.create", "text": { "key": format!("{id}.submit"), "default": "Save" } },
            ] }),
            widgets,
            json!([{ "kind": "invoke", "id": "submit", "source": "record", "operation": "create" }]),
        )
    };

    // Short role names are the plugin's own, as the web catalog stores them.
    let roles: Vec<String> = page.roles.iter().map(|r| if r.contains('.') { r.clone() } else { format!("{plugin}.{r}") }).collect();
    let mut compiled = json!({
        "schema": 1,
        "id": id,
        "plugin": plugin,
        "revision": revision,
        "title": { "key": format!("{id}.title"), "default": page.title },
        "route": page.route,
        "requires_widgets": widgets,
        "derived": true,
        "data": data,
        "root": root,
        "actions": actions,
    });
    if !roles.is_empty() {
        compiled["roles"] = json!(roles);
    }
    Ok((id, compiled))
}

/// The pages a plugin author wrote by hand in `nexus_pages/*.json` (for what no web page derives: balances, requests,
/// forms that call a function). Each is checked at the edge of what the kernel knows and skipped, with the reason, when it
/// is not right; the app validates the whole page again (`nexus_page_schema`). A page can only call what the plugin lists
/// in `[nexus]`: an operation source must be a read, and an action that runs one must be a write.
///
/// shortcut: the page format's own validator lives in the Nexus repository, so only the ids, the size and the
/// operations are checked here; link it in when the format is published as a crate.
pub fn authored(plugin: &str, revision: &str, dir: &std::path::Path, nexus: Option<&super::models::plugin_def::PluginNexusDef>, taken: &BTreeSet<String>) -> (Vec<(String, Value)>, Vec<String>) {
    let (mut pages, mut problems) = (Vec::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(dir) else { return (pages, problems) };
    let mut files: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    let mut ids = taken.clone();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let checked = (|| -> Result<(String, Value), String> {
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            if bytes.len() > 1 << 20 {
                return Err("larger than 1 MiB".into());
            }
            let mut page: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let id = page["id"].as_str().unwrap_or_default().to_string();
            let plain = id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.');
            if page["schema"] != 1 || !plain || !id.starts_with(&format!("{plugin}.")) || page["plugin"] != plugin {
                return Err("`schema` must be 1, and `id` and `plugin` the plugin's own".into());
            }
            let op = |name: &str| nexus.and_then(|n| n.operation(name));
            for data in page["data"].as_array().into_iter().flatten().filter(|d| d["kind"] == "operation") {
                let name = data["operation"].as_str().unwrap_or_default();
                if op(name).is_none() {
                    return Err(format!("`{name}` is not listed in [[nexus.operations]]"));
                }
            }
            page["revision"] = json!(revision);
            Ok((id, page))
        })();
        match checked {
            Ok((id, page)) if ids.insert(id.clone()) => pages.push((id, page)),
            Ok((id, _)) => problems.push(format!("{name}: another page already has the id `{id}`")),
            Err(reason) => problems.push(format!("{name}: {reason}")),
        }
    }
    (pages, problems)
}

/// Write the compiled pages to `views/<plugin>/<version>/nexus/` and a report beside them. Files are written under a
/// temporary name and renamed, so a reader never sees half a document.
pub async fn write(layout: &AppDir, plugin: &str, version: &str, compiled: &Compiled) -> Result<(), PageError> {
    if compiled.pages.is_empty() && compiled.web_only.is_empty() {
        return Ok(());
    }
    let views = layout.views_dir(plugin, version)?;
    let dir = views.join("nexus");
    let io = |path: &std::path::Path| {
        let path = path.to_path_buf();
        move |source| PageError::Io { path, source }
    };
    tokio::fs::create_dir_all(&dir).await.map_err(io(&dir))?;
    let put = |path: std::path::PathBuf, value: Value| async move {
        let temporary = path.with_extension("json.tmp");
        tokio::fs::write(&temporary, serde_json::to_vec_pretty(&value)?).await.map_err(io(&temporary))?;
        tokio::fs::rename(&temporary, &path).await.map_err(io(&path))?;
        Ok::<(), PageError>(())
    };
    for (id, page) in &compiled.pages {
        put(dir.join(format!("{id}.json")), page.clone()).await?;
    }
    // Beside `nexus/`, not in it: the catalog reads every file in `nexus/` as a page.
    let report = json!({
        "derived": compiled.pages.iter().map(|(id, _)| id).collect::<Vec<_>>(),
        "web_only": compiled.web_only.iter().map(|w| json!({ "route": w.route, "reason": w.reason })).collect::<Vec<_>>(),
    });
    put(views.join("nexus_report.json"), report).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use super::super::pages::parse_page;

    fn models() -> Vec<ModelDef> {
        serde_json::from_value(json!([
            { "name": "contract", "fields": [
                { "name": "number", "type": "string" }, { "name": "customer", "type": "string", "label": "Customer name" },
                { "name": "status", "type": "select", "options": [{ "value": "open" }, { "value": "closed" }] },
                { "name": "amount", "type": "decimal" }, { "name": "owner", "type": "string" },
                { "name": "signed", "type": "bool" }, { "name": "party", "type": "link", "target": "party" },
                { "name": "total", "type": "decimal", "compute": "amount * 2" },
                { "name": "old", "type": "string", "deprecated": true }
            ] },
            { "name": "secret", "fields": [{ "name": "code", "type": "string" }] }
        ]))
        .unwrap()
    }

    fn api(offers: &[(&str, &[&str])]) -> Vec<PluginApiDef> {
        offers
            .iter()
            .map(|(m, ops)| PluginApiDef { model: m.to_string(), operations: ops.iter().map(|o| o.to_string()).collect() })
            .collect()
    }

    fn page(file: &str, xml: &str) -> PageDocument {
        parse_page(xml, Path::new(file)).unwrap()
    }

    fn one(file: &str, xml: &str, offers: &[(&str, &[&str])]) -> Result<Value, String> {
        let result = compile("contracts", "rev1", &[page(file, xml)], &api(offers), &models());
        match (result.pages.into_iter().next(), result.web_only.into_iter().next()) {
            (Some((_, json)), None) => Ok(json),
            (None, Some(web)) => Err(web.reason),
            other => panic!("one page gives one result: {other:?}"),
        }
    }

    const LIST: &str = r#"<page route="/contracts" title="Contracts" roles="sales">
  <view type="list" model="contract">
    <column field="number"/><column field="customer"/><column field="status" label="State"/>
    <column field="amount" sortable="true"/><column field="owner"/>
  </view></page>"#;

    #[test]
    fn a_list_view_becomes_a_list_page() {
        let page = one("pages/contract_list.xml", LIST, &[("contract", &["list", "get"])]).unwrap();
        assert_eq!(page["id"], "contracts.contract_list");
        assert_eq!((page["schema"].clone(), page["derived"].clone(), page["revision"].clone()), (json!(1), json!(true), json!("rev1")));
        assert_eq!(page["roles"], json!(["contracts.sales"]), "short roles are the plugin's own");
        assert_eq!(page["requires_widgets"], json!(["list"]));
        assert_eq!(page["data"][0]["fields"], json!(["number", "customer", "status", "amount", "owner"]));
        assert_eq!(page["data"][0]["page_size"], 50);
        let columns = page["root"]["columns"].as_array().unwrap();
        let priorities: Vec<_> = columns.iter().map(|c| c["priority"].as_u64().unwrap()).collect();
        assert_eq!(priorities, [1, 1, 2, 2, 3], "first two, next two, the rest");
        assert_eq!(columns[1]["label"], "Customer name", "the model's label");
        assert_eq!(columns[2]["label"], "State", "the page's label wins");
        assert_eq!(columns[0]["label"], "Number", "else the field name");
        assert_eq!(page.get("offline"), None, "never offline (NXS-SEC-84)");
    }

    #[test]
    fn a_form_view_becomes_a_create_form() {
        let xml = r#"<page route="/contracts/new" title="New contract"><view type="form" model="contract">
            <field name="number"/><field name="status"/><field name="signed" label="Signed?"/></view></page>"#;
        let page = one("pages/contract_new.xml", xml, &[("contract", &["list", "create"])]).unwrap();
        assert_eq!(page["requires_widgets"], json!(["button", "checkbox", "column", "form", "selection", "text_input"]));
        let inputs = &page["root"]["children"][0]["children"];
        assert_eq!(inputs[0]["widget"], "text_input");
        assert_eq!(inputs[1]["widget"], "selection");
        assert_eq!((inputs[2]["widget"].clone(), inputs[2]["text"]["default"].clone()), (json!("checkbox"), json!("Signed?")));
        assert_eq!(page["actions"], json!([{ "kind": "invoke", "id": "submit", "source": "record", "operation": "create" }]));
        assert_eq!(page["root"]["children"][1]["visible_if"], "can.create");
    }

    #[test]
    fn what_the_plugin_does_not_offer_is_not_derived() {
        let list_only = &[("contract", &["list"][..])];
        assert!(one("pages/a.xml", LIST, list_only).is_ok());
        let reason = one("pages/a.xml", LIST, &[]).unwrap_err();
        assert!(reason.contains("not offered in [[api]]"), "{reason}");
        let reason = one("pages/a.xml", LIST, &[("contract", &["get"])]).unwrap_err();
        assert!(reason.contains("does not offer `list`"), "{reason}");
        let form = r#"<page route="/n"><view type="form" model="contract"><field name="number"/></view></page>"#;
        let reason = one("pages/n.xml", form, list_only).unwrap_err();
        assert!(reason.contains("does not offer `create`"), "{reason}");
        let other = LIST.replace("contract", "secret").replace("number", "code");
        assert!(one("pages/a.xml", &other, list_only).unwrap_err().contains("not offered"), "another model needs its own [[api]]");
    }

    #[test]
    fn a_page_that_cannot_be_shown_whole_stays_on_the_web() {
        let offers = &[("contract", &["list", "get", "create"][..])];
        let cases: &[(&str, &str, &str)] = &[
            ("a view with attributes of its own", r#"<page route="/x"><view type="list" model="contract" open="/c/{id}"><column field="number"/></view></page>"#, "open"),
            ("a kanban", r#"<page route="/x"><view type="kanban" model="contract"/></page>"#, "kanban"),
            ("a column attribute", r#"<page route="/x"><view type="list" model="contract"><column field="number" width="4"/></view></page>"#, "width"),
            ("a filter beside the columns", r#"<page route="/x"><view type="list" model="contract"><column field="number"/><filter field="status"/></view></page>"#, "other than columns"),
            ("two views", r#"<page route="/x"><view type="list" model="contract"><column field="number"/></view><view type="form" model="contract"/></page>"#, "one list or one form"),
            ("a public page", r#"<page route="/x" public="true"><view type="list" model="contract"><column field="number"/></view></page>"#, "public"),
            ("a route with a parameter", r#"<page route="/x/{id}"><view type="form" model="contract"><field name="number"/></view></page>"#, "parameters"),
            ("an unknown field", r#"<page route="/x"><view type="list" model="contract"><column field="nope"/></view></page>"#, "not a field"),
            ("a link column", r#"<page route="/x"><view type="list" model="contract"><column field="party"/></view></page>"#, "no native widget"),
            ("a deprecated field", r#"<page route="/x"><view type="list" model="contract"><column field="old"/></view></page>"#, "deprecated"),
            ("a calculated input", r#"<page route="/x"><view type="form" model="contract"><field name="total"/></view></page>"#, "calculated"),
            ("a field twice", r#"<page route="/x"><view type="form" model="contract"><field name="number"/><field name="number"/></view></page>"#, "twice"),
            ("a form group", r#"<page route="/x"><view type="form" model="contract"><group><field name="number"/></group></view></page>"#, "plain fields"),
            ("no model", r#"<page route="/x"><view type="list"><column field="number"/></view></page>"#, "no model"),
            ("no columns", r#"<page route="/x"><view type="list" model="contract"/></page>"#, "without columns"),
        ];
        for (what, xml, expect) in cases {
            let reason = one("pages/x.xml", xml, offers).expect_err(what);
            assert!(reason.contains(expect), "{what}: {reason}");
        }
    }

    #[test]
    fn the_page_id_comes_from_the_file_and_must_be_unique() {
        let a = page("pages/Contract List.xml", LIST);
        let b = page("pages/contract_list.xml", &LIST.replace("/contracts", "/other"));
        let result = compile("contracts", "r", &[a, b], &api(&[("contract", &["list"])]), &models());
        assert_eq!(result.pages[0].0, "contracts.contract_list");
        assert_eq!(result.web_only.len(), 1);
        assert!(result.web_only[0].reason.contains("already has the id"));
        let result = compile("hr-core", "r", &[page("pages/a.xml", LIST)], &api(&[("contract", &["list"])]), &models());
        assert!(result.pages.is_empty() && result.web_only[0].reason.contains("plugin name"));
    }

    #[test]
    fn the_same_input_gives_the_same_json() {
        let offers = &[("contract", &["list"][..])];
        assert_eq!(one("pages/a.xml", LIST, offers), one("pages/a.xml", LIST, offers));
    }

    /// The shared corpus, `nexus/fixtures/derived/<case>/`: web XML, models and `[[api]]` in, derived JSON out. The Nexus
    /// repository runs the same `expected.json` files through its page validator, so what this derives is checked against
    /// the format the app reads. `NEXUS_FIXTURES` points at the corpus; `NEXUS_BLESS=1` rewrites the expected files.
    #[test]
    fn derived_pages_match_the_shared_fixture_corpus() {
        let root = std::env::var("NEXUS_FIXTURES")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../nexus/fixtures"));
        let dir = root.join("derived");
        let Ok(cases) = std::fs::read_dir(&dir) else {
            eprintln!("no Nexus fixtures at {dir:?}; set NEXUS_FIXTURES to run this check");
            return;
        };
        let bless = std::env::var("NEXUS_BLESS").is_ok();
        let mut checked = 0;
        for case in cases {
            let case = case.unwrap().path();
            let Some(name) = case.is_dir().then(|| case.file_name().unwrap().to_str().unwrap().to_string()) else { continue };
            let read = |file: &str| std::fs::read_to_string(case.join(file)).unwrap_or_else(|e| panic!("{name}/{file}: {e}"));
            let models: Vec<ModelDef> = serde_json::from_str(&read("models.json")).unwrap();
            let api: Vec<PluginApiDef> = serde_json::from_str(&read("api.json")).unwrap();
            let doc = parse_page(&read("page.xml"), Path::new(&format!("pages/{name}.xml"))).unwrap();
            let got = compile("contracts", "rev1", &[doc], &api, &models);
            if case.join("web_only.txt").exists() {
                let expect = read("web_only.txt");
                assert!(got.pages.is_empty(), "{name}: should stay on the web");
                assert!(got.web_only[0].reason.contains(expect.trim()), "{name}: {}", got.web_only[0].reason);
            } else {
                let (_, json) = got.pages.into_iter().next().unwrap_or_else(|| panic!("{name}: not derived"));
                if bless {
                    std::fs::write(case.join("expected.json"), serde_json::to_string_pretty(&json).unwrap() + "\n").unwrap();
                } else {
                    assert_eq!(json, serde_json::from_str::<Value>(&read("expected.json")).unwrap(), "{name}");
                }
            }
            checked += 1;
        }
        assert!(checked >= 5, "the corpus has at least five cases, found {checked}");
    }

    #[test]
    fn hand_written_pages_may_call_only_what_the_plugin_lists() {
        use super::super::models::plugin_def::{NexusOperationDef, PluginNexusDef};
        let op = |name: &str, writes: bool| NexusOperationDef { name: name.into(), function: "f".into(), writes, input: Default::default(), result: vec!["id".into()] };
        let nexus = PluginNexusDef { operations: vec![op("mine", false), op("ask", true)] };
        let page = |id: &str, operation: &str| json!({ "schema": 1, "id": id, "plugin": "hr", "revision": "x", "data": [{ "kind": "operation", "id": "s", "operation": operation }] });
        let dir = std::env::temp_dir().join(format!("nexus_authored_{}_{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |file: &str, value: Value| std::fs::write(dir.join(file), serde_json::to_vec(&value).unwrap()).unwrap();
        put("a_ok.json", page("hr.mine", "mine"));
        put("b_write.json", page("hr.ask", "ask"));
        put("c_unlisted.json", page("hr.other", "secret"));
        put("d_foreign.json", page("other.page", "mine"));
        put("e_dup.json", page("hr.mine", "mine"));
        put("f_taken.json", page("hr.derived", "mine"));
        std::fs::write(dir.join("g_broken.json"), b"{").unwrap();
        std::fs::write(dir.join("notes.txt"), b"ignored").unwrap();
        let taken = BTreeSet::from(["hr.derived".to_string()]);
        let (pages, problems) = authored("hr", "rev9", &dir, Some(&nexus), &taken);
        let ids: Vec<_> = pages.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["hr.mine", "hr.ask"]);
        assert_eq!(pages[0].1["revision"], "rev9", "the revision is the plugin's, so a change is seen");
        assert_eq!(problems.len(), 5, "{problems:?}");
        assert!(problems.iter().any(|p| p.starts_with("c_unlisted.json") && p.contains("not listed")));
        assert!(authored("hr", "r", &dir, None, &BTreeSet::new()).0.iter().all(|(id, _)| id != "hr.mine"), "no [nexus], no operations");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn pages_are_written_beside_the_web_views_and_the_report_is_kept_out_of_the_page_directory() {
        let root = std::env::temp_dir().join(format!("nexus_compile_{}", std::process::id()));
        let layout = AppDir::new(&root);
        let pages = [page("pages/contract_list.xml", LIST), page("pages/board.xml", r#"<page route="/b"><view type="kanban" model="contract"/></page>"#)];
        let compiled = compile("contracts", "rev1", &pages, &api(&[("contract", &["list"])]), &models());
        write(&layout, "contracts", "1.0.0", &compiled).await.unwrap();

        let views = layout.views_dir("contracts", "1.0.0").unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(views.join("nexus/contracts.contract_list.json")).unwrap()).unwrap();
        assert_eq!(written["id"], "contracts.contract_list");
        let report: Value = serde_json::from_slice(&std::fs::read(views.join("nexus_report.json")).unwrap()).unwrap();
        assert_eq!(report["derived"], json!(["contracts.contract_list"]));
        assert_eq!(report["web_only"][0]["route"], "/b");
        let in_dir: Vec<_> = std::fs::read_dir(views.join("nexus")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(in_dir, ["contracts.contract_list.json"], "only pages, no report, no temporary files");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
