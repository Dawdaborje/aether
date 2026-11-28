//! Sign-in screens a theme plugin ships as XML under `screens/<name>.xml`.
//!
//! ```xml
//! <screen name="login" layout="split">
//!   <aside tone="primary" side="left">
//!     <brand/>
//!     <heading level="2">Welcome back</heading>
//!     <text>Pick up where you left off.</text>
//!     <image src="assets/brand/hero.svg" alt=""/>
//!   </aside>
//!   <main>
//!     <heading level="1">Sign in</heading>
//!     <login-form/>
//!     <oauth-buttons/>
//!   </main>
//! </screen>
//! ```
//!
//! The server keeps the screen as JSON in the theme's `shell.screens.<name>`; the web app
//! draws it, and the forms keep working as they do on the built-in screens.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::components::{ComponentDocument, ComponentRegistry, expand_tree, registry_from_documents};
use super::shell_defs::{ShellDefError, list_files};
use super::themes::{is_asset_reference, is_identifier, is_safe_href};
use super::xml_tree::{Node, compile_xml};

pub const SCREENS_DIR: &str = "screens";

/// The screens a theme may replace.
pub const SCREEN_NAMES: &[&str] = &["login", "register", "forgot-password", "reset-password"];
/// `overlay` lays the main panel over the screen's `background`, full bleed.
const LAYOUTS: &[&str] = &["split", "center", "stack", "overlay"];
const TONES: &[&str] = &["default", "muted", "primary"];
const ALIGNS: &[&str] = &["start", "center", "end"];
const ROW_ALIGNS: &[&str] = &["start", "center", "end", "between"];
const GAPS: &[&str] = &["sm", "md", "lg"];
/// How wide the main panel's column is.
const WIDTHS: &[&str] = &["sm", "md", "lg"];
/// Blocks that hold other blocks.
const CONTAINERS: &[&str] = &["row", "column", "card", "section"];
/// Blocks in a panel, counting those inside containers.
const MAX_BLOCKS: usize = 40;
/// How deep containers nest.
const MAX_DEPTH: usize = 4;
const MAX_TEXT: usize = 400;

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenDef {
    pub name: String,
    pub source: PathBuf,
    pub definition: Value,
}

pub async fn discover_screens(
    package_dir: &Path,
    plugin: &str,
    components: &[ComponentDocument],
) -> Result<Vec<ScreenDef>, ShellDefError> {
    let files = list_files(package_dir, SCREENS_DIR, &["xml"]).await?;
    let registry = registry_from_documents(plugin, components);
    let mut found: Vec<ScreenDef> = Vec::with_capacity(files.len());
    for file in files {
        let relative = file.strip_prefix(package_dir).unwrap_or(&file).to_path_buf();
        let text = tokio::fs::read_to_string(&file)
            .await
            .map_err(|source| ShellDefError::Io { path: file.clone(), source })?;
        let def = parse_screen(&text, &relative, plugin, &registry)?;
        if found.iter().any(|existing| existing.name == def.name) {
            return Err(ShellDefError::Invalid {
                path: relative,
                reason: format!("screen `{}` is declared more than once", def.name),
            });
        }
        found.push(def);
    }
    Ok(found)
}

/// Parse a screen. `<use component="…">` is expanded first, against `components`: the theme
/// plugin's own (`plugin`), as no other plugin's are known when a visitor sees the screen. The
/// expanded screen is then checked like one written out by hand, so a component can only add
/// what a screen may hold.
pub fn parse_screen(
    xml: &str,
    source: &Path,
    plugin: &str,
    components: &ComponentRegistry,
) -> Result<ScreenDef, ShellDefError> {
    let invalid = |reason: String| ShellDefError::Invalid { path: source.to_path_buf(), reason };
    let root = compile_xml(xml, source).map_err(|error| invalid(error.to_string()))?;
    let expanded = expand_tree(&root.into_json(), plugin, components).map_err(|error| invalid(error.to_string()))?;
    let root = node_from_json(&expanded).map_err(invalid)?;
    let definition = screen(root).map_err(invalid)?;
    let name = definition["name"].as_str().unwrap_or_default().to_string();
    let file_stem = source.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
    if file_stem != name {
        return Err(ShellDefError::Invalid {
            path: source.to_path_buf(),
            reason: format!("the file is named `{file_stem}.xml` but the screen is `{name}`"),
        });
    }
    Ok(ScreenDef { name, source: source.to_path_buf(), definition })
}

