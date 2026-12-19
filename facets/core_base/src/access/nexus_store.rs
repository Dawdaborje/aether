//! Storage for Nexus sign-in (`migrations/core/054_nexus_auth.surql`). The rules live in [`super::nexus_auth`];
//! this module only reads and writes, and makes the two steps that must be atomic atomic:
//! spending a login code, and rotating a refresh token (compare-and-swap on the stored hash).

use serde::Serialize;
use serde_json::Value;
use surrealdb::{Surreal, engine::any::Any as Client};
use thiserror::Error;

use super::nexus_auth::{self as auth, AuthError, CodeGrant, Family};

/// Most live devices one person may register in one organization.
pub const MAX_DEVICES: usize = 20;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    /// A refresh token was presented a second time after its grace window: the device was signed out. Says whose, so the
    /// caller can write the audit row.
    #[error("a refresh token was used a second time")]
    Reused(Owner),
    #[error("{0}")]
    Invalid(String),
    #[error("database error: {0}")]
    Database(#[from] surrealdb::Error),
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn text(row: &Value, key: &str) -> String {
    row.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}
fn number(row: &Value, key: &str) -> u64 {
    row.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// This server's stable identity, made on first use. The app pins it at enrollment and refuses a different one (security.md section 7.2).
pub async fn server_id(core: &Surreal<Client>) -> Result<String, StoreError> {
    let mut response = core
        .query("UPSERT nexus_server:main SET server_id = server_id ?? $fresh RETURN server_id;")
        .bind(("fresh", auth::random_id("srv_")))
        .await?
        .check()?;
    let rows: Vec<Value> = response.take(0)?;
    let id = text(rows.first().unwrap_or(&Value::Null), "server_id");
    if id.is_empty() { Err(StoreError::Invalid("the server id was not stored".into())) } else { Ok(id) }
}

/// Who a sign-in code was issued to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub user: String,
    /// Empty for someone who just signed up and is in no organization yet: such an app may only join or start one.
    pub org_db: String,
}

/// Issue a login code for a person who has just signed in on the server's own page (a full session).
/// Returns the code, which is not kept and is shown once, in the redirect.
pub async fn create_code(
    core: &Surreal<Client>,
    owner: &Owner,
    challenge: &str,
    redirect_uri: &str,
    now: u64,
) -> Result<String, StoreError> {
    if challenge.len() != 43 || redirect_uri.is_empty() || redirect_uri.len() > 512 {
        return Err(StoreError::Invalid("a 43 character S256 challenge and a redirect address are required".into()));
    }
    let raw = auth::generate_code();
    core.query(
        "CREATE nexus_codes SET code_hash = $hash, user = $user, org_db = $org, challenge = $challenge, \
         redirect_uri = $redirect, issued_at = $now, used = false;",
    )
    .bind(("hash", auth::hash(&raw)))
    .bind(("user", owner.user.clone()))
    .bind(("org", owner.org_db.clone()))
    .bind(("challenge", challenge.to_string()))
    .bind(("redirect", redirect_uri.to_string()))
    .bind(("now", now as i64))
    .await?
    .check()?;
    Ok(raw)
}

/// Spend a login code. The code is marked used in one statement, so two requests cannot both win.
pub async fn redeem_code(
    core: &Surreal<Client>,
    raw: &str,
    verifier: &str,
    redirect_uri: &str,
    now: u64,
) -> Result<Owner, StoreError> {
    let mut response = core
        .query("UPDATE nexus_codes SET used = true WHERE code_hash = $hash AND used = false RETURN BEFORE;")
        .bind(("hash", auth::hash(raw)))
        .await?
        .check()?;
    let before: Vec<Value> = response.take(0)?;
    let row = before.first().ok_or(AuthError::CodeUnusable)?;
    let mut grant = CodeGrant {
        challenge: text(row, "challenge"),
        redirect_uri: text(row, "redirect_uri"),
        issued_at: number(row, "issued_at"),
        used: false,
    };
    grant.redeem(verifier, redirect_uri, now)?;
    Ok(Owner { user: text(row, "user"), org_db: text(row, "org_db") })
}

/// What the app tells us about itself when it registers.
pub struct NewDevice<'a> {
    pub name: &'a str,
    pub platform: &'a str,
    pub app_version: &'a str,
    /// ed25519 public key, standard base64 (32 bytes).
    pub public_key: &'a str,
}

