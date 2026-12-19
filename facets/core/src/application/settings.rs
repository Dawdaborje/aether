use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use surrealdb::types::{RecordId, SurrealValue};
use thiserror::Error;

use crate::secrets::SecretBox;
use crate::state::AppState;
use crate::tenancy::OrgRef;

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("database error: {0}")]
    Db(#[from] surrealdb::Error),
    #[error("setting `{0}` not found")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Secrets(#[from] crate::secrets::SecretError),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingValue {
    pub key: String,
    pub value: JsonValue,
    /// `"global"` or `"org"`
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
    /// A secret setting (API key, password): `value` is blank here whatever is stored; see
    /// `has_value` for whether one is set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_value: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogItem {
    pub key: String,
    pub label: String,
    pub value: JsonValue,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub long_description: Option<String>,
    pub value_type: String,
    /// A secret setting: `value` is blank and `has_value` says whether one is saved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_value: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogGroup {
    pub id: String,
    pub slug: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_type: Option<String>,
    pub items: Vec<CatalogItem>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct SettingRow {
    s_key: String,
    s_value: JsonValue,
    is_secret: Option<bool>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct GroupRow {
    id: RecordId,
    label: String,
    color: Option<String>,
    icon: Option<String>,
    icon_type: Option<String>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct ItemMetaRow {
    id: RecordId,
    label: String,
    s_key: String,
    s_value: JsonValue,
    description: Option<String>,
    long_description: Option<String>,
    is_secret: Option<bool>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct GroupItemRow {
    group: RecordId,
    item: RecordId,
}

fn slugify(label: &str) -> String {
    let lower = label.to_lowercase();
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in lower.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let slug = out.trim_matches('-').to_string();
    // Prefer short stable slugs for known groups.
    match slug.as_str() {
        "general-settings" => "general".into(),
        "security-privacy" => "security".into(),
        other => other.to_string(),
    }
}

fn infer_value_type(value: &JsonValue) -> String {
    match value {
        JsonValue::Bool(_) => "boolean".into(),
        JsonValue::Number(_) => "number".into(),
        JsonValue::Array(_) => "list".into(),
        JsonValue::Object(_) => "json".into(),
        _ => "string".into(),
    }
}

/// A setting as stored: a secret's value is still encrypted.
struct Stored {
    value: SettingValue,
    secret: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct WarmSetting {
    key: String,
    value: JsonValue,
    source: String,
    org: Option<String>,
    secret: bool,
}

fn warm_org_key(org: Option<&OrgRef>) -> Option<&str> {
    org.map(|o| o.db_name.as_str())
}

fn stored_from_warm(warm: WarmSetting) -> Stored {
    Stored {
        secret: warm.secret,
        value: SettingValue {
            key: warm.key,
            value: warm.value,
            source: warm.source,
            org: warm.org,
            secret: false,
            has_value: false,
        },
    }
}

fn warm_from_stored(stored: &Stored) -> WarmSetting {
    WarmSetting {
        key: stored.value.key.clone(),
        value: stored.value.value.clone(),
        source: stored.value.source.clone(),
        org: stored.value.org.clone(),
        secret: stored.secret,
    }
}

fn cache_lookup(state: &AppState, key: &str, org: Option<&OrgRef>) -> Option<Stored> {
    let json = state
        .cache
        .warm_get_setting_json(warm_org_key(org), key)
        .ok()
        .flatten()?;
    serde_json::from_value::<WarmSetting>(json)
        .ok()
        .map(stored_from_warm)
}

fn cache_store(state: &AppState, key: &str, org: Option<&OrgRef>, stored: &Stored) {
    let warm = warm_from_stored(stored);
    if let Ok(json) = serde_json::to_value(&warm) {
        let _ = state
            .cache
            .warm_set_setting_json(warm_org_key(org), key, &json);
    }
}

fn bust_setting_warm(cache: &crate::cache::Cache, key: &str, org: Option<&OrgRef>) {
    let _ = cache.warm_invalidate_setting(warm_org_key(org), key);
}

/// Read a setting key: the organization's own value if it has one, else the global one. An error
/// reading the organization's database is returned, never replaced by the global value.
async fn lookup(
    state: &AppState,
    key: &str,
    org: Option<&OrgRef>,
) -> Result<Option<Stored>, SettingsError> {
    if let Some(hit) = cache_lookup(state, key, org) {
        return Ok(Some(hit));
    }

    let core = state.core().await?;

    let mut response = core
        .query(
            "SELECT s_key, s_value, is_secret FROM gl_settings_items WHERE s_key = $key LIMIT 1;",
        )
        .bind(("key", key.to_string()))
        .await?
        .check()?;
    let global_rows: Vec<SettingRow> = response.take(0)?;
    let global = global_rows.into_iter().next();
    let secret = global
        .as_ref()
        .and_then(|row| row.is_secret)
        .unwrap_or(false);

    if let Some(org) = org {
        // No fallback to the global value when the org DB cannot be read: an org's `required`
        // must never read as the global `optional`.
        let org_db = state.org(&org.db_name).await?;
        let mut org_response = org_db
            .query("SELECT s_key, s_value, is_secret FROM settings_items WHERE s_key = $key LIMIT 1;")
            .bind(("key", key.to_string()))
            .await?
            .check()?;
        let org_rows: Vec<SettingRow> = org_response.take(0)?;
        if let Some(row) = org_rows.into_iter().next() {
            let stored = Stored {
                secret: secret || row.is_secret.unwrap_or(false),
                value: SettingValue {
                    key: row.s_key,
                    value: row.s_value,
                    source: "org".into(),
                    org: Some(org.slug.clone()),
                    secret: false,
                    has_value: false,
                },
            };
            cache_store(state, key, Some(org), &stored);
            return Ok(Some(stored));
        }
    }

    let stored = global.map(|row| Stored {
        secret,
        value: SettingValue {
            key: row.s_key,
            value: row.s_value,
            source: "global".into(),
            org: None,
            secret: false,
            has_value: false,
        },
    });
    if let Some(ref stored) = stored {
        cache_store(state, key, org, stored);
    }
    Ok(stored)
}

fn is_blank(value: &JsonValue) -> bool {
    matches!(value, JsonValue::Null) || value.as_str().is_some_and(str::is_empty)
}

/// A secret's value as it may be shown: blank, with a flag saying whether one is saved.
fn masked(mut stored: Stored) -> SettingValue {
    if stored.secret {
        stored.value.has_value = !is_blank(&stored.value.value);
        stored.value.value = JsonValue::String(String::new());
        stored.value.secret = true;
    }
    stored.value
}

/// A global setting for display or the API. A secret setting's value is never returned (see
/// [`get_setting_plain`]).
pub async fn get_setting(state: &AppState, key: &str) -> Result<Option<SettingValue>, SettingsError> {
    setting(state, key, None).await
}

/// An organization's setting for display or the API: its own value if it has one, else the global
/// one. An error reading the organization's database is an error, not the global value.
pub async fn get_org_setting(
    state: &AppState,
    org: &OrgRef,
    key: &str,
) -> Result<Option<SettingValue>, SettingsError> {
    setting(state, key, Some(org)).await
}

async fn setting(
    state: &AppState,
    key: &str,
    org: Option<&OrgRef>,
) -> Result<Option<SettingValue>, SettingsError> {
    Ok(lookup(state, key, org).await?.map(masked))
}

fn text_of(setting: Option<SettingValue>) -> Option<String> {
    setting
        .and_then(|s| s.value.as_str().map(|t| t.trim().to_string()))
        .filter(|t| !t.is_empty())
}

/// A global text setting for display, trimmed; `None` when missing or blank.
pub async fn get_setting_text(state: &AppState, key: &str) -> Result<Option<String>, SettingsError> {
    Ok(text_of(get_setting(state, key).await?))
}

/// An organization's text setting for display: its value when it set a non-blank one, else the
/// global value when non-blank, else `None`. Unlike [`get_org_setting`], a blank organization
/// value means "use the global one" instead of "show nothing".
pub async fn get_org_setting_text(
    state: &AppState,
    org: &OrgRef,
    key: &str,
) -> Result<Option<String>, SettingsError> {
    if let Some(found) = text_of(get_org_setting(state, org, key).await?) {
        return Ok(Some(found));
    }
    get_setting_text(state, key).await
}

/// The global value the kernel itself uses, with secrets decrypted. Only for server-side code
/// (bridges, the scheduler): never return it from an API. A blank or missing value is `None`.
pub async fn get_setting_plain(state: &AppState, key: &str) -> Result<Option<JsonValue>, SettingsError> {
    setting_plain(state, key, None).await
}

/// Like [`get_setting_plain`] for an organization: its own value if it has one, else the global
/// one. An error reading the organization's database is an error, not the global value.
pub async fn get_org_setting_plain(
    state: &AppState,
    org: &OrgRef,
    key: &str,
) -> Result<Option<JsonValue>, SettingsError> {
    setting_plain(state, key, Some(org)).await
}

async fn setting_plain(
    state: &AppState,
    key: &str,
    org: Option<&OrgRef>,
) -> Result<Option<JsonValue>, SettingsError> {
    let Some(stored) = lookup(state, key, org).await? else {
        return Ok(None);
    };
    let value = stored.value.value;
    if is_blank(&value) {
        return Ok(None);
    }
    if stored.secret {
        let Some(text) = value.as_str() else {
            return Ok(None);
        };
        // A value saved before the setting became secret is still plain text.
        if !SecretBox::is_encrypted(text) {
            return Ok(Some(value));
        }
        let plain = state.secrets().and_then(|secrets| secrets.decrypt(text))?;
        return Ok(Some(JsonValue::String(plain)));
    }
    Ok(Some(value))
}

/// Where to look for a setting.
#[derive(Debug, Clone, Copy)]
pub enum Scope<'a> {
    /// Only the global value.
    Global,
    /// Only this organization's own value (no fallback to the global one).
    Org(&'a OrgRef),
}

/// A setting's value from exactly one place, decrypted if it is a secret, or `None` when it is
/// not set there (or blank). For server-side code that must know *where* a value came from.
pub async fn get_setting_plain_in(
    state: &AppState,
    key: &str,
    scope: Scope<'_>,
) -> Result<Option<JsonValue>, SettingsError> {
    let (row, global_secret) = match scope {
        Scope::Global => {
            let core = state.core().await?;
            let mut response = core
                .query("SELECT s_key, s_value, is_secret FROM gl_settings_items WHERE s_key = $key LIMIT 1;")
                .bind(("key", key.to_string()))
                .await?
                .check()?;
            (
                response.take::<Vec<SettingRow>>(0)?.into_iter().next(),
                false,
            )
        }
        Scope::Org(org) => {
            let core = state.core().await?;
            let mut meta = core
                .query("SELECT VALUE is_secret FROM gl_settings_items WHERE s_key = $key LIMIT 1;")
                .bind(("key", key.to_string()))
                .await?
                .check()?;
            let global_secret = meta
                .take::<Option<Option<bool>>>(0)?
                .flatten()
                .unwrap_or(false);
            let org_db = state.org(&org.db_name).await?;
            let mut response = org_db
                .query("SELECT s_key, s_value, is_secret FROM settings_items WHERE s_key = $key LIMIT 1;")
                .bind(("key", key.to_string()))
                .await?
                .check()?;
            (
                response.take::<Vec<SettingRow>>(0)?.into_iter().next(),
                global_secret,
            )
        }
    };
    let Some(row) = row else { return Ok(None) };
    if is_blank(&row.s_value) {
        return Ok(None);
    }
    let secret = global_secret || row.is_secret.unwrap_or(false);
    match (secret, row.s_value.as_str()) {
        (true, Some(text)) if SecretBox::is_encrypted(text) => {
            Ok(Some(JsonValue::String(state.secrets()?.decrypt(text)?)))
        }
        _ => Ok(Some(row.s_value)),
    }
}

/// Several global settings; missing keys are left out.
pub async fn get_effective_settings(
    state: &AppState,
    keys: &[&str],
) -> Result<Vec<SettingValue>, SettingsError> {
    effective_settings(state, keys, None).await
}

/// Several settings of an organization (see [`get_org_setting`]); missing keys are left out.
pub async fn get_org_effective_settings(
    state: &AppState,
    org: &OrgRef,
    keys: &[&str],
) -> Result<Vec<SettingValue>, SettingsError> {
    effective_settings(state, keys, Some(org)).await
}

async fn effective_settings(
    state: &AppState,
    keys: &[&str],
    org: Option<&OrgRef>,
) -> Result<Vec<SettingValue>, SettingsError> {
    let mut out = Vec::with_capacity(keys.len());
    for key in keys {
        if let Some(value) = setting(state, key, org).await? {
            out.push(value);
        }
    }
    Ok(out)
}

/// Full settings catalog with groups and global values.
pub async fn list_catalog(state: &AppState) -> Result<Vec<CatalogGroup>, SettingsError> {
    catalog_for(state, None).await
}

/// Full settings catalog with an organization's effective values. An error reading the
/// organization's database is an error, not a catalog of global values.
pub async fn list_org_catalog(
    state: &AppState,
    org: &OrgRef,
) -> Result<Vec<CatalogGroup>, SettingsError> {
    catalog_for(state, Some(org)).await
}

async fn catalog_for(
    state: &AppState,
    org: Option<&OrgRef>,
) -> Result<Vec<CatalogGroup>, SettingsError> {
    let core = state.core().await?;
    let enabled_bridges = super::bridge_settings::enabled_bridge_keys(&core).await?;

    let catalog_key = crate::cache::Cache::warm_settings_catalog_key();
    if let Some(org) = org {
        if let Ok(Some(value)) = state.cache.kernel_org_get(&org.db_name, catalog_key)
            && let Ok(mut catalog) = serde_json::from_slice::<Vec<CatalogGroup>>(value.as_slice())
        {
            super::bridge_settings::retain_enabled_bridge_settings(&mut catalog, &enabled_bridges);
            return Ok(catalog);
        }
    } else if let Ok(Some(value)) = state.cache.kernel_get(catalog_key)
        && let Ok(mut catalog) = serde_json::from_slice::<Vec<CatalogGroup>>(value.as_slice())
    {
        super::bridge_settings::retain_enabled_bridge_settings(&mut catalog, &enabled_bridges);
        return Ok(catalog);
    }

    let mut groups_resp = core
        .query(
            "SELECT id, label, color, icon, icon_type FROM gl_settings_groups ORDER BY label ASC;",
        )
        .await?
        .check()?;
    let groups: Vec<GroupRow> = groups_resp.take(0)?;

    let mut links_resp = core
        .query("SELECT group, item FROM gl_settings_group_items;")
        .await?
        .check()?;
    let links: Vec<GroupItemRow> = links_resp.take(0)?;

    let mut items_resp = core
        .query(
            r#"
            SELECT id, label, s_key, s_value, description, long_description, is_secret
            FROM gl_settings_items;
            "#,
        )
        .await?
        .check()?;
    let items: Vec<ItemMetaRow> = items_resp.take(0)?;

    // Preload org overrides once.
    let mut org_overrides: std::collections::HashMap<String, JsonValue> =
        std::collections::HashMap::new();
    if let Some(org) = org {
        let rows: Vec<SettingRow> = state
            .org(&org.db_name)
            .await?
            .query("SELECT s_key, s_value FROM settings_items;")
            .await?
            .check()?
            .take(0)?;
        for row in rows {
            org_overrides.insert(row.s_key, row.s_value);
        }
    }

    let mut catalog = Vec::with_capacity(groups.len());
    for group in groups {
        let group_id = group.id.clone();
        let item_ids: Vec<_> = links
            .iter()
            .filter(|l| l.group == group_id)
            .map(|l| l.item.clone())
            .collect();

        let mut catalog_items = Vec::new();
        for item in items
            .iter()
            .filter(|i| item_ids.iter().any(|id| id == &i.id))
            // These have a page of their own, which explains them together.
            .filter(|i| !i.s_key.starts_with(crate::sign_up::KEY_PREFIX))
        {
            let (value, source) = if let Some(v) = org_overrides.get(&item.s_key) {
                (v.clone(), "org".to_string())
            } else {
                (item.s_value.clone(), "global".to_string())
            };

            let secret = item.is_secret.unwrap_or(false);
            let has_value = secret && !is_blank(&value);
            let (value, value_type) = if secret {
                (JsonValue::String(String::new()), "secret".to_string())
            } else {
                (value.clone(), infer_value_type(&value))
            };
            catalog_items.push(CatalogItem {
                key: item.s_key.clone(),
                label: item.label.clone(),
                value,
                source,
                description: item.description.clone(),
                long_description: item.long_description.clone(),
                value_type,
                secret,
                has_value,
            });
        }

        catalog_items.sort_by(|a, b| a.label.cmp(&b.label));

        if catalog_items.is_empty() {
            continue;
        }

        catalog.push(CatalogGroup {
            id: format!("{:?}", group.id),
            slug: slugify(&group.label),
            label: group.label,
            color: group.color,
            icon: group.icon,
            icon_type: group.icon_type,
            items: catalog_items,
        });
    }

    super::bridge_settings::retain_enabled_bridge_settings(&mut catalog, &enabled_bridges);

    if let Ok(bytes) = serde_json::to_vec(&catalog) {
        let ttl = Some(std::time::Duration::from_secs(3600));
        if let Some(org) = org {
            let _ = state
                .cache
                .kernel_org_set(&org.db_name, catalog_key, bytes, ttl);
        } else {
            let _ = state.cache.kernel_set(catalog_key, bytes, ttl);
        }
    }

    Ok(catalog)
}

/// Remove an organization's own value, so the global one applies again. Returns what applies now.
pub async fn clear_org_setting(
    state: &AppState,
    key: &str,
    org: &OrgRef,
) -> Result<SettingValue, SettingsError> {
    state
        .org(&org.db_name)
        .await?
        .query("DELETE settings_items WHERE s_key = $key;")
        .bind(("key", key.to_string()))
        .await?
        .check()?;
    bust_setting_warm(&state.cache, key, Some(org));
    lookup(state, key, Some(org))
        .await?
        .map(masked)
        .ok_or_else(|| SettingsError::NotFound(key.into()))
}

/// How many organizations in use have their own value, by setting key.
pub async fn count_overrides(
    state: &AppState,
) -> Result<std::collections::BTreeMap<String, usize>, SettingsError> {
    use futures::{StreamExt, TryStreamExt};
    let names = crate::access::org_databases::refresh(state).await?;
    // shortcut: asks every organization's database on each call, keep the counts in core once there are thousands.
    let keys: Vec<Vec<String>> = futures::stream::iter(names)
        .map(|name| async move {
            let mut found = state.org(&name).await?.query("SELECT VALUE s_key FROM settings_items;").await?.check()?;
            found.take(0)
        })
        .buffer_unordered(8)
        .try_collect::<Vec<Vec<String>>>()
        .await?;
    let mut counts = std::collections::BTreeMap::new();
    for key in keys.into_iter().flatten() {
        *counts.entry(key).or_default() += 1;
    }
    Ok(counts)
}

/// Persist a setting value. With org context → org `settings_items`; else global.
///
/// A secret setting is encrypted before it is stored and the answer never repeats it. Saving a
/// blank secret for an organization removes the organization's value, so the global one applies
/// again.
pub async fn set_setting(
    state: &AppState,
    key: &str,
    value: JsonValue,
    org: Option<&OrgRef>,
) -> Result<SettingValue, SettingsError> {
    #[derive(Debug, Deserialize, SurrealValue)]
    struct Meta {
        label: String,
        description: Option<String>,
        long_description: Option<String>,
        is_secret: Option<bool>,
    }
    let core = state.core().await?;
    let mut meta = core
        .query("SELECT label, description, long_description, is_secret FROM gl_settings_items WHERE s_key = $key LIMIT 1;")
        .bind(("key", key.to_string()))
        .await?
        .check()?;
    let meta = meta
        .take::<Vec<Meta>>(0)?
        .into_iter()
        .next()
        .ok_or_else(|| SettingsError::NotFound(key.into()))?;
    let secret = meta.is_secret.unwrap_or(false);

    let stored = if secret {
        let text = value.as_str().ok_or_else(|| {
            SettingsError::Invalid(format!("`{key}` is a secret and must be text"))
        })?;
        if text.is_empty() {
            JsonValue::String(String::new())
        } else {
            JsonValue::String(state.secrets()?.encrypt(text))
        }
    } else if key == crate::member_mail::DOMAIN_KEY {
        // Kept as the origin links will use, so what is saved is what emails contain.
        match value.as_str().map(str::trim) {
            None | Some("") => JsonValue::String(String::new()),
            Some(text) => JsonValue::String(
                crate::member_mail::origin_from_domain(text).ok_or_else(|| {
                    SettingsError::Invalid(
                        "Enter the domain as a host name such as app.example.com, or as an address \
                         such as https://app.example.com."
                            .into(),
                    )
                })?,
            ),
        }
    } else {
        // A value sign-in could not act on is refused here rather than locking people out later.
        let valid = match key {
            "auth.mfa.policy" => matches!(value.as_str(), Some("off" | "optional" | "required" | "required_for_roles")),
            "auth.mfa.required_roles" => value.as_array().is_some_and(|roles| roles.iter().all(JsonValue::is_string)),
            "auth.mfa.remember_days" | "auth.mfa.grace_days" => value
                .as_i64()
                .is_some_and(|days| (0..=crate::access::trusted_devices::MAX_DAYS).contains(&days)),
            "org.timezone" => value.as_str().is_some_and(|zone| {
                crate::scheduler::schedule::Recurrence::parse(Some("0 0 * * *"), None, Some(zone)).is_ok()
            }),
            _ if key.starts_with(crate::sign_up::KEY_PREFIX) => {
                // Where there are many organizations, who may sign up is the whole server's affair.
                if org.is_some_and(|org| crate::sign_up::sole_org(state).as_deref() != Some(org.db_name.as_str())) {
                    return Err(SettingsError::Invalid("sign-up is set for the whole server".into()));
                }
                crate::sign_up::check_setting(key, &value).map_err(SettingsError::Invalid)?;
                true
            }
            _ => true,
        };
        if !valid {
            return Err(SettingsError::Invalid(if key == "auth.mfa.policy" {
                "the second step is `off`, `optional`, `required` or `required_for_roles`".into()
            } else if key.ends_with("_days") {
                "enter a number of days from 0 (off) to 90".into()
            } else if key == "org.timezone" {
                "enter a time zone name such as Europe/Stockholm".into()
            } else {
                "enter a list of role names, such as [\"org_admin\"]".into()
            }));
        }
        value
    };

    if let Some(org) = org {
        let org_db = state.org(&org.db_name).await?;
        if secret && is_blank(&stored) {
            return clear_org_setting(state, key, org).await;
        }
        let mut existing = org_db
            .query(
                "SELECT s_key, s_value, is_secret FROM settings_items WHERE s_key = $key LIMIT 1;",
            )
            .bind(("key", key.to_string()))
            .await?
            .check()?;
        let rows: Vec<SettingRow> = existing.take(0).unwrap_or_default();
        if rows.is_empty() {
            org_db
                .query(
                    r#"
                    CREATE settings_items SET
                        label = $label,
                        s_key = $key,
                        s_value = $value,
                        is_secret = $secret,
                        description = $description,
                        long_description = $long_description;
                    "#,
                )
                .bind(("key", key.to_string()))
                .bind(("label", meta.label))
                .bind(("value", stored.clone()))
                .bind(("secret", secret))
                .bind(("description", meta.description))
                .bind(("long_description", meta.long_description))
                .await?
                .check()?;
        } else {
            org_db
                .query("UPDATE settings_items SET s_value = $value, is_secret = $secret WHERE s_key = $key;")
                .bind(("key", key.to_string()))
                .bind(("value", stored.clone()))
                .bind(("secret", secret))
                .await?
                .check()?;
        }

        bust_setting_warm(&state.cache, key, Some(org));
        return Ok(masked(Stored {
            secret,
            value: SettingValue {
                key: key.into(),
                value: stored,
                source: "org".into(),
                org: Some(org.slug.clone()),
                secret: false,
                has_value: false,
            },
        }));
    }

    // Clearing the organizations' copies below uses the cached list of them, which may lack a new one.
    crate::access::org_databases::refresh(state).await?;
    let mut updated = core
        .query("UPDATE gl_settings_items SET s_value = $value WHERE s_key = $key RETURN AFTER;")
        .bind(("key", key.to_string()))
        .bind(("value", stored.clone()))
        .await?
        .check()?;
    let rows: Vec<SettingRow> = updated.take(0)?;
    if rows.is_empty() {
        return Err(SettingsError::NotFound(key.into()));
    }

    bust_setting_warm(&state.cache, key, None);
    Ok(masked(Stored {
        secret,
        value: SettingValue {
            key: key.into(),
            value: stored,
            source: "global".into(),
            org: None,
            secret: false,
            has_value: false,
        },
    }))
}

