//! An organization's edits to its active theme, without forking the theme plugin.
//!
//! An override is a part of a theme file's tokens (see [`super::themes`]): the values it holds
//! replace the theme's, objects are merged key by key, everything else comes from the theme.
//!
//! ```json
//! { "light": { "primary": "oklch(0.55 0.18 250)" }, "density": "compact",
//!   "type": { "roles": { "metric": { "weight": 300 } } } }
//! ```
//!
//! Only token groups may be overridden ([`GROUPS`]): no stylesheet, icons, layout, navigation or
//! screens, which stay in theme plugins. The merged result of each group is checked with the
//! same rules as a theme file, so an override can never produce a value a theme could not.

use serde::Serialize;
use serde_json::{Map, Value};

use super::theme_extras;
use super::themes::{is_safe_token_value, validate_palette, validate_shape, validate_type};

/// The key an override of the built-in default theme is stored under. Theme names start with a
/// letter, so no theme plugin can take it.
pub const BUILTIN_KEY: &str = "_builtin";

/// Largest override, as JSON text.
pub const MAX_BYTES: usize = 64 * 1024;

/// Deepest nesting of objects and lists in an override.
pub const MAX_DEPTH: usize = 6;

/// The token groups an override may change.
pub const GROUPS: &[&str] = &[
    "light",
    "dark",
    "radius",
    "font_sans",
    "font_mono",
    "font_heading",
    "density",
    "shape",
    "type",
    "elevation",
    "motion",
    "focus",
    "apps",
    "field",
    "table",
];

/// One thing wrong with an override: where (a JSON pointer) and what.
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

