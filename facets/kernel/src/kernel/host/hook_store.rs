//! Keeping an organization's save hooks: list, read, create, save a version, switch on or off, and
//! preview. Shared by the admin API (`core_api/src/hooks_api.rs`) and the `hook::*` commands; each
//! caller checks who may do it first. The runtime is [`super::hooks`].

use serde::Deserialize;
use serde_json::{Value as JsonValue, json};
use surrealdb::Surreal;
use surrealdb::engine::any::Any as Client;
use surrealdb::types::SurrealValue;

use super::hooks;

const HISTORY: usize = 50;
const MAX_LABEL: usize = 80;
const MAX_REASON: usize = 500;
/// Most hooks on one model and event.
const MAX_PER_MODEL: i64 = 10;

#[derive(Debug)]
pub enum StoreError {
    /// The request was checked and refused: `(JSON pointer, message)` pairs.
    Refused(Vec<(String, String)>),
    NotFound,
    Db(surrealdb::Error),
}

impl From<surrealdb::Error> for StoreError {
    fn from(error: surrealdb::Error) -> Self {
        StoreError::Db(error)
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Refused(problems) => {
                let text: Vec<String> = problems.iter().map(|(path, message)| format!("{path}: {message}")).collect();
                f.write_str(&text.join("; "))
            }
            StoreError::NotFound => f.write_str("no such hook"),
            StoreError::Db(error) => write!(f, "database error: {error}"),
        }
    }
}

fn refused(path: &str, message: impl Into<String>) -> StoreError {
    StoreError::Refused(vec![(path.into(), message.into())])
}

/// Where the store writes, and who for.
pub struct Scope<'a> {
    pub db: &'a Surreal<Client>,
    pub cache: Option<&'a crate::cache::Cache>,
    pub org: &'a str,
    /// `users:…` for a person, or `system:…`.
    pub author: &'a str,
}

impl Scope<'_> {
    fn changed(&self, model: &str) {
        if let Some(cache) = self.cache {
            hooks::invalidate(cache, self.org, model);
        }
    }
}