/// Register an installation. Returns the device id.
pub async fn register_device(core: &Surreal<Client>, owner: &Owner, device: NewDevice<'_>) -> Result<String, StoreError> {
    let name = device.name.trim();
    if name.is_empty() || name.chars().count() > 80 || device.platform.len() > 32 || device.app_version.len() > 32 {
        return Err(StoreError::Invalid("name the device (80 characters at most)".into()));
    }
    auth::device_key(device.public_key)
        .map_err(|_| StoreError::Invalid("the device key must be a 32 byte ed25519 public key in base64".into()))?;
    let mut response = core
        .query("SELECT count() AS count FROM nexus_devices WHERE org_db = $org AND user = $user AND revoked_at = NONE GROUP ALL;")
        .bind(("org", owner.org_db.clone()))
        .bind(("user", owner.user.clone()))
        .await?
        .check()?;
    let counted: Vec<Value> = response.take(0)?;
    if number(counted.first().unwrap_or(&Value::Null), "count") >= MAX_DEVICES as u64 {
        return Err(StoreError::Invalid(format!("at most {MAX_DEVICES} devices: remove one first")));
    }
    let mut response = core
        .query(
            "CREATE nexus_devices SET user = $user, org_db = $org, name = $name, platform = $platform, \
             app_version = $version, public_key = $key RETURN <string> record::id(id) AS id;",
        )
        .bind(("user", owner.user.clone()))
        .bind(("org", owner.org_db.clone()))
        .bind(("name", name.to_string()))
        .bind(("platform", device.platform.to_string()))
        .bind(("version", device.app_version.to_string()))
        .bind(("key", device.public_key.to_string()))
        .await?
        .check()?;
    let made: Vec<Value> = response.take(0)?;
    Ok(text(made.first().unwrap_or(&Value::Null), "id"))
}

/// A new pair of tokens. The raw values are shown once.
#[derive(Debug, Clone)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub access_expires_at: u64,
    pub device: String,
}

async fn new_access(core: &Surreal<Client>, device: &str, owner: &Owner, now: u64) -> Result<(String, u64), StoreError> {
    let raw = auth::generate_access();
    let expires = now + auth::ACCESS_TTL;
    core.query(
        "CREATE nexus_access SET token_hash = $hash, device = $device, user = $user, org_db = $org, expires_at = $exp; \
         DELETE nexus_access WHERE expires_at < $now;",
    )
    .bind(("hash", auth::hash(&raw)))
    .bind(("device", device.to_string()))
    .bind(("user", owner.user.clone()))
    .bind(("org", owner.org_db.clone()))
    .bind(("exp", expires as i64))
    .bind(("now", now as i64))
    .await?
    .check()?;
    Ok((raw, expires))
}

/// First tokens for a freshly registered device (after [`redeem_code`] and [`register_device`]).
pub async fn start_session(core: &Surreal<Client>, device: &str, owner: &Owner, now: u64) -> Result<Tokens, StoreError> {
    let refresh = auth::generate_refresh();
    core.query(
        "CREATE nexus_families SET device = $device, user = $user, org_db = $org, current_hash = $hash, \
         created_at = $now, last_used_at = $now, revoked = false;",
    )
    .bind(("device", device.to_string()))
    .bind(("user", owner.user.clone()))
    .bind(("org", owner.org_db.clone()))
    .bind(("hash", auth::hash(&refresh)))
    .bind(("now", now as i64))
    .await?
    .check()?;
    let (access, access_expires_at) = new_access(core, device, owner, now).await?;
    Ok(Tokens { access, refresh, access_expires_at, device: device.to_string() })
}

/// Is this person active and this device not revoked?
async fn usable(core: &Surreal<Client>, owner: &Owner, device: &str) -> Result<bool, StoreError> {
    let mut response = core
        .query(
            "SELECT is_active FROM type::record($user); \
             SELECT revoked_at FROM type::record('nexus_devices', $device);",
        )
        .bind(("user", owner.user.clone()))
        .bind(("device", device.to_string()))
        .await?
        .check()?;
    let user: Vec<Value> = response.take(0)?;
    let dev: Vec<Value> = response.take(1)?;
    let active = user.first().and_then(|u| u.get("is_active")).and_then(Value::as_bool).unwrap_or(false);
    let live = dev.first().is_some_and(|d| d.get("revoked_at").is_none_or(Value::is_null));
    Ok(active && live)
}