/// Check `override_` against the theme tokens `base`. Every problem is reported, not only the
/// first, so an editor can mark them all.
pub fn check(override_: &Value, base: &Value) -> Result<(), Vec<Problem>> {
    let Value::Object(groups) = override_ else {
        return Err(vec![Problem::new("", "the override must be a JSON object")]);
    };
    let size = serde_json::to_string(override_)
        .map(|text| text.len())
        .unwrap_or(usize::MAX);
    if size > MAX_BYTES {
        return Err(vec![Problem::new(
            "",
            format!("larger than {} KB", MAX_BYTES / 1024),
        )]);
    }
    if depth(override_) > MAX_DEPTH {
        return Err(vec![Problem::new(
            "",
            format!("nested deeper than {MAX_DEPTH} levels"),
        )]);
    }
    let mut problems = Vec::new();
    for (key, value) in groups {
        let path = format!("/{key}");
        if !GROUPS.contains(&key.as_str()) {
            problems.push(Problem::new(
                path,
                format!("`{key}` cannot be changed here"),
            ));
            continue;
        }
        if matches!(key.as_str(), "light" | "dark") {
            check_palette(key, value, base.get(key), &mut problems);
            continue;
        }
        let merged = merge(base.get(key), value);
        if let Err(message) = check_group(key, &merged) {
            problems.push(Problem::new(path, message));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// The theme tokens `base` with `override_` applied. A group that no longer passes its check
/// (the theme changed under the override) keeps the theme's value; its key is returned so the
/// caller can report it.
pub fn apply(base: &Value, override_: &Value) -> (Value, Vec<String>) {
    let mut tokens = match base {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    let mut dropped = Vec::new();
    let Value::Object(groups) = override_ else {
        return (Value::Object(tokens), dropped);
    };
    for (key, value) in groups {
        if !GROUPS.contains(&key.as_str()) {
            dropped.push(key.clone());
            continue;
        }
        let merged = merge(tokens.get(key), value);
        let valid = match key.as_str() {
            "light" | "dark" => merged
                .as_object()
                .is_some_and(|palette| validate_palette(palette).is_ok()),
            _ => check_group(key, &merged).is_ok(),
        };
        if valid {
            tokens.insert(key.clone(), merged);
        } else {
            dropped.push(key.clone());
        }
    }
    (Value::Object(tokens), dropped)
}

/// `light` or `dark`: an object of colour tokens. Each bad token gets its own path.
fn check_palette(key: &str, value: &Value, base: Option<&Value>, problems: &mut Vec<Problem>) {
    let Value::Object(tokens) = value else {
        problems.push(Problem::new(
            format!("/{key}"),
            "must be an object of colour tokens",
        ));
        return;
    };
    let before = problems.len();
    for (name, token) in tokens {
        let single = Map::from_iter([(name.clone(), token.clone())]);
        if let Err(message) = validate_palette(&single) {
            problems.push(Problem::new(
                format!("/{key}/{}", pointer_escape(name)),
                message,
            ));
        }
    }
    if problems.len() == before
        && let Value::Object(merged) = merge(base, value)
        && let Err(message) = validate_palette(&merged)
    {
        problems.push(Problem::new(format!("/{key}"), message));
    }
}

/// The check a theme file applies to the group `key` (any group but the palettes).
fn check_group(key: &str, value: &Value) -> Result<(), String> {
    match key {
        "radius" | "font_sans" | "font_mono" | "font_heading" => match value.as_str() {
            Some(text) if is_safe_token_value(text) => Ok(()),
            Some(_) => Err("must not contain `;`, braces, angle brackets or backslashes, and at most 200 characters".into()),
            None => Err("must be a string".into()),
        },
        "density" => match value.as_str() {
            Some("compact" | "comfortable" | "spacious") => Ok(()),
            _ => Err("must be \"compact\", \"comfortable\" or \"spacious\"".into()),
        },
        "shape" => validate_shape(value),
        "type" => validate_type(value),
        "elevation" => theme_extras::validate_elevation(value),
        "motion" => theme_extras::validate_motion(value),
        "focus" => theme_extras::validate_focus(value),
        "apps" => theme_extras::validate_apps(value),
        "field" => theme_extras::validate_field(value),
        "table" => theme_extras::validate_table(value),
        _ => Err(format!("`{key}` cannot be changed here")),
    }
}

/// `over` on top of `base`: objects merge key by key, any other value replaces.
fn merge(base: Option<&Value>, over: &Value) -> Value {
    match (base, over) {
        (Some(Value::Object(base)), Value::Object(over)) => {
            let mut merged = base.clone();
            for (key, value) in over {
                let next = merge(merged.get(key), value);
                merged.insert(key.clone(), next);
            }
            Value::Object(merged)
        }
        _ => over.clone(),
    }
}

fn depth(value: &Value) -> usize {
    match value {
        Value::Object(map) => 1 + map.values().map(depth).max().unwrap_or(0),
        Value::Array(list) => 1 + list.iter().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// A key as a JSON-pointer segment (RFC 6901).
fn pointer_escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base() -> Value {
        json!({
            "light": { "primary": "#336699", "background": "#ffffff" },
            "dark": { "primary": "#99bbdd", "background": "#000000" },
            "radius": "0.375rem",
            "font_sans": "Inter, sans-serif",
            "type": { "roles": { "metric": { "weight": 600, "size": "2rem" } } }
        })
    }

    #[test]
    fn a_colour_and_a_density_merge_over_the_theme() {
        let over = json!({ "light": { "primary": "#ff0000" }, "density": "compact" });
        assert_eq!(check(&over, &base()), Ok(()));
        let (tokens, dropped) = apply(&base(), &over);
        assert!(dropped.is_empty());
        assert_eq!(tokens["light"]["primary"], "#ff0000");
        assert_eq!(tokens["light"]["background"], "#ffffff");
        assert_eq!(tokens["dark"]["primary"], "#99bbdd");
        assert_eq!(tokens["density"], "compact");
    }

    #[test]
    fn nested_groups_merge_key_by_key() {
        let over = json!({ "type": { "roles": { "metric": { "weight": 300 } } } });
        assert_eq!(check(&over, &base()), Ok(()));
        let (tokens, _) = apply(&base(), &over);
        assert_eq!(tokens["type"]["roles"]["metric"]["weight"], 300);
        assert_eq!(tokens["type"]["roles"]["metric"]["size"], "2rem");
    }

    #[test]
    fn plugin_only_parts_are_refused() {
        for key in ["css", "icons", "nav", "layout", "launcher", "branding"] {
            let problems = check(&json!({ key: "x" }), &base()).unwrap_err();
            assert_eq!(problems[0].path, format!("/{key}"), "{key}");
        }
    }

    #[test]
    fn unsafe_values_are_refused_with_their_path() {
        let over = json!({
            "light": { "primary": "red; } body { display: none" },
            "radius": "1rem}",
            "density": "huge"
        });
        let problems = check(&over, &base()).unwrap_err();
        let paths: Vec<&str> = problems.iter().map(|p| p.path.as_str()).collect();
        assert!(paths.contains(&"/light/primary"));
        assert!(paths.contains(&"/radius"));
        assert!(paths.contains(&"/density"));
    }

    #[test]
    fn a_bad_token_name_is_refused() {
        let problems = check(&json!({ "dark": { "Primary/x": "#000" } }), &base()).unwrap_err();
        assert_eq!(problems[0].path, "/dark/Primary~1x");
    }

    #[test]
    fn size_depth_and_shape_are_limited() {
        assert!(check(&json!([1]), &base()).is_err());
        let deep = json!({ "type": { "a": { "b": { "c": { "d": { "e": { "f": 1 } } } } } } });
        assert!(check(&deep, &base()).is_err());
        let big = "x".repeat(MAX_BYTES);
        assert!(check(&json!({ "font_sans": big }), &base()).is_err());
    }

    #[test]
    fn a_group_that_stops_passing_keeps_the_themes_value() {
        // Stored when valid; a key the kernel no longer accepts is skipped, not served.
        let over = json!({ "density": "huge", "radius": "0.5rem", "css": "x" });
        let (tokens, mut dropped) = apply(&base(), &over);
        dropped.sort();
        assert_eq!(dropped, vec!["css".to_string(), "density".to_string()]);
        assert_eq!(tokens["radius"], "0.5rem");
        assert!(tokens.get("density").is_none());
    }

    #[test]
    fn an_empty_override_is_the_theme() {
        assert_eq!(check(&json!({}), &base()), Ok(()));
        assert_eq!(apply(&base(), &json!({})).0, base());
    }
}