/// The element tree back from [`Node::into_json`] (after components are expanded).
fn node_from_json(value: &Value) -> Result<Node, String> {
    let object = value.as_object().ok_or("a component must expand to elements")?;
    let tag = object.get("type").and_then(Value::as_str).ok_or("an element has no name")?.to_string();
    let mut attributes = Vec::new();
    let mut children = Vec::new();
    let mut text = None;
    for (key, value) in object {
        match key.as_str() {
            "type" => {}
            "children" => {
                for child in value.as_array().ok_or("`children` must be a list")? {
                    children.push(node_from_json(child)?);
                }
            }
            "text" => text = value.as_str().map(str::to_string),
            _ => {
                let key = if key == "viewType" { "type".to_string() } else { key.clone() };
                let value = match value {
                    Value::String(text) => text.clone(),
                    Value::Bool(flag) => flag.to_string(),
                    Value::Number(number) => number.to_string(),
                    _ => return Err(format!("`<{tag}>`: `{key}` must be text")),
                };
                attributes.push((key, value));
            }
        }
    }
    Ok(Node { tag, attributes, children, text })
}

fn screen(root: Node) -> Result<Value, String> {
    if root.tag != "screen" {
        return Err(format!("the root element must be `<screen>`, not `<{}>`", root.tag));
    }
    let name = root.attribute("name").unwrap_or_default().to_string();
    if !SCREEN_NAMES.contains(&name.as_str()) {
        return Err(format!("`name` must be one of {}", SCREEN_NAMES.join(", ")));
    }
    for (key, _) in &root.attributes {
        if !["name", "layout", "background"].contains(&key.as_str()) {
            return Err(format!("`<screen>` has no attribute `{key}`"));
        }
    }
    let layout = root.attribute("layout").unwrap_or("split");
    if !LAYOUTS.contains(&layout) {
        return Err(format!("`layout` must be one of {}", LAYOUTS.join(", ")));
    }
    let mut out = Map::new();
    out.insert("name".into(), json!(name));
    out.insert("layout".into(), json!(layout));
    if let Some(background) = root.attribute("background") {
        if !is_asset_reference(background) {
            return Err("`background` must be a file under `assets/` or an https URL".into());
        }
        out.insert("background".into(), json!(background));
    }
    let mut has_main = false;
    for child in root.children {
        let part = child.tag.clone();
        match part.as_str() {
            "aside" | "main" => {
                if out.contains_key(&part) {
                    return Err(format!("`<{part}>` appears twice"));
                }
                has_main |= part == "main";
                let value = panel(child, &part, &name).map_err(|reason| format!("`<{part}>`: {reason}"))?;
                out.insert(part, value);
            }
            _ => return Err(format!("unknown element `<{part}>`; use `<aside>` and `<main>`")),
        }
    }
    if !has_main {
        return Err("a screen needs a `<main>`".into());
    }
    Ok(Value::Object(out))
}

/// Check `<aside>` or `<main>`: its attributes, then its blocks (containers included).
fn panel(node: Node, part: &str, screen: &str) -> Result<Value, String> {
    if node.text.is_some() {
        return Err("holds text; put blocks inside it".into());
    }
    let mut out = Map::new();
    for (key, value) in &node.attributes {
        let ok = match (part, key.as_str()) {
            (_, "tone") => TONES.contains(&value.as_str()),
            (_, "align") => ALIGNS.contains(&value.as_str()),
            (_, "background") => is_asset_reference(value),
            (_, "id") => is_identifier(value),
            ("aside", "side") => ["left", "right"].contains(&value.as_str()),
            ("main", "width") => WIDTHS.contains(&value.as_str()),
            _ => return Err(format!("no attribute `{key}`")),
        };
        if !ok {
            return Err(format!("`{key}` is not valid"));
        }
        out.insert(key.clone(), json!(value));
    }
    let mut count = 0;
    let blocks = blocks(node.children, screen, 1, &mut count)?;
    out.insert("blocks".into(), Value::Array(blocks));
    Ok(Value::Object(out))
}