/// The device's proof that it holds its key: a signature over the presented token's hash and `timestamp`
/// (see [`auth::refresh_proof_message`]).
pub struct RefreshProof<'a> {
    pub timestamp: u64,
    pub signature: &'a [u8],
}

/// Exchange a refresh token for a new pair. The old refresh token stops working (after the grace window);
/// presenting one twice revokes the device's whole family. The proof is checked first, so a stolen token
/// without the device key can neither refresh nor trigger a revocation.
pub async fn refresh(core: &Surreal<Client>, raw: &str, proof: RefreshProof<'_>, now: u64) -> Result<Tokens, StoreError> {
    if !raw.starts_with(auth::REFRESH_PREFIX) {
        return Err(AuthError::InvalidRefresh.into());
    }
    let presented = auth::hash(raw);
    let mut response = core
        .query(
            "SELECT <string> record::id(id) AS id, device, user, org_db, current_hash, previous_hash, previous_at, \
             created_at, last_used_at, revoked FROM nexus_families \
             WHERE current_hash = $h OR previous_hash = $h LIMIT 1;",
        )
        .bind(("h", presented.clone()))
        .await?
        .check()?;
    let found: Vec<Value> = response.take(0)?;
    let row = found.first().ok_or(AuthError::InvalidRefresh)?;
    let (id, device) = (text(row, "id"), text(row, "device"));
    let owner = Owner { user: text(row, "user"), org_db: text(row, "org_db") };
    let stored_current = text(row, "current_hash");
    let mut family = Family {
        created_at: number(row, "created_at"),
        last_used_at: number(row, "last_used_at"),
        current: stored_current.clone(),
        previous: row
            .get("previous_hash")
            .and_then(Value::as_str)
            .map(|h| (h.to_string(), number(row, "previous_at"))),
        revoked: row.get("revoked").and_then(Value::as_bool).unwrap_or(false),
    };
    if !usable(core, &owner, &device).await? {
        return Err(AuthError::Revoked.into());
    }
    let mut response = core
        .query("SELECT public_key FROM type::record('nexus_devices', $device);")
        .bind(("device", device.clone()))
        .await?
        .check()?;
    let keys: Vec<Value> = response.take(0)?;
    let key = auth::device_key(&text(keys.first().unwrap_or(&Value::Null), "public_key"))?;
    auth::verify_refresh_proof(&key, &presented, proof.timestamp, proof.signature, now)?;
    let next = auth::generate_refresh();
    match family.rotate(&presented, auth::hash(&next), now) {
        Ok(()) => {}
        Err(AuthError::ReuseDetected) => {
            core.query("UPDATE type::record('nexus_families', $id) SET revoked = true; DELETE nexus_access WHERE device = $device;")
                .bind(("id", id))
                .bind(("device", device))
                .await?
                .check()?;
            return Err(StoreError::Reused(owner));
        }
        Err(other) => return Err(other.into()),
    }
    // Compare-and-swap: if another request rotated this family meanwhile, this one loses and the app retries.
    let mut response = core
        .query(
            "SELECT VALUE <string> record::id(id) FROM (UPDATE type::record('nexus_families', $id) SET \
             current_hash = $current, previous_hash = $previous, previous_at = $previous_at, last_used_at = $now \
             WHERE current_hash = $expected AND revoked = false);",
        )
        .bind(("id", id))
        .bind(("current", family.current.clone()))
        .bind(("previous", family.previous.as_ref().map(|(h, _)| h.clone())))
        .bind(("previous_at", family.previous.as_ref().map(|(_, at)| *at as i64)))
        .bind(("now", now as i64))
        .bind(("expected", stored_current))
        .await?
        .check()?;
    let swapped: Vec<Value> = response.take(0)?;
    if swapped.is_empty() {
        return Err(AuthError::InvalidRefresh.into());
    }
    let (access, access_expires_at) = new_access(core, &device, &owner, now).await?;
    Ok(Tokens { access, refresh: next, access_expires_at, device })
}

/// A request's Nexus identity, once its access token has been checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NexusSession {
    pub device: String,
    pub owner: Owner,
}

