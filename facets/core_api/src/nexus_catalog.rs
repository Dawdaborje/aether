//! The Nexus catalog: which compiled pages a person may open, grouped by workspace
//! (`nexus/docs/design/architecture.md` section 7.1).
//!
//! The handler in `nexus_api` loads the pieces (installed plugins, workspaces, roles, compiled pages); [`build`] decides.
//! It is pure so the rules can be tested without a database:
//!
//! * A page is listed only to someone its roles let in (`roles::allows_in_plugin`, as the web menus do).
//! * A page the person may see but this app cannot open (needs a widget the catalog lacks) goes to `unavailable`.
//!   A page they may **not** see is never mentioned, so `unavailable` cannot reveal what exists (NXS-SEC-83).
//! * A group is presentation only. A group with no listed page is left out. A plugin outside any workspace is its own
//!   group, labelled with the plugin's label.
//!
//! Compiled pages are read from `views/<plugin>/<version>/nexus/<page id>.json`, written by the page compiler.

use std::collections::BTreeMap;

use aether_core::app_dir::AppDir;
use aether_core::roles::allows_in_plugin;
use serde_json::{Value, json};

/// The widget catalog this server knows (v1). A page that needs another one cannot be opened by any app of this version.
pub const WIDGETS_V1: [&str; 22] = [
    "row", "column", "rows", "columns", "spacer", "scroll", "grid", "master_detail", "section", "responsive", "text", "icon",
    "image", "button", "text_input", "search_input", "checkbox", "selection", "list", "record_detail", "form", "empty_state",
];

/// A compiled page is at most this big (NXS-SEC-16), and a plugin has at most this many.
const MAX_PAGE_BYTES: u64 = 1 << 20;
const MAX_PAGES_PER_PLUGIN: usize = 500;

pub struct Plugin {
    pub name: String,
    pub label: String,
    pub workspace: Option<String>,
}

pub struct Workspace {
    pub name: String,
    pub label: Option<String>,
    pub icon: Option<String>,
}

/// One compiled page and the plugin whose directory it was found in.
pub struct Artifact {
    pub plugin: String,
    pub page: Value,
}

/// What the catalog needs of a page, once it has checked the page is what its directory says it is.
struct Entry {
    id: String,
    title: Value,
    route: String,
    revision: String,
    requires: Vec<String>,
    icon: Option<String>,
    priority: Option<i64>,
    home_card: bool,
}