fn blocks(children: Vec<Node>, screen: &str, depth: usize, count: &mut usize) -> Result<Vec<Value>, String> {
    children
        .into_iter()
        .enumerate()
        .map(|(index, child)| {
            *count += 1;
            if *count > MAX_BLOCKS {
                return Err(format!("more than {MAX_BLOCKS} blocks"));
            }
            block(child, screen, depth, count).map_err(|reason| format!("block {index}: {reason}"))
        })
        .collect()
}

fn check_text(text: &str) -> Result<(), String> {
    if text.chars().count() > MAX_TEXT {
        return Err(format!("text is longer than {MAX_TEXT} characters"));
    }
    Ok(())
}

fn block(node: Node, screen: &str, depth: usize, count: &mut usize) -> Result<Value, String> {
    let tag = node.tag.clone();
    let container = CONTAINERS.contains(&tag.as_str());
    if !container && !node.children.is_empty() {
        return Err(format!("`<{tag}>` cannot hold other elements"));
    }
    if container && depth > MAX_DEPTH {
        return Err(format!("containers nest at most {MAX_DEPTH} deep"));
    }
    let allowed: &[&str] = match tag.as_str() {
        "brand" => &["label", "show_logo"],
        "heading" => &["level", "align"],
        "text" => &["muted", "align"],
        "image" => &["src", "alt"],
        "link" => &["label", "href"],
        "divider" | "spacer" => &[],
        "row" => &["gap", "align", "wrap"],
        "column" => &["gap", "align"],
        "card" => &["tone"],
        "section" => &["tone", "background", "align"],
        "login-form" | "oauth-buttons" if screen == "login" => &[],
        "registration-notice" if screen == "register" => &[],
        "forgot-password-notice" if screen == "forgot-password" => &[],
        "reset-password-form" if screen == "reset-password" => &[],
        "login-form"
        | "oauth-buttons"
        | "registration-notice"
        | "forgot-password-notice"
        | "reset-password-form" => {
            return Err(format!("`<{tag}>` does not belong on the `{screen}` screen"));
        }
        _ => return Err(format!("unknown block `<{tag}>`")),
    };
    let mut props = Map::new();
    let mut id = None;
    for (key, value) in &node.attributes {
        if key == "id" {
            if !is_identifier(value) {
                return Err("`id` must be lowercase letters, digits, `-` and `_`".into());
            }
            id = Some(value.clone());
            continue;
        }
        if !allowed.contains(&key.as_str()) {
            return Err(format!("`<{tag}>` has no attribute `{key}`"));
        }
        check_text(value)?;
        let ok = match (tag.as_str(), key.as_str()) {
            ("heading", "level") => ["1", "2", "3"].contains(&value.as_str()),
            ("text", "muted") | ("brand", "show_logo") | ("row", "wrap") => ["true", "false"].contains(&value.as_str()),
            ("image", "src") | ("section", "background") => is_asset_reference(value),
            ("link", "href") => is_safe_href(value),
            ("row" | "column", "gap") => GAPS.contains(&value.as_str()),
            ("row", "align") => ROW_ALIGNS.contains(&value.as_str()),
            (_, "align") => ALIGNS.contains(&value.as_str()),
            (_, "tone") => TONES.contains(&value.as_str()),
            _ => true,
        };
        if !ok {
            return Err(format!("`{tag} {key}` is not valid"));
        }
        let value = match value.as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "1" | "2" | "3" if key == "level" => json!(value.parse::<u8>().unwrap_or(1)),
            _ => json!(value),
        };
        props.insert(key.clone(), value);
    }
    if tag == "image" && !props.contains_key("src") {
        return Err("`<image>` needs `src`".into());
    }
    if tag == "link" && (!props.contains_key("href") || !props.contains_key("label")) {
        return Err("`<link>` needs `href` and `label`".into());
    }
    if let Some(text) = node.text {
        if !["heading", "text"].contains(&tag.as_str()) {
            return Err(format!("`<{tag}>` cannot hold text"));
        }
        check_text(&text)?;
        props.insert("text".into(), json!(text));
    }
    let mut block = Map::new();
    block.insert("type".into(), json!(tag));
    if let Some(id) = id {
        block.insert("id".into(), json!(id));
    }
    if !props.is_empty() {
        block.insert("props".into(), Value::Object(props));
    }
    if container {
        block.insert("blocks".into(), Value::Array(blocks(node.children, screen, depth + 1, count)?));
    }
    Ok(Value::Object(block))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGIN: &str = r#"<screen name="login" layout="split">
        <aside tone="primary"><brand/><heading level="2">Hi</heading><image src="assets/hero.svg" alt=""/></aside>
        <main><heading level="1">Sign in</heading><login-form/><oauth-buttons/><link href="/register" label="Create account"/></main>
    </screen>"#;

    #[test]
    fn reads_a_login_screen() {
        let def = parse_screen(LOGIN, Path::new("screens/login.xml"), "sea", &ComponentRegistry::new()).unwrap();
        assert_eq!(def.definition["layout"], "split");
        assert_eq!(def.definition["aside"]["tone"], "primary");
        assert_eq!(def.definition["main"]["blocks"][0]["props"]["text"], "Sign in");
        assert_eq!(def.definition["main"]["blocks"][1]["type"], "login-form");
    }

    #[test]
    fn reads_the_other_screens() {
        for (name, block) in [
            ("forgot-password", "forgot-password-notice"),
            ("reset-password", "reset-password-form"),
            ("register", "registration-notice"),
        ] {
            let xml = format!(r#"<screen name="{name}" layout="center"><main><{block}/></main></screen>"#);
            let path = format!("screens/{name}.xml");
            assert!(parse_screen(&xml, Path::new(&path), "sea", &ComponentRegistry::new()).is_ok(), "{name}");
            let wrong = format!(r#"<screen name="login"><main><{block}/></main></screen>"#);
            assert!(parse_screen(&wrong, Path::new("screens/login.xml"), "sea", &ComponentRegistry::new()).is_err(), "{block} on login");
        }
    }

    fn parse(xml: &str) -> Result<Value, ShellDefError> {
        parse_screen(xml, Path::new("screens/login.xml"), "sea", &ComponentRegistry::new()).map(|def| def.definition)
    }

    fn components(files: &[&str]) -> ComponentRegistry {
        let documents: Vec<_> = files
            .iter()
            .map(|xml| crate::plugin_manager::components::parse_component(xml, Path::new("components/x.xml")).unwrap())
            .collect();
        registry_from_documents("sea", &documents)
    }

    #[test]
    fn containers_backgrounds_and_ids() {
        let def = parse(
            r#"<screen name="login" layout="overlay" background="assets/bg.jpg">
                <main align="end" width="md" tone="muted" id="form-side">
                  <card tone="default" id="login-card">
                    <row gap="sm" align="between" wrap="true"><brand/><link href="/register" label="Sign up"/></row>
                    <column gap="lg" align="center"><heading level="1">%sign_in%</heading><login-form id="form"/></column>
                  </card>
                  <section tone="primary" background="https://cdn.example/x.png" align="center"><text>Hi</text></section>
                </main>
              </screen>"#,
        )
        .unwrap();
        assert_eq!(def["layout"], "overlay");
        assert_eq!(def["background"], "assets/bg.jpg");
        assert_eq!(def["main"]["align"], "end");
        assert_eq!(def["main"]["width"], "md");
        assert_eq!(def["main"]["id"], "form-side");
        let card = &def["main"]["blocks"][0];
        assert_eq!((card["type"].as_str(), card["id"].as_str()), (Some("card"), Some("login-card")));
        let row = &card["blocks"][0];
        assert_eq!(row["props"]["align"], "between");
        assert_eq!(row["props"]["wrap"], true);
        assert_eq!(row["blocks"][1]["type"], "link");
        let column = &card["blocks"][1];
        // `%key%` text is kept as written; the server translates it per request.
        assert_eq!(column["blocks"][0]["props"]["text"], "%sign_in%");
        assert_eq!(column["blocks"][1]["id"], "form");
        assert_eq!(def["main"]["blocks"][1]["props"]["background"], "https://cdn.example/x.png");
    }

    #[test]
    fn theme_components_expand_into_screens() {
        let registry = components(&[
            r#"<component name="promo"><card tone="primary"><heading level="2">{{title}}</heading><slot/></card></component>"#,
            r#"<component name="footer_links"><row gap="sm"><link href="/help" label="Help"/><link href="https://x.example" label="Status"/></row></component>"#,
        ]);
        let xml = r#"<screen name="login" layout="split">
            <aside><use component="promo" title="Welcome back"><text muted="true">Good to see you.</text></use></aside>
            <main><login-form/><use component="sea.footer_links"/></main>
          </screen>"#;
        let def = parse_screen(xml, Path::new("screens/login.xml"), "sea", &registry).unwrap().definition;
        let promo = &def["aside"]["blocks"][0];
        assert_eq!(promo["type"], "card");
        assert_eq!(promo["blocks"][0]["props"]["text"], "Welcome back");
        assert_eq!(promo["blocks"][1]["props"]["text"], "Good to see you.");
        assert_eq!(def["main"]["blocks"][1]["type"], "row");
        assert_eq!(def["main"]["blocks"][1]["blocks"][1]["props"]["href"], "https://x.example");
    }

    #[test]
    fn components_that_read_data_or_are_unknown_are_refused() {
        let registry = components(&[
            r#"<component name="people"><view type="list" model="person"/></component>"#,
            r#"<component name="loop_a"><use component="loop_b"/></component>"#,
            r#"<component name="loop_b"><use component="loop_a"/></component>"#,
        ]);
        let check = |body: &str| {
            let xml = format!(r#"<screen name="login"><main>{body}</main></screen>"#);
            parse_screen(&xml, Path::new("screens/login.xml"), "sea", &registry).map(|_| ()).unwrap_err().to_string()
        };
        assert!(check(r#"<use component="people"/>"#).contains("unknown block `<view>`"));
        assert!(check(r#"<use component="missing"/>"#).contains("unknown component `sea.missing`"));
        // Only the theme's own components: another plugin's are not there when visitors see the screen.
        assert!(check(r#"<use component="crm.card"/>"#).contains("unknown component `crm.card`"));
        assert!(check(r#"<use component="loop_a"/>"#).contains("cycle"));
    }

    #[test]
    fn refuses_bad_layout_pieces() {
        let bad = [
            r#"<screen name="login" background="http://x/y.png"><main/></screen>"#,
            r#"<screen name="login"><main width="huge"/></screen>"#,
            r#"<screen name="login"><main align="middle"/></screen>"#,
            r#"<screen name="login"><main><row gap="xl"/></main></screen>"#,
            r#"<screen name="login"><main><card tone="neon"/></main></screen>"#,
            r#"<screen name="login"><main><section background="javascript:x"/></main></screen>"#,
            r#"<screen name="login"><main><row><row><row><row><row/></row></row></row></row></main></screen>"#,
            r#"<screen name="login"><main><text id="Not An Id">x</text></main></screen>"#,
            r#"<screen name="login"><main><card>text in a card</card></main></screen>"#,
            r#"<screen name="login"><aside width="md"/><main/></screen>"#,
        ];
        for xml in bad {
            assert!(parse(xml).is_err(), "{xml}");
        }
        let many: String = (0..41).map(|_| "<spacer/>").collect();
        assert!(parse(&format!(r#"<screen name="login"><main><column>{many}</column></main></screen>"#)).is_err());
    }

    #[test]
    fn refuses_bad_screens() {
        let bad = [
            ("screens/login.xml", "<layout/>"),
            ("screens/login.xml", r#"<screen name="login"><aside/></screen>"#),
            ("screens/signup.xml", r#"<screen name="signup"><main/></screen>"#),
            ("screens/login.xml", r#"<screen name="register"><main/></screen>"#),
            ("screens/login.xml", r#"<screen name="login" layout="wall"><main/></screen>"#),
            ("screens/login.xml", r#"<screen name="login"><main><registration-notice/></main></screen>"#),
            ("screens/login.xml", r#"<screen name="login"><main><image src="http://x/y.png"/></main></screen>"#),
            ("screens/login.xml", r#"<screen name="login"><main><link href="javascript:alert(1)" label="x"/></main></screen>"#),
            ("screens/login.xml", r#"<screen name="login"><main><script/></main></screen>"#),
            ("screens/login.xml", r#"<screen name="login"><main><login-form>x</login-form></main></screen>"#),
        ];
        for (path, xml) in bad {
            assert!(parse_screen(xml, Path::new(path), "sea", &ComponentRegistry::new()).is_err(), "{xml}");
        }
    }
}
