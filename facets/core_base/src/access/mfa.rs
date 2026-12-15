//! A second factor: a time-based one-time code (TOTP, RFC 6238) and recovery codes, with their storage
//! (`migrations/core/055_mfa_and_device_codes.surql`). The rules of when a factor is asked for are in [`step_up`]; the
//! endpoints are in `aether_core_api::mfa_api`.
//!
//! The secret is kept encrypted (`SecretBox`); recovery codes only as hashes. A code is single-use: its time step is
//! spent in one statement, so two requests cannot both pass with it. Failures lock the factor, not the account.

use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use surrealdb::{Surreal, engine::any::Any as Client};
use thiserror::Error;

use crate::secrets::SecretBox;

/// Seconds a code is valid for.
pub const STEP: u64 = 30;
/// Wrong codes in a row before the factor is locked.
pub const MAX_FAILURES: i64 = 5;
/// Seconds the factor stays locked.
pub const LOCK_SECS: i64 = 300;
const RECOVERY_CODES: usize = 10;
/// No 0/o, 1/l/i: a code read from paper is not mistaken.
const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

#[derive(Debug, Error)]
pub enum MfaError {
    #[error("{0}")]
    Invalid(String),
    #[error("database error: {0}")]
    Database(#[from] surrealdb::Error),
    #[error("the stored secret could not be read")]
    Secret,
}

/// Why a code was not accepted. The answer to the person is the same for `Wrong` whatever was wrong with it.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotEnrolled,
    Locked,
    Wrong,
}

/// What the organization's policy asks of a person who is about to get the app a login code.
#[derive(Debug, PartialEq, Eq)]
pub enum Need {
    Nothing,
    /// A code from their factor.
    Code,
    /// They must set up a factor first.
    Enroll,
}

/// The policy as it applies to one person: `required_for_roles` is `required` for someone holding one of
/// `required_roles`, `optional` for anyone else. Every other value passes through.
pub fn effective_policy<'a>(policy: Option<&'a str>, required_roles: &[String], roles: &[String]) -> Option<&'a str> {
    match policy {
        Some("required_for_roles") if roles.iter().any(|role| required_roles.contains(role)) => Some("required"),
        Some("required_for_roles") => Some("optional"),
        other => other,
    }
}

/// `off`: never asked. `optional` (the default): asked when they have set one up. `required`: they must have one.
pub fn step_up(policy: Option<&str>, enrolled: bool) -> Need {
    match (policy.unwrap_or("optional"), enrolled) {
        ("off", _) => Need::Nothing,
        ("required", false) => Need::Enroll,
        (_, true) => Need::Code,
        _ => Need::Nothing,
    }
}

/// The strictest of several policies: `required`, then `optional` (also no policy or an unknown one), then `off`.
pub fn strictest<'a>(policies: impl IntoIterator<Item = Option<&'a str>>) -> Option<&'a str> {
    let rank = |p: &Option<&str>| match *p {
        Some("required") => 2,
        Some("off") => 0,
        _ => 1,
    };
    policies.into_iter().max_by_key(rank).flatten()
}

/// Whether the identity provider says it checked a second factor (`amr`, RFC 8176), as a list or a single string.
pub fn provider_did_mfa(claims: Option<&Value>) -> bool {
    const FACTORS: [&str; 5] = ["mfa", "otp", "hwk", "swk", "fpt"];
    let is_factor = |v: &Value| v.as_str().is_some_and(|s| FACTORS.contains(&s));
    match claims.map(|c| &c["amr"]) {
        Some(Value::Array(values)) => values.iter().any(is_factor),
        Some(value) => is_factor(value),
        None => false,
    }
}

/// What sign-in asks for: nothing more when a trusted provider already checked a second factor, else [`step_up`].
pub fn sign_in_need(policy: Option<&str>, enrolled: bool, provider_mfa_trusted: bool) -> Need {
    if provider_mfa_trusted { Need::Nothing } else { step_up(policy, enrolled) }
}

pub fn new_secret() -> Vec<u8> {
    let mut bytes = [0u8; 20];
    rand::RngExt::fill(&mut rand::rng(), &mut bytes);
    bytes.to_vec()
}