// shortcut: no lookup cache, one query round trip per request; add a short TTL cache like `api_token::lookup` if it shows up in profiles.
/// Find the session for an access token: not expired, device not revoked, person still active.
pub async fn lookup_access(core: &Surreal<Client>, raw: &str, now: u64) -> Result<Option<NexusSession>, StoreError> {
    if !raw.starts_with(auth::ACCESS_PREFIX) {
        return Ok(None);
    }
    let mut response = core
        .query("SELECT device, user, org_db FROM nexus_access WHERE token_hash = $hash AND expires_at > $now LIMIT 1;")
        .bind(("hash", auth::hash(raw)))
        .bind(("now", now as i64))
        .await?
        .check()?;
    let found: Vec<Value> = response.take(0)?;
    let Some(row) = found.first() else { return Ok(None) };
    let session = NexusSession {
        device: text(row, "device"),
        owner: Owner { user: text(row, "user"), org_db: text(row, "org_db") },
    };
    Ok(usable(core, &session.owner, &session.device).await?.then_some(session))
}

/// The app of someone who was in no organization follows them into their first one. Its tokens stay good. `false` when the
/// device was not waiting for one.
pub async fn place_device(core: &Surreal<Client>, session: &NexusSession, org_db: &str) -> Result<bool, StoreError> {
    let mut response = core
        .query(
            // One block, so all three or none.
            "{ \
               LET $moved = (UPDATE nexus_devices SET org_db = $org WHERE id = type::record('nexus_devices', $device) AND user = $user AND org_db = ''); \
               UPDATE nexus_families SET org_db = $org WHERE device = $device AND user = $user AND org_db = ''; \
               UPDATE nexus_access SET org_db = $org WHERE device = $device AND user = $user AND org_db = ''; \
               RETURN count($moved); \
             };",
        )
        .bind(("org", org_db.to_string()))
        .bind(("device", session.device.clone()))
        .bind(("user", session.owner.user.clone()))
        .await?
        .check()?;
    let moved: Option<i64> = response.take(0)?;
    Ok(moved.unwrap_or(0) > 0)
}

/// What a person sees of a device.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub app_version: String,
    pub created_at: Value,
    pub last_used_at: Value,
    pub revoked_at: Value,
}

pub async fn list_devices(core: &Surreal<Client>, owner: &Owner) -> Result<Vec<DeviceInfo>, StoreError> {
    let mut response = core
        .query(
            "SELECT <string> record::id(id) AS id, name, platform, app_version, created_at, last_used_at, revoked_at \
             FROM nexus_devices WHERE org_db = $org AND user = $user ORDER BY created_at DESC;",
        )
        .bind(("org", owner.org_db.clone()))
        .bind(("user", owner.user.clone()))
        .await?
        .check()?;
    let rows: Vec<Value> = response.take(0)?;
    let field = |row: &Value, key: &str| row.get(key).cloned().unwrap_or(Value::Null);
    Ok(rows
        .iter()
        .map(|r| DeviceInfo {
            id: text(r, "id"),
            name: text(r, "name"),
            platform: text(r, "platform"),
            app_version: text(r, "app_version"),
            created_at: field(r, "created_at"),
            last_used_at: field(r, "last_used_at"),
            revoked_at: field(r, "revoked_at"),
        })
        .collect())
}

/// Sign a device out for good: its refresh family and access tokens stop working and its key is dropped.
/// `false` when the person has no such live device. (Audit rows are written by the caller, which knows who acted.)
pub async fn revoke_device(core: &Surreal<Client>, id: &str, owner: &Owner) -> Result<bool, StoreError> {
    let mut response = core
        .query(
            "SELECT VALUE <string> record::id(id) FROM (UPDATE nexus_devices SET revoked_at = time::now(), public_key = '' \
             WHERE id = type::record('nexus_devices', $id) AND user = $user AND org_db = $org AND revoked_at = NONE);",
        )
        .bind(("id", id.to_string()))
        .bind(("user", owner.user.clone()))
        .bind(("org", owner.org_db.clone()))
        .await?
        .check()?;
    let done: Vec<Value> = response.take(0)?;
    if done.is_empty() {
        return Ok(false);
    }
    core.query("UPDATE nexus_families SET revoked = true WHERE device = $id; DELETE nexus_access WHERE device = $id;")
        .bind(("id", id.to_string()))
        .await?
        .check()?;
    Ok(true)
}
