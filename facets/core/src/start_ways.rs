//! The cards somebody new chooses from ("Run a business", "Join with an invitation"): data in the setting
//! `auth.sign_up.ways`, so each server words, draws and points them its own way. See `docs/architecture/sign_up.md`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plugin_manager::models::setup_def::is_setup_id;
use crate::plugin_manager::theme_icons;
use crate::sign_up::Rules;
use crate::state::AppState;

const SEED: &str = include_str!("../../../seeds/settings/sign_up.json");
const MAX: usize = 24;

/// What a card does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum To {
    /// Join an organization with an invitation.
    Join,
    /// Make a new organization with the person as its owner. Only where a server holds many.
    Organization,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Way {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub words: String,
    /// SVG markup, from the list of icons or the administrator's own; empty for none.
    #[serde(default)]
    pub icon: String,
    pub to: To,
    /// The first screen: its title, what the name is called, and what the choice of type is called.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name_label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub types_label: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<Type>,
    /// The apps it begins with when there are no types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<String>,
    /// Let the person change the apps. Off: they get exactly those named here.
    #[serde(default = "yes")]
    pub ask_apps: bool,
}

/// A kind of organization, and the apps it begins with: those ask their own questions and get the answers.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Type {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub words: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub apps: Vec<String>,
}

fn yes() -> bool {
    true
}

/// Read and check the setting. The error is for the administrator who wrote it. Icons come back written out again.
pub fn parse(value: &Value) -> Result<Vec<Way>, String> {
    let mut ways: Vec<Way> = serde_json::from_value(value.clone()).map_err(|error| format!("the start cards cannot be read: {error}"))?;
    if ways.len() > MAX || ways.iter().any(|way| way.types.len() > MAX) {
        return Err(format!("there can be {MAX} cards at most, with {MAX} types each"));
    }
    if ways.iter().filter(|way| way.to == To::Join).count() != 1 {
        return Err("exactly one card must be for joining with an invitation".into());
    }
    let mut ids = std::collections::HashSet::new();
    for way in &mut ways {
        if !ids.insert(way.id.clone()) {
            return Err(format!("two cards are called `{}`", way.id));
        }
        check(&way.id, &way.label, &way.words, &mut way.icon)?;
        for text in [&way.title, &way.name_label, &way.types_label] {
            short(text)?;
        }
        let mut ids = std::collections::HashSet::new();
        for kind in &mut way.types {
            if !ids.insert(kind.id.clone()) {
                return Err(format!("{}: two types are called `{}`", way.label, kind.id));
            }
            check(&kind.id, &kind.label, &kind.words, &mut kind.icon)?;
        }
    }
    Ok(ways)
}

fn short(text: &str) -> Result<(), String> {
    match text.chars().count() > 200 || text.chars().any(char::is_control) {
        true => Err("words on a card are 200 characters at most, on one line".into()),
        false => Ok(()),
    }
}

fn check(id: &str, label: &str, words: &str, icon: &mut String) -> Result<(), String> {
    if !is_setup_id(id) {
        return Err(format!("`{id}` is not an id: use lower-case letters, digits, `_` and `-`"));
    }
    if label.trim().is_empty() {
        return Err("every card and type needs a name".into());
    }
    short(label)?;
    short(words)?;
    if !icon.is_empty() {
        *icon = theme_icons::one(icon).map_err(|error| format!("the icon of {label}: {error}"))?;
    }
    Ok(())
}

/// The plugins loaded here that an administrator may point a card at; `offered` ones say themselves that they fit.
pub async fn apps(state: &AppState) -> Result<Vec<Value>, crate::sign_up::SignUpError> {
    let rows: Vec<Value> = state
        .core()
        .await?
        .query("SELECT name, label, setup.offered = true AS offered, date_created FROM plugins WHERE is_active = true ORDER BY date_created;")
        .await?
        .check()?
        .take(0)?;
    // The newest version of each comes last.
    let newest: std::collections::BTreeMap<String, Value> =
        rows.into_iter().map(|row| (row["name"].as_str().unwrap_or_default().to_string(), row)).collect();
    let mut apps: Vec<Value> =
        newest.into_iter().map(|(id, row)| serde_json::json!({ "id": id, "label": row["label"], "offered": row["offered"] })).collect();
    apps.sort_by_key(|app| (app["offered"] != true, app["label"].as_str().unwrap_or_default().to_lowercase()));
    Ok(apps)
}

/// The cards a new server has.
fn seeded() -> Vec<Way> {
    let seed: Value = serde_json::from_str(SEED).unwrap_or_default();
    let items = seed["groups"][0]["items"].as_array().cloned().unwrap_or_default();
    items.iter().find(|item| item["s_key"] == "auth.sign_up.ways").and_then(|item| parse(&item["s_value"]).ok()).unwrap_or_default()
}

/// The cards this server offers under `rules`, in its order.
pub async fn offered(state: &AppState, rules: &Rules) -> Vec<Way> {
    let stored = crate::sign_up::stored(state).await.ok().and_then(|mut values| values.remove("ways"));
    let mut ways = match stored.as_ref().map(parse) {
        Some(Ok(ways)) => ways,
        Some(Err(error)) => {
            log::error!("the start cards in the settings cannot be used, so those of a new server are: {error}");
            seeded()
        }
        None => seeded(),
    };
    ways.retain(|way| match way.to {
        To::Join => rules.join,
        To::Organization => rules.business,
    });
    ways
}

/// What a person is shown of them.
pub fn cards(ways: &[Way]) -> Value {
    ways.iter()
        .map(|way| serde_json::json!({ "id": way.id, "label": way.label, "words": way.words, "icon": way.icon, "to": way.to }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_new_server_has_cards_that_pass_their_own_checks() {
        let ways = seeded();
        assert!(ways.iter().any(|way| way.to == To::Join));
        assert!(ways.iter().all(|way| !way.icon.is_empty() && way.types.iter().all(|t| !t.icon.is_empty())));
    }

    #[test]
    fn a_card_that_could_do_harm_or_shut_people_out_is_refused() {
        let join = json!({ "id": "join", "label": "Join", "to": "join" });
        assert_eq!(parse(&json!([join])).unwrap().len(), 1);
        for bad in [
            json!([]),
            json!([join, join]),
            json!([join, { "id": "x", "label": "X", "to": "everything" }]),
            json!([join, { "id": "X Y", "label": "X", "to": "organization" }]),
            json!([join, { "id": "x", "label": " ", "to": "organization" }]),
            json!([join, { "id": "x", "label": "X", "to": "organization", "icon": "<svg viewBox=\"0 0 1 1\"><script/></svg>" }]),
            json!([join, { "id": "x", "label": "X", "to": "organization", "types": [{ "id": "a", "label": "A" }, { "id": "a", "label": "B" }] }]),
            json!("join"),
        ] {
            assert!(parse(&bad).is_err(), "accepted: {bad}");
        }
    }
}