/// What an authenticator app is given (RFC 4648 base32, no padding).
pub fn base32(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut out, mut buffer, mut bits) = (String::new(), 0u32, 0);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(DIGITS[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(DIGITS[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

/// The link an authenticator app reads from the QR code.
pub fn otpauth_uri(issuer: &str, account: &str, secret: &[u8]) -> String {
    let enc = |text: &str| -> String { text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() };
    format!("otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period={STEP}", enc(issuer), enc(account), base32(secret), enc(issuer))
}

/// The six digits for one time step.
pub fn totp_at(secret: &[u8], step: u64) -> u32 {
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(secret).expect("HMAC takes a key of any size");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = (hash[19] & 0x0f) as usize;
    let number = u32::from_be_bytes([hash[offset] & 0x7f, hash[offset + 1], hash[offset + 2], hash[offset + 3]]);
    number % 1_000_000
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// The time step a code is right for: the current one or a neighbour (clocks differ), and later than `last_step`, the
/// last one that was used. `None` when it is wrong or already used.
pub fn check(secret: &[u8], code: &str, now: u64, last_step: i64) -> Option<u64> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let current = now / STEP;
    let mut found = None;
    for step in current.saturating_sub(1)..=current + 1 {
        // Every step is compared, so the time taken does not say which one was near.
        if same(&format!("{:06}", totp_at(secret, step)), &code) && (step as i64) > last_step {
            found = Some(step);
        }
    }
    found
}

/// Ten new recovery codes to show once, as `xxxxxx-xxxxxx`.
pub fn new_recovery_codes() -> Vec<String> {
    (0..RECOVERY_CODES)
        .map(|_| {
            let mut bytes = [0u8; 12];
            rand::RngExt::fill(&mut rand::rng(), &mut bytes);
            let letters: String = bytes.iter().map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char).collect();
            format!("{}-{}", &letters[..6], &letters[6..])
        })
        .collect()
}

/// A recovery code as it is compared: lower case, without the dash or spaces.
fn normalize(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

fn recovery_hash(code: &str) -> String {
    super::api_token::hash(&normalize(code))
}

#[derive(Debug, Clone)]
pub struct Factor {
    secret_enc: String,
    pub confirmed: bool,
    pub last_step: i64,
    pub locked_until: i64,
}

fn factor_of(row: &Value) -> Factor {
    Factor {
        secret_enc: row["secret_enc"].as_str().unwrap_or_default().to_string(),
        confirmed: row["confirmed"].as_bool().unwrap_or(false),
        last_step: row["last_step"].as_i64().unwrap_or(-1),
        locked_until: row["locked_until"].as_i64().unwrap_or(0),
    }
}

pub async fn factor(core: &Surreal<Client>, user: &str) -> Result<Option<Factor>, MfaError> {
    let mut response = core.query("SELECT * FROM user_factors WHERE user = $user LIMIT 1;").bind(("user", user.to_string())).await?.check()?;
    let rows: Vec<Value> = response.take(0)?;
    Ok(rows.first().map(factor_of))
}

/// Whether the person has a second factor: an authenticator app that was confirmed, or a passkey.
pub async fn enrolled(core: &Surreal<Client>, user: &str) -> Result<bool, MfaError> {
    Ok(factor(core, user).await?.is_some_and(|f| f.confirmed) || passkeys(core, user).await? > 0)
}

async fn passkeys(core: &Surreal<Client>, user: &str) -> Result<usize, MfaError> {
    let rows: Vec<Value> = core
        .query("SELECT id FROM passkeys WHERE user = $user;")
        .bind(("user", user.to_string()))
        .await?
        .check()?
        .take(0)?;
    Ok(rows.len())
}

/// Recovery codes for a person whose only factor is a passkey, when they have none left; `None` otherwise.
pub async fn recovery_for_passkey(core: &Surreal<Client>, user: &str) -> Result<Option<Vec<String>>, MfaError> {
    if recovery_left(core, user).await? > 0 {
        return Ok(None);
    }
    let codes = new_recovery_codes();
    let rows: Vec<Value> = codes.iter().map(|c| json!({ "user": user, "hash": recovery_hash(c), "used": false })).collect();
    core.query("DELETE mfa_recovery WHERE user = $user; INSERT INTO mfa_recovery $rows;")
        .bind(("user", user.to_string()))
        .bind(("rows", rows))
        .await?
        .check()?;
    Ok(Some(codes))
}

/// How recently a factor must have been given for the actions that ask for one.
pub const RECENT_MFA_SECS: i64 = 300;

pub fn is_recent(mfa_at_unix: Option<i64>, max_age_secs: i64, now_unix: i64) -> bool {
    mfa_at_unix.is_some_and(|at| now_unix - at <= max_age_secs)
}

/// How long "has a confirmed factor" is remembered. [`forget_factor`] drops it at once on a change; this bounds what a
/// read racing that change can leave behind, and a cache another server process does not share.
const CONFIRMED_TTL: std::time::Duration = std::time::Duration::from_secs(60);

fn confirmed_key(user: &str) -> String {
    format!("mfa:confirmed:{user}")
}

/// Whether the person has a confirmed factor, for the check every request makes. Sign-in and step-up read the factor
/// itself. A read that fails is an error, never "no factor".
pub async fn has_confirmed_factor(cache: &crate::cache::Cache, core: &Surreal<Client>, user: &str) -> Result<bool, MfaError> {
    let key = confirmed_key(user);
    if let Ok(Some(value)) = cache.kernel_get(&key) {
        return Ok(value.as_slice() == b"1");
    }
    let confirmed = enrolled(core, user).await?;
    let _ = cache.kernel_set(&key, if confirmed { &b"1"[..] } else { &b"0"[..] }, Some(CONFIRMED_TTL));
    Ok(confirmed)
}

/// Call after a factor is confirmed or removed.
pub fn forget_factor(cache: &crate::cache::Cache, user: &str) {
    if let Err(error) = cache.kernel_invalidate(&confirmed_key(user)) {
        log::warn!("mfa: the cached factor state of `{user}` was not dropped: {error}");
    }
}

/// Start setting up a factor: a new secret (kept encrypted), not yet in use. Replaces an unfinished setup.
pub async fn begin(core: &Surreal<Client>, secrets: &SecretBox, user: &str, secret: &[u8]) -> Result<(), MfaError> {
    if factor(core, user).await?.is_some_and(|f| f.confirmed) {
        return Err(MfaError::Invalid("a second factor is already set up; remove it first".into()));
    }
    core.query("DELETE user_factors WHERE user = $user; CREATE user_factors SET user = $user, kind = 'totp', secret_enc = $secret, confirmed = false, last_step = -1, failures = 0, locked_until = 0;")
        .bind(("user", user.to_string()))
        .bind(("secret", secrets.encrypt(&to_hex(secret))))
        .await?
        .check()?;
    Ok(())
}

fn secret_of(secrets: &SecretBox, factor: &Factor) -> Result<Vec<u8>, MfaError> {
    from_hex(&secrets.decrypt(&factor.secret_enc).map_err(|_| MfaError::Secret)?).ok_or(MfaError::Secret)
}

/// Finish setting up: the first code proves the app has the secret. Returns the recovery codes, shown once.
pub async fn confirm(core: &Surreal<Client>, secrets: &SecretBox, user: &str, code: &str, now: u64) -> Result<Vec<String>, MfaError> {
    let pending = factor(core, user).await?.filter(|f| !f.confirmed).ok_or_else(|| MfaError::Invalid("start the setup first".into()))?;
    let step = check(&secret_of(secrets, &pending)?, code, now, -1).ok_or_else(|| MfaError::Invalid("that code is not right".into()))?;
    let codes = new_recovery_codes();
    let rows: Vec<Value> = codes.iter().map(|c| json!({ "user": user, "hash": recovery_hash(c), "used": false })).collect();
    let mut response = core
        .query("UPDATE user_factors SET confirmed = true, last_step = $step, failures = 0 WHERE user = $user AND confirmed = false RETURN AFTER; DELETE mfa_recovery WHERE user = $user; INSERT INTO mfa_recovery $rows;")
        .bind(("user", user.to_string()))
        .bind(("step", step as i64))
        .bind(("rows", rows))
        .await?
        .check()?;
    let changed: Vec<Value> = response.take(0)?;
    if changed.is_empty() {
        return Err(MfaError::Invalid("start the setup first".into()));
    }
    Ok(codes)
}

/// Remove the authenticator app. The recovery codes stay while a passkey still needs them.
pub async fn remove(core: &Surreal<Client>, user: &str) -> Result<(), MfaError> {
    core.query("DELETE user_factors WHERE user = $user;").bind(("user", user.to_string())).await?.check()?;
    forget_unused_recovery(core, user).await
}

/// Call after a factor is removed: recovery codes with nothing left to recover are deleted.
pub async fn forget_unused_recovery(core: &Surreal<Client>, user: &str) -> Result<(), MfaError> {
    if !enrolled(core, user).await? {
        core.query("DELETE mfa_recovery WHERE user = $user;").bind(("user", user.to_string())).await?.check()?;
    }
    Ok(())
}

pub async fn recovery_left(core: &Surreal<Client>, user: &str) -> Result<usize, MfaError> {
    let mut response = core.query("SELECT id FROM mfa_recovery WHERE user = $user AND used = false;").bind(("user", user.to_string())).await?.check()?;
    let rows: Vec<Value> = response.take(0)?;
    Ok(rows.len())
}

async fn failed(core: &Surreal<Client>, user: &str, now: u64) -> Result<(), MfaError> {
    let mut response = core.query("UPDATE user_factors SET failures += 1 WHERE user = $user RETURN AFTER;").bind(("user", user.to_string())).await?.check()?;
    let rows: Vec<Value> = response.take(0)?;
    if rows.first().and_then(|r| r["failures"].as_i64()).unwrap_or(0) >= MAX_FAILURES {
        core.query("UPDATE user_factors SET failures = 0, locked_until = $until WHERE user = $user;")
            .bind(("user", user.to_string()))
            .bind(("until", now as i64 + LOCK_SECS))
            .await?
            .check()?;
    }
    Ok(())
}

/// Check a code from the person's app, or one of their recovery codes. Each is good once.
pub async fn verify(core: &Surreal<Client>, secrets: &SecretBox, user: &str, code: &str, now: u64) -> Result<Result<(), Refused>, MfaError> {
    let Some(factor) = factor(core, user).await?.filter(|f| f.confirmed) else {
        // A passkey-only person has no app, only recovery codes: 60 random bits, so no lock is needed against guessing.
        if passkeys(core, user).await? == 0 {
            return Ok(Err(Refused::NotEnrolled));
        }
        return Ok(if spend_recovery(core, user, code).await? { Ok(()) } else { Err(Refused::Wrong) });
    };
    if factor.locked_until > now as i64 {
        return Ok(Err(Refused::Locked));
    }
    let digits: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let accepted = if digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit()) {
        match check(&secret_of(secrets, &factor)?, &digits, now, factor.last_step) {
            // The step is spent in one statement: a second request with the same code finds `last_step` already moved.
            Some(step) => {
                let mut response = core
                    .query("UPDATE user_factors SET last_step = $step, failures = 0 WHERE user = $user AND confirmed = true AND last_step < $step RETURN AFTER;")
                    .bind(("user", user.to_string()))
                    .bind(("step", step as i64))
                    .await?
                    .check()?;
                let rows: Vec<Value> = response.take(0)?;
                !rows.is_empty()
            }
            None => false,
        }
    } else {
        let spent = spend_recovery(core, user, code).await?;
        if spent {
            core.query("UPDATE user_factors SET failures = 0 WHERE user = $user;").bind(("user", user.to_string())).await?.check()?;
        }
        spent
    };
    if accepted {
        return Ok(Ok(()));
    }
    failed(core, user, now).await?;
    Ok(Err(Refused::Wrong))
}

/// Use up one recovery code; `false` when it is not one of the person's unused ones.
async fn spend_recovery(core: &Surreal<Client>, user: &str, code: &str) -> Result<bool, MfaError> {
    if normalize(code).len() != 12 {
        return Ok(false);
    }
    let mut response = core
        .query("UPDATE mfa_recovery SET used = true WHERE user = $user AND hash = $hash AND used = false RETURN AFTER;")
        .bind(("user", user.to_string()))
        .bind(("hash", recovery_hash(code)))
        .await?
        .check()?;
    let rows: Vec<Value> = response.take(0)?;
    Ok(!rows.is_empty())
}

/// Undo [`verify`] spending a recovery code, when the sign-in it was spent on did not happen. A code from the app
/// matches no stored hash, so this does nothing for it.
pub async fn give_back_recovery(core: &Surreal<Client>, user: &str, code: &str) -> Result<(), MfaError> {
    core.query("UPDATE mfa_recovery SET used = false WHERE user = $user AND hash = $hash;")
        .bind(("user", user.to_string()))
        .bind(("hash", recovery_hash(code)))
        .await?
        .check()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_for_roles_asks_only_the_listed_roles() {
        let admin = ["org_admin".to_string()];
        let policy = Some("required_for_roles");
        assert_eq!(effective_policy(policy, &admin, &admin), Some("required"));
        assert_eq!(effective_policy(policy, &admin, &["sales".to_string()]), Some("optional"));
        assert_eq!(effective_policy(Some("off"), &admin, &admin), Some("off"));
        assert_eq!(effective_policy(None, &admin, &admin), None);
    }

    const RFC_SECRET: &[u8] = b"12345678901234567890";

    #[test]
    fn codes_match_the_rfc_6238_vectors() {
        for (time, code) in [(59, 287082), (1_111_111_109, 81804), (1_111_111_111, 50471), (1_234_567_890, 5924), (2_000_000_000, 279037)] {
            assert_eq!(totp_at(RFC_SECRET, time / STEP), code, "at {time}");
        }
    }

    #[test]
    fn a_code_is_good_for_its_step_and_its_neighbours_and_once() {
        let now = 1_234_567_890;
        let code = format!("{:06}", totp_at(RFC_SECRET, now / STEP));
        assert_eq!(check(RFC_SECRET, &code, now, -1), Some(now / STEP));
        assert_eq!(check(RFC_SECRET, &code, now + STEP, -1), Some(now / STEP), "one step late (clock drift)");
        assert_eq!(check(RFC_SECRET, &code, now + 3 * STEP, -1), None, "three steps late");
        assert_eq!(check(RFC_SECRET, &code, now, (now / STEP) as i64), None, "already used");
        assert_eq!(check(RFC_SECRET, &format!("{} {}", &code[..3], &code[3..]), now, -1), Some(now / STEP), "a space in the middle is fine");
        for bad in ["", "12345", "1234567", "abcdef", "000000"] {
            assert_eq!(check(RFC_SECRET, bad, now, -1), None, "{bad:?}");
        }
    }

    #[test]
    fn base32_and_the_authenticator_link() {
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32(b"fooba"), "MZXW6YTB");
        let uri = otpauth_uri("Aether", "ann@example.com", RFC_SECRET);
        assert_eq!(uri, "otpauth://totp/Aether:ann%40example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Aether&algorithm=SHA1&digits=6&period=30");
        assert_eq!(from_hex(&to_hex(RFC_SECRET)).as_deref(), Some(RFC_SECRET));
        assert_eq!(from_hex("abc"), None);
    }

    #[test]
    fn recovery_codes_are_distinct_and_compared_without_dashes_or_case() {
        let codes = new_recovery_codes();
        assert_eq!(codes.len(), 10);
        assert!(codes.iter().all(|c| c.len() == 13 && c.as_bytes()[6] == b'-'));
        assert_eq!(codes.iter().collect::<std::collections::HashSet<_>>().len(), 10);
        assert_eq!(recovery_hash(&codes[0]), recovery_hash(&codes[0].replace('-', " ").to_uppercase()));
        assert_ne!(recovery_hash(&codes[0]), recovery_hash(&codes[1]));
    }

    #[test]
    fn the_policy_decides_when_a_code_is_asked_for() {
        assert_eq!(step_up(None, false), Need::Nothing);
        assert_eq!(step_up(None, true), Need::Code, "a factor that was set up is used");
        assert_eq!(step_up(Some("off"), true), Need::Nothing);
        assert_eq!(step_up(Some("optional"), false), Need::Nothing);
        assert_eq!(step_up(Some("required"), false), Need::Enroll);
        assert_eq!(step_up(Some("required"), true), Need::Code);
        assert_eq!(step_up(Some("nonsense"), false), Need::Nothing);
    }

    #[test]
    fn the_strictest_policy_wins() {
        assert_eq!(strictest([Some("off"), Some("required")]), Some("required"));
        assert_eq!(strictest([Some("off"), None]), None, "no policy is optional, stricter than off");
        assert_eq!(strictest([Some("off")]), Some("off"));
        assert_eq!(strictest([]), None);
    }

    #[test]
    fn amr_as_string_or_list_and_garbage_is_not_mfa() {
        assert!(provider_did_mfa(Some(&json!({ "amr": ["pwd", "mfa"] }))));
        assert!(provider_did_mfa(Some(&json!({ "amr": "otp" }))));
        assert!(!provider_did_mfa(Some(&json!({ "amr": ["pwd"] }))));
        assert!(!provider_did_mfa(Some(&json!({ "amr": 42 }))));
        assert!(!provider_did_mfa(Some(&json!({ "sub": "x" }))));
        assert!(!provider_did_mfa(None));
    }

    #[test]
    fn a_trusted_provider_factor_means_no_code() {
        assert_eq!(sign_in_need(Some("required"), false, true), Need::Nothing);
        assert_eq!(sign_in_need(Some("required"), false, false), Need::Enroll);
    }
}
