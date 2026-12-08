//! The device-code sign-in of the native app (RFC 8628) for an app with no usable browser: it shows a short code and an
//! address, and the person approves on another device. Storage: `migrations/core/055_mfa_and_device_codes.surql`.
//!
//! The app holds a long random `device_code` (only its hash is stored). The person types the short `user_code`, sees which
//! app asked and from where, and approves or refuses it. A code lives 10 minutes, is spent once, and polling faster than
//! the interval is told to slow down.

use serde_json::Value;
use surrealdb::{Surreal, engine::any::Any as Client};

use super::nexus_auth as auth;
use super::nexus_store::{Owner, StoreError};

/// Seconds a device code lives.
pub const TTL: u64 = 600;
/// Seconds the app waits between polls.
pub const INTERVAL: u64 = 5;
/// Most requests waiting for a person at once, on the whole server.
pub const MAX_PENDING: u64 = 1000;
/// No vowels or look-alikes: a code read aloud or from a screen is not mistaken, and spells no word.
const ALPHABET: &[u8] = b"BCDFGHJKLMNPQRSTVWXZ";

pub struct Requested<'a> {
    pub name: &'a str,
    pub platform: &'a str,
    pub ip: &'a str,
}

pub struct Grant {
    pub device_code: String,
    /// `XXXX-XXXX`.
    pub user_code: String,
}

/// What the person is shown before they approve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub name: String,
    pub platform: String,
    pub ip: String,
    pub issued_at: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Poll {
    Pending,
    SlowDown,
    Denied,
    Expired,
    Approved(Owner),
}

fn text(row: &Value, key: &str) -> String {
    row.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn normalize(user_code: &str) -> String {
    user_code.chars().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_uppercase()).collect()
}

fn clip(value: &str, max: usize) -> String {
    value.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn new_user_code() -> String {
    let mut bytes = [0u8; 8];
    rand::RngExt::fill(&mut rand::rng(), &mut bytes);
    let letters: String = bytes.iter().map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char).collect();
    format!("{}-{}", &letters[..4], &letters[4..])
}

pub async fn start(core: &Surreal<Client>, who: &Requested<'_>, now: u64) -> Result<Grant, StoreError> {
    let device_code = auth::generate_code();
    let user_code = new_user_code();
    // Spent and expired requests are not kept.
    core.query("DELETE nexus_device_codes WHERE issued_at < $old;").bind(("old", now.saturating_sub(3600) as i64)).await?.check()?;
    // However many addresses ask, only so many codes wait at once: the fewer there are, the less a guess can hit.
    let mut response = core.query("SELECT count() AS n FROM nexus_device_codes WHERE state = 'pending' AND issued_at > $min GROUP ALL;").bind(("min", now.saturating_sub(TTL) as i64)).await?.check()?;
    let counted: Vec<Value> = response.take(0)?;
    if counted.first().and_then(|row| row.get("n")).and_then(Value::as_u64).unwrap_or(0) >= MAX_PENDING {
        return Err(StoreError::Invalid("too many sign-ins are waiting: try again in a few minutes".into()));
    }
    core.query(
        "CREATE nexus_device_codes SET device_hash = $device, user_code_hash = $user_code, client_name = $name, client_platform = $platform, \
         client_ip = $ip, issued_at = $now, last_poll = 0, state = 'pending';",
    )
    .bind(("device", auth::hash(&device_code)))
    .bind(("user_code", auth::hash(&normalize(&user_code))))
    .bind(("name", clip(who.name, 80)))
    .bind(("platform", clip(who.platform, 40)))
    .bind(("ip", clip(who.ip, 64)))
    .bind(("now", now as i64))
    .await?
    .check()?;
    Ok(Grant { device_code, user_code })
}