/// A hook id (`hooks:abc` or `abc`) as its record key.
pub fn hook_key(id: &str) -> Option<String> {
    let key = id.strip_prefix("hooks:").unwrap_or(id);
    let key = key.trim_matches(|c| c == '`' || c == '⟨' || c == '⟩');
    (!key.is_empty() && key.len() <= 64 && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then(|| key.to_string())
}

fn clean_label(label: &str) -> Result<String, StoreError> {
    let label = label.trim();
    if label.is_empty() || label.chars().count() > MAX_LABEL || label.contains(['<', '>']) {
        return Err(refused("/label", format!("1 to {MAX_LABEL} characters of plain text")));
    }
    Ok(label.to_string())
}

fn clean_reason(reason: Option<String>) -> Option<String> {
    reason
        .map(|text| text.trim().chars().take(MAX_REASON).collect::<String>())
        .filter(|text| !text.is_empty())
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
pub struct HookRow {
    pub id: String,
    pub label: String,
    pub model: String,
    pub event: String,
    pub language: String,
    pub source: String,
    pub capabilities: Vec<String>,
    pub enabled: bool,
    pub sort: i64,
    pub version: i64,
    pub errors: i64,
    pub disabled_reason: Option<String>,
    pub updated_by: String,
    pub date_updated: String,
}

const HOOK_FIELDS: &str = "<string> id AS id, label, model, event, language, source, capabilities, \
     enabled, sort, version, errors, disabled_reason, updated_by, <string> date_updated AS date_updated";

impl HookRow {
    pub fn json(&self, with_source: bool) -> JsonValue {
        let mut out = json!({
            "id": self.id,
            "label": self.label,
            "model": self.model,
            "event": self.event,
            "language": self.language,
            "capabilities": self.capabilities,
            "enabled": self.enabled,
            "sort": self.sort,
            "version": self.version,
            "errors": self.errors,
            "disabled_reason": self.disabled_reason,
            "updated_by": self.updated_by,
            "date_updated": self.date_updated,
        });
        if with_source {
            out["source"] = JsonValue::String(self.source.clone());
        }
        out
    }
}

async fn find(db: &Surreal<Client>, id: &str) -> Result<HookRow, StoreError> {
    let key = hook_key(id).ok_or(StoreError::NotFound)?;
    let mut response = db
        .query(format!("SELECT {HOOK_FIELDS} FROM type::record('hooks', $key);"))
        .bind(("key", key))
        .await?
        .check()?;
    let rows: Vec<HookRow> = response.take(0)?;
    rows.into_iter().next().ok_or(StoreError::NotFound)
}

/// The model must be one of the organization's tables (`mdl_…`).
async fn known_model(db: &Surreal<Client>, model: &str) -> Result<(), StoreError> {
    let shaped = model.starts_with("mdl_")
        && model.len() <= 64
        && model.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !shaped {
        return Err(refused("/model", "a model id like `mdl_…`"));
    }
    let mut response = db
        .query("RETURN object::keys((INFO FOR DB).tables) CONTAINS $model;")
        .bind(("model", model.to_string()))
        .await?
        .check()?;
    let exists: Option<bool> = response.take(0)?;
    if exists == Some(true) {
        Ok(())
    } else {
        Err(refused("/model", "this organization has no such model"))
    }
}

/// `{ hooks: [hook without source], error_limit, capabilities }`.
pub async fn list(db: &Surreal<Client>) -> Result<JsonValue, StoreError> {
    let mut response = db
        .query(format!("SELECT {HOOK_FIELDS} FROM hooks ORDER BY model, event, sort, id;"))
        .await?
        .check()?;
    let rows: Vec<HookRow> = response.take(0)?;
    let hooks: Vec<JsonValue> = rows.iter().map(|row| row.json(false)).collect();
    Ok(json!({ "hooks": hooks, "error_limit": hooks::ERROR_LIMIT, "capabilities": hooks::ALLOWED_CAPABILITIES }))
}

/// `{ hook (with source), versions, runs }`, the last 50 of each, newest first.
pub async fn read(db: &Surreal<Client>, id: &str) -> Result<JsonValue, StoreError> {
    let row = find(db, id).await?;
    let key = hook_key(&row.id).ok_or(StoreError::NotFound)?;
    let mut response = db
        .query(format!(
            "SELECT version, action, author, reason, capabilities, <string> date_created AS date FROM hook_versions \
             WHERE hook = type::record('hooks', $key) ORDER BY date DESC LIMIT {HISTORY};"
        ))
        .query(format!(
            "SELECT version, event, record, actor, outcome, message, ms, <string> date_created AS date FROM hook_runs \
             WHERE hook = type::record('hooks', $key) ORDER BY date DESC LIMIT {HISTORY};"
        ))
        .bind(("key", key))
        .await?
        .check()?;
    let versions: Vec<JsonValue> = response.take(0)?;
    let runs: Vec<JsonValue> = response.take(1)?;
    Ok(json!({ "hook": row.json(true), "versions": versions, "runs": runs }))
}

#[derive(Debug, Deserialize)]
pub struct NewHook {
    pub label: String,
    pub model: String,
    pub event: String,
    pub language: String,
    pub source: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// Make a hook, disabled: `{ id, version: 1, enabled: false }`.
pub async fn create(scope: &Scope<'_>, hook: NewHook) -> Result<JsonValue, StoreError> {
    let label = clean_label(&hook.label)?;
    let problems = hooks::check(&hook.language, &hook.event, &hook.source, &hook.capabilities);
    if !problems.is_empty() {
        return Err(StoreError::Refused(problems));
    }
    known_model(scope.db, &hook.model).await?;
    let mut counted = scope
        .db
        .query("RETURN count((SELECT id FROM hooks WHERE model = $model AND event = $event));")
        .bind(("model", hook.model.clone()))
        .bind(("event", hook.event.clone()))
        .await?
        .check()?;
    let count: Option<i64> = counted.take(0)?;
    let count = count.unwrap_or(0);
    if count >= MAX_PER_MODEL {
        return Err(refused("/model", format!("at most {MAX_PER_MODEL} hooks per model and event")));
    }
    // The key is made here, so the reply does not depend on which statement of the transaction answers.
    let key = new_key();
    scope
        .db
        .query(
            "BEGIN TRANSACTION; \
             LET $hook = type::record('hooks', $key); \
             CREATE $hook SET label = $label, model = $model, event = $event, \
                 language = $language, source = $source, capabilities = $capabilities, enabled = false, \
                 sort = $sort, version = 1, created_by = $user, updated_by = $user; \
             CREATE hook_versions SET hook = $hook, version = 1, source = $source, \
                 capabilities = $capabilities, action = 'save', author = $user; \
             COMMIT TRANSACTION;",
        )
        .bind(("key", key.clone()))
        .bind(("label", label))
        .bind(("model", hook.model))
        .bind(("event", hook.event))
        .bind(("language", hook.language))
        .bind(("source", hook.source))
        .bind(("capabilities", hook.capabilities))
        .bind(("sort", count))
        .bind(("user", scope.author.to_string()))
        .await?
        .check()?;
    Ok(json!({ "id": format!("hooks:{key}"), "version": 1, "enabled": false }))
}

/// A record key like SurrealDB's own: 20 lowercase letters and digits.
fn new_key() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut random = [0u8; 20];
    rand::RngExt::fill(&mut rand::rng(), &mut random);
    random.iter().map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char).collect()
}

#[derive(Debug, Default, Deserialize)]
pub struct Changes {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub capabilities: Option<Vec<String>>,
    #[serde(default)]
    pub sort: Option<i64>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Save changes; a new source or capabilities make a new version. `{ ok, version }`.
pub async fn update(scope: &Scope<'_>, id: &str, changes: Changes) -> Result<JsonValue, StoreError> {
    let row = find(scope.db, id).await?;
    let label = match changes.label.as_deref() {
        Some(label) => clean_label(label)?,
        None => row.label.clone(),
    };
    let source = changes.source.unwrap_or_else(|| row.source.clone());
    let capabilities = changes.capabilities.unwrap_or_else(|| row.capabilities.clone());
    let problems = hooks::check(&row.language, &row.event, &source, &capabilities);
    if !problems.is_empty() {
        return Err(StoreError::Refused(problems));
    }
    let changed_code = source != row.source || capabilities != row.capabilities;
    let version = if changed_code { row.version + 1 } else { row.version };
    scope
        .db
        .query(
            "BEGIN TRANSACTION; \
             UPDATE type::record('hooks', $key) SET label = $label, source = $source, \
                 capabilities = $capabilities, sort = $sort, version = $version, updated_by = $user, \
                 errors = IF $changed THEN 0 ELSE errors END; \
             IF $changed { CREATE hook_versions SET hook = type::record('hooks', $key), version = $version, \
                 source = $source, capabilities = $capabilities, action = 'save', author = $user, \
                 reason = $reason; }; \
             COMMIT TRANSACTION;",
        )
        .bind(("key", hook_key(&row.id).ok_or(StoreError::NotFound)?))
        .bind(("label", label))
        .bind(("source", source))
        .bind(("capabilities", capabilities))
        .bind(("sort", changes.sort.unwrap_or(row.sort)))
        .bind(("version", version))
        .bind(("changed", changed_code))
        .bind(("user", scope.author.to_string()))
        .bind(("reason", clean_reason(changes.reason)))
        .await?
        .check()?;
    scope.changed(&row.model);
    Ok(json!({ "ok": true, "version": version }))
}

/// Switch a hook on (checked again first) or off; either resets its error count. `{ ok, enabled }`.
pub async fn switch(scope: &Scope<'_>, id: &str, on: bool, reason: Option<String>) -> Result<JsonValue, StoreError> {
    let row = find(scope.db, id).await?;
    if on {
        // Checked again: the language or the kernel may have changed since it was saved.
        let problems = hooks::check(&row.language, &row.event, &row.source, &row.capabilities);
        if !problems.is_empty() {
            return Err(StoreError::Refused(problems));
        }
    }
    scope
        .db
        .query(
            "BEGIN TRANSACTION; \
             UPDATE type::record('hooks', $key) SET enabled = $on, errors = 0, disabled_reason = NONE, \
                 updated_by = $user; \
             CREATE hook_versions SET hook = type::record('hooks', $key), version = $version, \
                 source = $source, capabilities = $capabilities, action = $action, author = $user, \
                 reason = $reason; \
             COMMIT TRANSACTION;",
        )
        .bind(("key", hook_key(&row.id).ok_or(StoreError::NotFound)?))
        .bind(("on", on))
        .bind(("user", scope.author.to_string()))
        .bind(("version", row.version))
        .bind(("source", row.source.clone()))
        .bind(("capabilities", row.capabilities.clone()))
        .bind(("action", if on { "enable" } else { "disable" }))
        .bind(("reason", clean_reason(reason)))
        .await?
        .check()?;
    scope.changed(&row.model);
    Ok(json!({ "ok": true, "enabled": on }))
}

#[derive(Debug, Deserialize)]
pub struct Preview {
    pub event: String,
    pub language: String,
    pub source: String,
    /// The record as it would be saved.
    #[serde(default)]
    pub record: serde_json::Map<String, JsonValue>,
    /// What the save sets; defaults to the whole record.
    #[serde(default)]
    pub changes: Option<serde_json::Map<String, JsonValue>>,
    #[serde(default)]
    pub is_new: bool,
    /// Roles to pretend the saving person holds.
    #[serde(default)]
    pub roles: Vec<String>,
}

/// Run a script on a record without saving anything and without database access:
/// `{ outcome: "ok" | "refused" | "error", result?, message?, ms }`.
pub async fn preview(db: crate::databases::Db, org: &str, preview: Preview) -> Result<JsonValue, StoreError> {
    let problems = hooks::check(&preview.language, &preview.event, &preview.source, &[]);
    if !problems.is_empty() {
        return Err(StoreError::Refused(problems));
    }
    let changes = preview.changes.unwrap_or_else(|| preview.record.clone());
    let input = json!({
        "event": preview.event,
        "model": JsonValue::Null,
        "id": JsonValue::Null,
        "is_new": preview.is_new,
        "record": preview.record,
        "changes": changes,
        "actor": { "id": JsonValue::Null, "kind": "preview", "roles": preview.roles },
    });
    Ok(hooks::preview(db, org, &preview.event, &preview.language, &preview.source, input).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_keys_are_hook_keys() {
        let key = new_key();
        assert_eq!(key.len(), 20);
        assert_eq!(hook_key(&format!("hooks:{key}")).as_deref(), Some(key.as_str()));
        assert_ne!(key, new_key());
    }

    #[test]
    fn hook_ids_are_plain_keys() {
        assert_eq!(hook_key("hooks:abc_1").as_deref(), Some("abc_1"));
        assert_eq!(hook_key("abc").as_deref(), Some("abc"));
        assert!(hook_key("hooks:a;b").is_none());
        assert!(hook_key("").is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_preview_refuses_or_answers_without_saving() {
        let db: crate::databases::Db = std::sync::Arc::new(Surreal::init());
        let source = r#"fn before_save(input) {
            if input.record.discount > 30 && !("sales.manager" in input.actor.roles) { fail("Needs a manager"); }
            #{ checked: true }
        }"#;
        let preview_with = |discount: i64, roles: &[&str]| Preview {
            event: hooks::BEFORE_SAVE.into(),
            language: "rhai".into(),
            source: source.into(),
            record: json!({ "discount": discount }).as_object().cloned().unwrap_or_default(),
            changes: None,
            is_new: true,
            roles: roles.iter().map(|r| r.to_string()).collect(),
        };
        let refused = preview(db.clone(), "org", preview_with(40, &[])).await.unwrap();
        assert_eq!(refused["outcome"], "refused");
        assert_eq!(refused["message"], "Needs a manager");
        let fine = preview(db.clone(), "org", preview_with(40, &["sales.manager"])).await.unwrap();
        assert_eq!(fine["outcome"], "ok");
        assert_eq!(fine["result"], json!({ "checked": true }));
        let broken = Preview { source: "fn before_save(input) {".into(), ..preview_with(1, &[]) };
        assert!(matches!(preview(db, "org", broken).await, Err(StoreError::Refused(_))));
    }
}
