//! Maps the web theme (`theme_api::organization_theme`) to the native app's theme for `GET /api/nexus/v1/theme`: twelve
//! named colours for light and dark, a corner radius, the product name and a logo URL. A colour out of range, or a pair
//! too low in contrast, makes the whole theme unusable — the handler then answers `204` and the app keeps its built-in
//! look (NXS-SEC-80). The JSON shape matches `nexus_protocol::Theme`; the two agree through
//! `nexus/fixtures/protocol/theme.json`.

use serde_json::{Value, json};

/// App colour slot -> web token key. The app's vocabulary is fixed (nexus_ui_common `ui/theme.slint`).
const SLOTS: [(&str, &str); 12] = [
    ("bg", "background"),
    ("soft", "card"),
    ("line", "border"),
    ("field", "input"),
    ("text", "foreground"),
    ("muted", "muted-foreground"),
    ("link", "primary"),
    ("tint", "accent"),
    ("primary", "primary"),
    ("on_primary", "primary-foreground"),
    ("mark", "ring"),
    ("error", "destructive"),
];

/// Lowest acceptable WCAG contrast: body text on its background, and a button's label on the button.
const MIN_TEXT_CONTRAST: f64 = 4.5;
const MIN_UI_CONTRAST: f64 = 3.0;

/// The app theme for `rich` (a `theme_api` body), or `None` when its colours are out of range or too low in contrast.
/// Tokens the theme omits fall back to `default` (the built-in theme), so every slot is always filled.
pub(crate) fn app_theme(rich: &Value, default: &Value, product_fallback: &str) -> Option<Value> {
    let light = palette(rich, default, "light")?;
    let dark = palette(rich, default, "dark")?;
    let branding = rich.get("shell").and_then(|shell| shell.get("branding"));
    let product_name = branding
        .and_then(|b| b.get("product_name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or(product_fallback)
        .to_string();
    let logo = branding
        .and_then(|b| b.get("logo"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let radius = radius_px(
        rich.get("tokens")
            .and_then(|t| t.get("radius"))
            .and_then(Value::as_str)
            .or_else(|| default.get("tokens").and_then(|t| t.get("radius")).and_then(Value::as_str))
            .unwrap_or("0"),
    );
    let name = rich.get("name").and_then(Value::as_str).unwrap_or("organization").to_string();
    let color_mode = rich.get("color_mode").and_then(Value::as_str).unwrap_or("system").to_string();
    let mut body = json!({
        "name": name,
        "product_name": product_name,
        "color_mode": color_mode,
        "radius": radius,
        "light": light,
        "dark": dark,
    });
    if let Some(logo) = logo {
        body["logo"] = json!(logo);
    }
    Some(body)
}

/// One palette (`light`/`dark`): the twelve slots filled from `rich` tokens over `default` tokens, every colour a
/// `#rrggbb`. `None` when a colour will not parse or a checked pair is too hard to read.
fn palette(rich: &Value, default: &Value, mode: &str) -> Option<Value> {
    let read = |body: &Value| {
        body.get("tokens")
            .and_then(|t| t.get(mode))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    };
    let (base, over) = (read(default), read(rich));
    let token = |key: &str| -> Option<String> {
        let raw = over.get(key).or_else(|| base.get(key)).and_then(Value::as_str)?;
        normalise_hex(raw)
    };
    let mut out = serde_json::Map::new();
    for (slot, key) in SLOTS {
        out.insert(slot.to_string(), json!(token(key)?));
    }
    if contrast(out["bg"].as_str()?, out["text"].as_str()?) < MIN_TEXT_CONTRAST
        || contrast(out["primary"].as_str()?, out["on_primary"].as_str()?) < MIN_UI_CONTRAST
    {
        return None;
    }
    Some(Value::Object(out))
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa` -> `#rrggbb` (alpha dropped), lowercased. `None` for anything else.
fn normalise_hex(value: &str) -> Option<String> {
    let hex = value.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 | 8 => hex[..6].to_string(),
        _ => return None,
    };
    Some(format!("#{}", rgb.to_ascii_lowercase()))
}

fn channel(c: u8) -> f64 {
    let s = c as f64 / 255.0;
    if s <= 0.03928 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG relative luminance of a `#rrggbb`.
fn luminance(hex: &str) -> f64 {
    let byte = |i: usize| u8::from_str_radix(&hex[1 + i * 2..3 + i * 2], 16).unwrap_or(0);
    0.2126 * channel(byte(0)) + 0.7152 * channel(byte(1)) + 0.0722 * channel(byte(2))
}

/// WCAG contrast ratio between two `#rrggbb` colours (1.0 ..= 21.0).
fn contrast(a: &str, b: &str) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// A CSS radius (`"0"`, `"8px"`, `"0.5rem"`) as logical pixels (1rem = 16px). A bare number is rem, as in the manifest.
/// Unknown or out of range -> 0.
fn radius_px(value: &str) -> f64 {
    let v = value.trim();
    let (num, scale) = if let Some(n) = v.strip_suffix("rem") {
        (n, 16.0)
    } else if let Some(n) = v.strip_suffix("px") {
        (n, 1.0)
    } else {
        (v, 16.0)
    };
    let px = num.trim().parse::<f64>().unwrap_or(0.0) * scale;
    if (0.0..=64.0).contains(&px) { px } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_web::api::theme::default_theme;

    fn default_body() -> Value {
        serde_json::to_value(default_theme("organization")).unwrap()
    }

    /// A theme plugin's body: branding, and a couple of overridden tokens over the defaults.
    fn plugin_theme() -> Value {
        json!({
            "name": "ocean",
            "color_mode": "light",
            "tokens": {
                "radius": "0.5rem",
                "light": { "primary": "#0050e6", "background": "#ffffff", "foreground": "#161616" },
                "dark": { "primary": "#4589ff" }
            },
            "shell": { "branding": { "product_name": "Harbour", "logo": "/api/ui/plugins/ocean/assets/logo.svg" } }
        })
    }

    #[test]
    fn maps_slots_branding_and_radius() {
        let theme = app_theme(&plugin_theme(), &default_body(), "MyAether").unwrap();
        assert_eq!(theme["product_name"], "Harbour");
        assert_eq!(theme["logo"], "/api/ui/plugins/ocean/assets/logo.svg");
        assert_eq!(theme["radius"], 8.0);
        // Overridden token wins; an unmentioned slot falls back to the built-in default.
        assert_eq!(theme["light"]["primary"], "#0050e6");
        assert_eq!(theme["light"]["error"], "#da1e28");
        assert_eq!(theme["dark"]["primary"], "#4589ff");
    }

    #[test]
    fn no_branding_falls_back_to_the_app_name() {
        let mut body = plugin_theme();
        body.as_object_mut().unwrap().remove("shell");
        let theme = app_theme(&body, &default_body(), "MyAether").unwrap();
        assert_eq!(theme["product_name"], "MyAether");
        assert!(theme.get("logo").is_none());
    }

    #[test]
    fn a_low_contrast_pair_is_refused() {
        let mut body = plugin_theme();
        body["tokens"]["light"]["foreground"] = json!("#fefefe"); // white text on white background
        assert!(app_theme(&body, &default_body(), "MyAether").is_none());
    }

    #[test]
    fn a_bad_colour_is_refused() {
        let mut body = plugin_theme();
        body["tokens"]["light"]["primary"] = json!("rgb(1,2,3)");
        assert!(app_theme(&body, &default_body(), "MyAether").is_none());
    }

    #[test]
    fn hex_and_radius_parsing() {
        assert_eq!(normalise_hex("#ABC"), Some("#aabbcc".into()));
        assert_eq!(normalise_hex("#0F62FEff"), Some("#0f62fe".into()));
        assert_eq!(normalise_hex("blue"), None);
        assert_eq!(radius_px("0"), 0.0);
        assert_eq!(radius_px("8px"), 8.0);
        assert_eq!(radius_px("0.5rem"), 8.0);
        assert_eq!(radius_px("999px"), 0.0);
    }
}