/// The pending request behind a short code, for the person to look at.
pub async fn lookup(core: &Surreal<Client>, user_code: &str, now: u64) -> Result<Option<Request>, StoreError> {
    let mut response = core
        .query("SELECT * FROM nexus_device_codes WHERE user_code_hash = $hash AND state = 'pending' AND issued_at > $min LIMIT 1;")
        .bind(("hash", auth::hash(&normalize(user_code))))
        .bind(("min", now.saturating_sub(TTL) as i64))
        .await?
        .check()?;
    let rows: Vec<Value> = response.take(0)?;
    Ok(rows.first().map(|row| Request {
        name: text(row, "client_name"),
        platform: text(row, "client_platform"),
        ip: text(row, "client_ip"),
        issued_at: row.get("issued_at").and_then(Value::as_u64).unwrap_or(0),
    }))
}

/// Approve (with the person) or refuse (without) a pending request. `false` when there is none such, or it ran out.
pub async fn decide(core: &Surreal<Client>, user_code: &str, approver: Option<&Owner>, now: u64) -> Result<bool, StoreError> {
    let mut response = core
        .query(
            "UPDATE nexus_device_codes SET state = $state, user = $user, org_db = $org \
             WHERE user_code_hash = $hash AND state = 'pending' AND issued_at > $min RETURN AFTER;",
        )
        .bind(("state", if approver.is_some() { "approved" } else { "denied" }))
        .bind(("user", approver.map(|o| o.user.clone())))
        .bind(("org", approver.map(|o| o.org_db.clone())))
        .bind(("hash", auth::hash(&normalize(user_code))))
        .bind(("min", now.saturating_sub(TTL) as i64))
        .await?
        .check()?;
    let rows: Vec<Value> = response.take(0)?;
    Ok(!rows.is_empty())
}

/// The app asks whether the person has decided. An approved request is spent by this call, so it signs in once.
pub async fn poll(core: &Surreal<Client>, device_code: &str, now: u64) -> Result<Poll, StoreError> {
    let hash = auth::hash(device_code);
    let mut response = core
        .query("UPDATE nexus_device_codes SET last_poll = $now WHERE device_hash = $hash RETURN BEFORE;")
        .bind(("hash", hash.clone()))
        .bind(("now", now as i64))
        .await?
        .check()?;
    let rows: Vec<Value> = response.take(0)?;
    let Some(row) = rows.first() else { return Ok(Poll::Expired) };
    let issued = row.get("issued_at").and_then(Value::as_u64).unwrap_or(0);
    if now > issued + TTL {
        return Ok(Poll::Expired);
    }
    let last = row.get("last_poll").and_then(Value::as_u64).unwrap_or(0);
    match text(row, "state").as_str() {
        "denied" => Ok(Poll::Denied),
        "pending" if now < last + INTERVAL => Ok(Poll::SlowDown),
        "pending" => Ok(Poll::Pending),
        "approved" => {
            let mut response = core
                .query("UPDATE nexus_device_codes SET state = 'used' WHERE device_hash = $hash AND state = 'approved' RETURN BEFORE;")
                .bind(("hash", hash))
                .await?
                .check()?;
            let spent: Vec<Value> = response.take(0)?;
            Ok(spent.first().map_or(Poll::Expired, |row| Poll::Approved(Owner { user: text(row, "user"), org_db: text(row, "org_db") })))
        }
        _ => Ok(Poll::Expired),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_code_is_read_without_the_dash_or_case() {
        let code = new_user_code();
        assert!(code.len() == 9 && code.as_bytes()[4] == b'-' && code.bytes().filter(|b| *b != b'-').all(|b| ALPHABET.contains(&b)));
        assert_eq!(normalize(&code), normalize(&code.to_lowercase().replace('-', " ")));
        assert_ne!(new_user_code(), new_user_code());
    }

    #[test]
    fn what_the_app_says_about_itself_is_cut_down_before_it_is_shown() {
        assert_eq!(clip("My\nLaptop\u{7}", 80), "MyLaptop");
        assert_eq!(clip(&"x".repeat(200), 80).len(), 80);
    }
}