fn entry(artifact: &Artifact) -> Option<Entry> {
    let page = &artifact.page;
    let text = |key: &str| page.get(key)?.as_str().map(str::to_string);
    let id = text("id")?;
    // NXS-SEC-14: a page is its own plugin's, and its id says so.
    let own = page.get("plugin")?.as_str()? == artifact.plugin && id.starts_with(&format!("{}.", artifact.plugin));
    let plain_id = id.len() <= 128 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.'));
    let route = text("route").filter(|r| r.starts_with('/') && !r.starts_with("//") && !r.contains("://"))?;
    let title = page.get("title")?;
    if !(own && plain_id && page.get("schema")?.as_u64()? == 1 && title.get("key")?.is_string() && title.get("default")?.is_string()) {
        return None;
    }
    let requires = page.get("requires_widgets")?.as_array()?.iter().map(|w| w.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?;
    let home_card = page.get("home_card").and_then(Value::as_bool).unwrap_or(false);
    Some(Entry {
        id,
        title: json!({ "key": title["key"], "default": title["default"] }),
        route,
        revision: text("revision").filter(|r| !r.is_empty())?,
        requires,
        icon: text("icon"),
        priority: page.get("priority").and_then(Value::as_i64),
        home_card,
    })
}

/// Does the page's `roles` let this person see it? The one role `everyone` opens a page to every member of the
/// organization, for pages whose operations decide for themselves what a person gets (an employee's own leave: someone who
/// is not an employee gets an empty list). Anything else is a plugin role, as on the web.
fn may_see(user_roles: &[String], page: &Value, plugin: &str, org_roles: &[String]) -> bool {
    let roles = roles_of(page);
    roles == ["everyone"] || allows_in_plugin(user_roles, &roles, plugin, org_roles)
}

fn roles_of(page: &Value) -> Vec<String> {
    page.get("roles")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|r| r.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// `erp_sales` → `Erp Sales`, for a workspace nobody labelled.
fn humanize(name: &str) -> String {
    name.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| w[..1].to_uppercase() + &w[1..])
        .collect::<Vec<_>>()
        .join(" ")
}

/// The catalog body (without its `etag`, which depends on who asks).
pub fn build(plugins: &[Plugin], workspaces: &[Workspace], artifacts: &[Artifact], user_roles: &[String], org_roles: &[String]) -> Value {
    let mut pages: BTreeMap<String, Value> = BTreeMap::new();
    let mut unavailable: BTreeMap<String, Value> = BTreeMap::new();
    // group id -> (label, icon, [(title, page id)])
    let mut groups: BTreeMap<String, (String, Option<String>, Vec<(String, String)>)> = BTreeMap::new();

    for artifact in artifacts {
        let Some(page) = entry(artifact) else {
            log::warn!("nexus catalog: a compiled page of `{}` is not valid and was skipped", artifact.plugin);
            continue;
        };
        if !may_see(user_roles, &artifact.page, &artifact.plugin, org_roles) {
            continue;
        }
        let missing: Vec<&String> = page.requires.iter().filter(|w| !WIDGETS_V1.contains(&w.as_str())).collect();
        if !missing.is_empty() {
            unavailable.insert(page.id.clone(), json!({ "id": page.id, "reason": "widgets_unsupported", "missing_widgets": missing }));
            continue;
        }
        let Some(plugin) = plugins.iter().find(|p| p.name == artifact.plugin) else { continue };
        let (group, label, icon) = match &plugin.workspace {
            Some(name) => {
                let ws = workspaces.iter().find(|w| &w.name == name);
                (name.clone(), ws.and_then(|w| w.label.clone()).unwrap_or_else(|| humanize(name)), ws.and_then(|w| w.icon.clone()))
            }
            None => (plugin.name.clone(), plugin.label.clone(), None),
        };
        let title = page.title["default"].as_str().unwrap_or("").to_string();
        groups.entry(group).or_insert((label, icon, Vec::new())).2.push((title, page.id.clone()));
        let mut listing = json!({ "id": page.id, "title": page.title, "route": page.route, "revision": page.revision });
        // Extra fields only when set, so an ordinary page keeps the lean wire shape.
        if let Some(icon) = &page.icon {
            listing["icon"] = json!(icon);
        }
        if let Some(priority) = page.priority {
            listing["priority"] = json!(priority);
        }
        if page.home_card {
            listing["home_card"] = json!(true);
        }
        pages.insert(page.id.clone(), listing);
    }

    let mut listed: Vec<(String, String, Value)> = groups
        .into_iter()
        .map(|(id, (label, icon, mut members))| {
            members.sort_by_key(|(title, id)| (title.to_lowercase(), id.clone()));
            let ids: Vec<&String> = members.iter().map(|(_, id)| id).collect();
            let mut group = json!({ "id": id, "label": label, "pages": ids });
            if let Some(icon) = icon {
                group["icon"] = json!(icon);
            }
            (label.to_lowercase(), id, group)
        })
        .collect();
    listed.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));

    json!({
        "groups": listed.into_iter().map(|(_, _, group)| group).collect::<Vec<_>>(),
        "pages": pages.into_values().collect::<Vec<_>>(),
        "unavailable": unavailable.into_values().collect::<Vec<_>>(),
    })
}

/// The compiled page `id`, if this person may open it: it is valid, its roles let them in, and it needs only widgets this
/// server knows. Every other case is `None`, so a page that is hidden looks like one that does not exist (NXS-SEC-83).
pub fn open<'a>(artifacts: &'a [Artifact], id: &str, user_roles: &[String], org_roles: &[String]) -> Option<&'a Artifact> {
    artifacts.iter().find(|artifact| {
        entry(artifact).is_some_and(|page| page.id == id && page.requires.iter().all(|w| WIDGETS_V1.contains(&w.as_str())))
            && may_see(user_roles, &artifact.page, &artifact.plugin, org_roles)
    })
}

// shortcut: the directory is read on every catalog request; cache by (plugin, version) like the launcher does if it shows up in profiles.
/// The compiled pages of one installed plugin revision. Anything that is not a small JSON file is ignored.
pub async fn load(layout: &AppDir, plugin: &str, version: &str) -> Vec<Artifact> {
    let Ok(dir) = layout.views_dir(plugin, version) else { return Vec::new() };
    let Ok(mut entries) = tokio::fs::read_dir(dir.join("nexus")).await else { return Vec::new() };
    let mut found = Vec::new();
    while let Ok(Some(file)) = entries.next_entry().await {
        if found.len() >= MAX_PAGES_PER_PLUGIN {
            log::warn!("nexus catalog: `{plugin}` has more than {MAX_PAGES_PER_PLUGIN} compiled pages; the rest are ignored");
            break;
        }
        let path = file.path();
        if path.extension().is_none_or(|e| e != "json") || !file.metadata().await.is_ok_and(|m| m.is_file() && m.len() <= MAX_PAGE_BYTES) {
            continue;
        }
        if let Some(page) = tokio::fs::read(&path).await.ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) {
            found.push(Artifact { plugin: plugin.to_string(), page });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn plugin(name: &str, label: &str, workspace: Option<&str>) -> Plugin {
        Plugin { name: name.into(), label: label.into(), workspace: workspace.map(str::to_string) }
    }

    fn page(plugin: &str, id: &str, title: &str, roles: &[&str], widgets: &[&str]) -> Artifact {
        Artifact {
            plugin: plugin.into(),
            page: json!({
                "schema": 1, "id": id, "plugin": plugin, "revision": "r1", "route": format!("/{}", id.replace('.', "/")),
                "title": { "key": format!("{id}.title"), "default": title },
                "roles": roles, "requires_widgets": widgets,
            }),
        }
    }

    fn ids(v: &Value, key: &str) -> Vec<String> {
        v[key].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect()
    }

    fn setup() -> (Vec<Plugin>, Vec<Workspace>) {
        (
            vec![plugin("hrms", "HR", Some("hr")), plugin("payroll", "Payroll", Some("hr")), plugin("contracts", "Contracts", None)],
            vec![Workspace { name: "hr".into(), label: Some("Human Resources".into()), icon: Some("users".into()) }],
        )
    }

    #[test]
    fn pages_are_grouped_by_workspace_and_ordered() {
        let (plugins, workspaces) = setup();
        let artifacts = [
            page("payroll", "payroll.slips", "Payslips", &[], &["list"]),
            page("hrms", "hrms.dashboard", "Dashboard", &[], &["grid"]),
            page("contracts", "contracts.list", "Contracts", &[], &["list"]),
        ];
        let roles = own(&["hrms.user", "payroll.user", "contracts.sales"]);
        let catalog = build(&plugins, &workspaces, &artifacts, &roles, &roles);
        let groups = catalog["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!((groups[0]["id"].as_str(), groups[0]["label"].as_str()), (Some("contracts"), Some("Contracts")), "own group, plugin label");
        assert_eq!(groups[0].get("icon"), None);
        assert_eq!((groups[1]["id"].as_str(), groups[1]["label"].as_str(), groups[1]["icon"].as_str()), (Some("hr"), Some("Human Resources"), Some("users")));
        assert_eq!(groups[1]["pages"], json!(["hrms.dashboard", "payroll.slips"]), "two plugins in one workspace, by title");
        assert_eq!(ids(&catalog, "pages"), ["contracts.list", "hrms.dashboard", "payroll.slips"]);
        assert_eq!(catalog["pages"][1]["title"], json!({ "key": "hrms.dashboard.title", "default": "Dashboard" }));
    }

    #[test]
    fn an_unlabelled_workspace_gets_a_readable_name() {
        let plugins = [plugin("crm", "CRM", Some("erp_sales"))];
        let roles = own(&["crm.user"]);
        let catalog = build(&plugins, &[], &[page("crm", "crm.leads", "Leads", &[], &["list"])], &roles, &roles);
        assert_eq!(catalog["groups"][0]["label"], "Erp Sales");
    }

    #[test]
    fn a_page_for_everyone_opens_without_any_role_and_nothing_else_does() {
        let artifacts = [page("hr", "hr.me", "Me", &["everyone"], &["list"]), page("hr", "hr.admin", "Admin", &["hr.boss"], &["list"]), page("hr", "hr.plain", "Plain", &[], &["list"])];
        let org = own(&[]);
        let opens = |id: &str| open(&artifacts, id, &own(&[]), &org).is_some();
        assert!(opens("hr.me"), "`everyone` needs no role");
        assert!(!opens("hr.admin") && !opens("hr.plain"), "a plugin role, or none, still needs one of the plugin's roles");
    }

    #[test]
    fn roles_decide_who_sees_a_page() {
        let (plugins, workspaces) = setup();
        let artifacts = [
            page("contracts", "contracts.list", "Contracts", &[], &["list"]),
            page("contracts", "contracts.admin", "Admin", &["contracts.admin"], &["list"]),
        ];
        let org = own(&["contracts.sales", "contracts.admin", "hrms.user"]);
        let seen = |roles: &[&str]| ids(&build(&plugins, &workspaces, &artifacts, &own(roles), &org), "pages");
        assert_eq!(seen(&["contracts.sales"]), ["contracts.list"], "the plugin's own role opens the open page only");
        assert_eq!(seen(&["contracts.sales", "contracts.admin"]), ["contracts.admin", "contracts.list"]);
        assert!(seen(&["hrms.user"]).is_empty(), "a role of another plugin opens nothing here");
        assert!(seen(&[]).is_empty(), "a member with no roles sees nothing");
    }

    #[test]
    fn a_page_opens_only_for_someone_the_catalog_would_list_it_to() {
        let artifacts = [
            page("contracts", "contracts.list", "Contracts", &[], &["list"]),
            page("contracts", "contracts.admin", "Admin", &["contracts.admin"], &["list"]),
            page("contracts", "contracts.future", "Future", &[], &["hologram"]),
            page("contracts", "hrms.list", "Elsewhere", &[], &["list"]),
        ];
        let org = own(&["contracts.sales", "contracts.admin"]);
        let opens = |id: &str, roles: &[&str]| open(&artifacts, id, &own(roles), &org).is_some();
        assert!(opens("contracts.list", &["contracts.sales"]));
        assert!(!opens("contracts.admin", &["contracts.sales"]), "hidden looks like missing");
        assert!(opens("contracts.admin", &["contracts.admin"]));
        assert!(!opens("contracts.future", &["contracts.admin"]), "a widget this server lacks");
        assert!(!opens("hrms.list", &["contracts.admin"]), "a page that is not its plugin's own");
        assert!(!opens("contracts.nope", &["contracts.admin"]));
    }

    #[test]
    fn a_page_the_caller_may_not_see_is_never_mentioned() {
        let (plugins, workspaces) = setup();
        let secret = page("contracts", "contracts.secret", "Secret", &["contracts.admin"], &["carousel"]);
        let org = own(&["contracts.sales", "contracts.admin"]);

        let outsider = build(&plugins, &workspaces, std::slice::from_ref(&secret), &own(&["contracts.sales"]), &org);
        assert_eq!(outsider, json!({ "groups": [], "pages": [], "unavailable": [] }), "not in unavailable either (NXS-SEC-83)");

        let admin = build(&plugins, &workspaces, &[secret], &own(&["contracts.admin"]), &org);
        assert_eq!(admin["unavailable"], json!([{ "id": "contracts.secret", "reason": "widgets_unsupported", "missing_widgets": ["carousel"] }]));
        assert_eq!(admin["groups"], json!([]), "an unavailable page is in no group");
    }

    #[test]
    fn a_workspace_with_nothing_to_show_is_left_out() {
        let (plugins, workspaces) = setup();
        let org = own(&["hrms.user", "contracts.sales"]);
        let artifacts = [page("hrms", "hrms.dashboard", "Dashboard", &["hrms.manager"], &["grid"])];
        let catalog = build(&plugins, &workspaces, &artifacts, &own(&["hrms.user"]), &org);
        assert_eq!(catalog["groups"], json!([]));
    }

    #[test]
    fn a_page_that_is_not_what_its_directory_says_is_skipped() {
        let (plugins, workspaces) = setup();
        let roles = own(&["contracts.sales", "hrms.user"]);
        let good = page("contracts", "contracts.list", "Contracts", &[], &["list"]);
        let mut bad = vec![
            page("hrms", "contracts.stolen", "In another plugin's directory", &[], &["list"]),
            page("contracts", "other.list", "Wrong prefix", &[], &["list"]),
            page("contracts", "contracts.Bad Id", "Bad id", &[], &["list"]),
        ];
        let mut with = |f: &dyn Fn(&mut Value)| {
            let mut a = page("contracts", "contracts.x", "X", &[], &["list"]);
            f(&mut a.page);
            bad.push(a);
        };
        with(&|p| p["route"] = json!("https://evil.example/x"));
        with(&|p| p["route"] = json!("//evil.example/x"));
        with(&|p| p["schema"] = json!(2));
        with(&|p| p["revision"] = json!(""));
        with(&|p| p["title"] = json!("no key"));
        with(&|p| p["requires_widgets"] = json!(["list", 5]));
        bad.push(good);
        let catalog = build(&plugins, &workspaces, &bad, &roles, &roles);
        assert_eq!(ids(&catalog, "pages"), ["contracts.list"]);
    }

    #[test]
    fn the_catalog_has_the_wire_shape_the_app_expects() {
        let (plugins, workspaces) = setup();
        let roles = own(&["contracts.sales"]);
        let catalog = build(&plugins, &workspaces, &[page("contracts", "contracts.list", "Contracts", &[], &["list"])], &roles, &roles);
        let mut keys: Vec<_> = catalog.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["groups", "pages", "unavailable"]);
        let entry = catalog["pages"][0].as_object().unwrap();
        let mut fields: Vec<_> = entry.keys().cloned().collect();
        fields.sort();
        assert_eq!(fields, ["id", "revision", "route", "title"], "no roles, no widgets, nothing the app should not see");
    }

    #[test]
    fn a_home_card_carries_its_flags_and_stays_hidden_without_the_role() {
        let (plugins, workspaces) = setup();
        let mut card = page("contracts", "contracts.pulse", "Pulse", &["contracts.sales"], &["list"]);
        card.page["home_card"] = json!(true);
        card.page["priority"] = json!(10);
        card.page["icon"] = json!("clock");
        let org = own(&["contracts.sales"]);

        let listed = build(&plugins, &workspaces, std::slice::from_ref(&card), &own(&["contracts.sales"]), &org);
        let entry = listed["pages"][0].as_object().unwrap();
        assert_eq!((entry["home_card"].as_bool(), entry["priority"].as_i64(), entry["icon"].as_str()), (Some(true), Some(10), Some("clock")));

        let hidden = build(&plugins, &workspaces, &[card], &own(&[]), &org);
        assert_eq!(hidden["pages"], json!([]), "no role, no card (NXS-SEC-83)");
    }

    #[tokio::test]
    async fn only_small_json_files_in_the_plugins_nexus_directory_are_loaded() {
        let root = std::env::temp_dir().join(format!("nexus_catalog_{}", aether_core::access::nexus_auth::random_id("t")));
        let layout = AppDir::new(&root);
        let dir = layout.views_dir("contracts", "1.0.0").unwrap().join("nexus");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("contracts.list.json"), serde_json::to_vec(&page("contracts", "contracts.list", "C", &[], &["list"]).page).unwrap()).unwrap();
        std::fs::write(dir.join("broken.json"), b"{").unwrap();
        std::fs::write(dir.join("notes.txt"), b"{}").unwrap();
        std::fs::write(dir.join("huge.json"), vec![b' '; (MAX_PAGE_BYTES + 1) as usize]).unwrap();
        std::fs::create_dir(dir.join("sub.json")).unwrap();

        let loaded = load(&layout, "contracts", "1.0.0").await;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].page["id"], "contracts.list");
        assert!(load(&layout, "contracts", "9.9.9").await.is_empty(), "no such revision");
        assert!(load(&layout, "../etc", "1.0.0").await.is_empty(), "no path traversal");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
