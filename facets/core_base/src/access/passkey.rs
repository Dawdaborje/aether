//! Passkeys (WebAuthn): what is stored, and the checks a registration or a signed answer must pass.
//! No attestation is asked for, so the browser's own `getPublicKey()` and `getAuthenticatorData()` are used and no CBOR
//! is read here. See `docs/architecture/auth_hardening.md`.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::pkcs8::DecodePublicKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use surrealdb::{Surreal, engine::any::Any as Client};
use thiserror::Error;

pub const ES256: i64 = -7;
pub const RS256: i64 = -257;
/// How long the browser has to answer a challenge.
pub const CHALLENGE_MINUTES: i64 = 5;
/// More than anyone has devices; stops one account filling the table.
pub const MAX_PASSKEYS: usize = 20;

const USER_PRESENT: u8 = 0x01;
const USER_VERIFIED: u8 = 0x04;
const HAS_CREDENTIAL: u8 = 0x40;

#[derive(Debug, Error)]
pub enum PasskeyError {
    #[error("database error: {0}")]
    Db(#[from] surrealdb::Error),
    /// The answer does not prove what it must; the text says which check, for the log and the person.
    #[error("{0}")]
    Refused(&'static str),
}

/// What a challenge was issued for; an answer to one is no answer to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Register,
    /// A known person gives the factor (second step, step-up).
    Assert,
    /// Nobody is known yet: the passkey says who.
    SignIn,
}

impl Purpose {
    fn name(self) -> &'static str {
        match self {
            Self::Register => "register",
            Self::Assert => "assert",
            Self::SignIn => "signin",
        }
    }
}

/// What `navigator.credentials.create` gave, every byte string base64url without padding.
#[derive(Debug, Deserialize)]
pub struct Registration {
    pub client_data_json: String,
    pub authenticator_data: String,
    /// `getPublicKey()`: SubjectPublicKeyInfo.
    pub public_key: String,
    pub alg: i64,
}

/// What `navigator.credentials.get` gave.
#[derive(Debug, Deserialize)]
pub struct Assertion {
    pub credential_id: String,
    pub client_data_json: String,
    pub authenticator_data: String,
    pub signature: String,
}

#[derive(Debug, Serialize)]
pub struct Passkey {
    pub id: String,
    pub label: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

fn bytes(text: &str) -> Result<Vec<u8>, PasskeyError> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).map_err(|_| PasskeyError::Refused("the answer is not readable"))
}

fn hashed(text: &str) -> String {
    super::api_token::hash(text)
}

/// A new single-use challenge (base64url), remembered as a hash.
pub async fn challenge(core: &Surreal<Client>, purpose: Purpose, user: Option<&str>) -> Result<String, PasskeyError> {
    let mut random = [0u8; 32];
    rand::RngExt::fill(&mut rand::rng(), &mut random);
    let challenge = URL_SAFE_NO_PAD.encode(random);
    core.query(format!(
        "DELETE passkey_challenges WHERE expires_at < time::now(); \
         CREATE passkey_challenges SET hash = $hash, purpose = $purpose, user = $user, expires_at = time::now() + {CHALLENGE_MINUTES}m;"
    ))
    .bind(("hash", hashed(&challenge)))
    .bind(("purpose", purpose.name()))
    .bind(("user", user.unwrap_or_default().to_string()))
    .await?
    .check()?;
    Ok(challenge)
}

async fn spend(core: &Surreal<Client>, challenge: &str, purpose: Purpose, user: Option<&str>) -> Result<bool, PasskeyError> {
    let taken: Vec<Value> = core
        .query(
            "SELECT VALUE hash FROM (DELETE passkey_challenges WHERE hash = $hash AND purpose = $purpose \
             AND user = $user AND expires_at > time::now() RETURN BEFORE);",
        )
        .bind(("hash", hashed(challenge)))
        .bind(("purpose", purpose.name()))
        .bind(("user", user.unwrap_or_default().to_string()))
        .await?
        .check()?
        .take(0)?;
    Ok(!taken.is_empty())
}

/// `clientDataJSON`: the right kind of answer, to a challenge of ours, from an origin we trust. Returns its bytes and
/// the origin's host, which is the relying party the authenticator must have answered for.
async fn client_data(
    core: &Surreal<Client>,
    encoded: &str,
    kind: &str,
    purpose: Purpose,
    user: Option<&str>,
    origin_ok: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Result<(Vec<u8>, String), PasskeyError> {
    let raw = bytes(encoded)?;
    let data: Value = serde_json::from_slice(&raw).map_err(|_| PasskeyError::Refused("the answer is not readable"))?;
    if data["type"] != kind || data["crossOrigin"] == true {
        return Err(PasskeyError::Refused("the answer is not the kind asked for"));
    }
    let origin = data["origin"].as_str().unwrap_or_default();
    let host = url::Url::parse(origin).ok().and_then(|url| url.host_str().map(str::to_string));
    let Some(host) = host.filter(|_| origin_ok(origin)) else {
        return Err(PasskeyError::Refused("this address is not one the server trusts"));
    };
    if !spend(core, data["challenge"].as_str().unwrap_or_default(), purpose, user).await? {
        return Err(PasskeyError::Refused("that took too long; try again"));
    }
    Ok((raw, host))
}

/// `authenticatorData`: made for this relying party, with a person there. Returns its flags and counter.
fn checked_authenticator(data: &[u8], rp_id: &str) -> Result<(u8, u32), PasskeyError> {
    if data.len() < 37 || data[..32] != Sha256::digest(rp_id.as_bytes())[..] {
        return Err(PasskeyError::Refused("the passkey answered for another site"));
    }
    let flags = data[32];
    if flags & USER_PRESENT == 0 {
        return Err(PasskeyError::Refused("nobody was at the authenticator"));
    }
    Ok((flags, u32::from_be_bytes([data[33], data[34], data[35], data[36]])))
}

/// Whether `signature` over `message` is right for the SubjectPublicKeyInfo `key`; `false` for a key we cannot read.
fn signed(alg: i64, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    use p256::ecdsa::signature::Verifier;
    match alg {
        ES256 => p256::ecdsa::VerifyingKey::from_public_key_der(key).is_ok_and(|key| {
            p256::ecdsa::Signature::from_der(signature).is_ok_and(|signature| key.verify(message, &signature).is_ok())
        }),
        RS256 => rsa::RsaPublicKey::from_public_key_der(key).is_ok_and(|key| {
            let key = rsa::pkcs1v15::VerifyingKey::<rsa::sha2::Sha256>::new(key);
            rsa::pkcs1v15::Signature::try_from(signature).is_ok_and(|signature| key.verify(message, &signature).is_ok())
        }),
        _ => false,
    }
}

fn readable_key(alg: i64, key: &[u8]) -> bool {
    match alg {
        ES256 => p256::ecdsa::VerifyingKey::from_public_key_der(key).is_ok(),
        RS256 => rsa::RsaPublicKey::from_public_key_der(key).is_ok(),
        _ => false,
    }
}

/// Keep a new passkey of `user`'s. The credential's id is read from what the authenticator signed over.
pub async fn register(
    core: &Surreal<Client>,
    user: &str,
    label: &str,
    registration: &Registration,
    origin_ok: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Result<(), PasskeyError> {
    let (_, rp_id) = client_data(core, &registration.client_data_json, "webauthn.create", Purpose::Register, Some(user), origin_ok).await?;
    let data = bytes(&registration.authenticator_data)?;
    let (flags, counter) = checked_authenticator(&data, &rp_id)?;
    // After the counter: 16 bytes naming the model, the id's length, the id.
    let id = (flags & HAS_CREDENTIAL != 0)
        .then(|| data.get(53..55))
        .flatten()
        .and_then(|length| data.get(55..55 + usize::from(u16::from_be_bytes([length[0], length[1]]))))
        .filter(|id| !id.is_empty())
        .ok_or(PasskeyError::Refused("the answer carries no passkey"))?;
    let key = bytes(&registration.public_key)?;
    if !readable_key(registration.alg, &key) {
        return Err(PasskeyError::Refused("this kind of passkey is not supported"));
    }
    if count(core, user).await? >= MAX_PASSKEYS {
        return Err(PasskeyError::Refused("remove a passkey before adding another"));
    }
    let label: String = label.chars().filter(|c| !c.is_control()).take(80).collect();
    let label = if label.trim().is_empty() { "Passkey".to_string() } else { label };
    let created: Result<_, surrealdb::Error> = core
        .query(
            "CREATE passkeys SET user = $user, credential_id = $id, public_key = $key, alg = $alg, rp_id = $rp, \
             sign_count = $count, label = $label;",
        )
        .bind(("user", user.to_string()))
        .bind(("id", URL_SAFE_NO_PAD.encode(id)))
        .bind(("key", URL_SAFE_NO_PAD.encode(&key)))
        .bind(("alg", registration.alg))
        .bind(("rp", rp_id))
        .bind(("count", i64::from(counter)))
        .bind(("label", label))
        .await?
        .check();
    // The unique index: this authenticator is already registered, to this person or another.
    created.map_err(|_| PasskeyError::Refused("this passkey is already set up"))?;
    Ok(())
}

/// Check a signed answer and return whose passkey it is. `user` limits it to that person's (and `purpose` must be
/// [`Purpose::Assert`]); with `None` the passkey says who, and they must have been verified (PIN or biometrics).
pub async fn verify(
    core: &Surreal<Client>,
    user: Option<&str>,
    assertion: &Assertion,
    origin_ok: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Result<String, PasskeyError> {
    let purpose = if user.is_some() { Purpose::Assert } else { Purpose::SignIn };
    let (client, host) = client_data(core, &assertion.client_data_json, "webauthn.get", purpose, user, origin_ok).await?;
    let found: Vec<Value> = core
        .query("SELECT user, public_key, alg, rp_id, sign_count FROM passkeys WHERE credential_id = $id LIMIT 1;")
        .bind(("id", assertion.credential_id.clone()))
        .await?
        .check()?
        .take(0)?;
    let unknown = PasskeyError::Refused("that passkey is not set up here");
    let Some(row) = found.first() else { return Err(unknown) };
    let owner = row["user"].as_str().unwrap_or_default().to_string();
    if user.is_some_and(|user| user != owner) || row["rp_id"].as_str() != Some(host.as_str()) {
        return Err(unknown);
    }
    let data = bytes(&assertion.authenticator_data)?;
    let (flags, counter) = checked_authenticator(&data, &host)?;
    if user.is_none() && flags & USER_VERIFIED == 0 {
        return Err(PasskeyError::Refused("the authenticator did not check who you are"));
    }
    let mut message = data;
    message.extend_from_slice(&Sha256::digest(&client));
    let key = bytes(row["public_key"].as_str().unwrap_or_default())?;
    if !signed(row["alg"].as_i64().unwrap_or(0), &key, &message, &bytes(&assertion.signature)?) {
        return Err(PasskeyError::Refused("the passkey's signature is not right"));
    }
    // An authenticator that counts must count up: the same or a lower number means a copy of it is in use.
    let last = row["sign_count"].as_i64().unwrap_or(0);
    if (counter != 0 || last != 0) && i64::from(counter) <= last {
        return Err(PasskeyError::Refused("that passkey may have been copied"));
    }
    core.query("UPDATE passkeys SET sign_count = $count, last_used_at = time::now() WHERE credential_id = $id;")
        .bind(("count", i64::from(counter)))
        .bind(("id", assertion.credential_id.clone()))
        .await?
        .check()?;
    Ok(owner)
}

pub async fn list(core: &Surreal<Client>, user: &str) -> Result<Vec<Passkey>, PasskeyError> {
    let rows: Vec<Value> = core
        .query(
            "SELECT credential_id, label, time::unix(created_at) AS created_at, \
             IF last_used_at != NONE THEN time::unix(last_used_at) END AS last_used_at \
             FROM passkeys WHERE user = $user ORDER BY created_at;",
        )
        .bind(("user", user.to_string()))
        .await?
        .check()?
        .take(0)?;
    Ok(rows
        .iter()
        .map(|row| Passkey {
            id: row["credential_id"].as_str().unwrap_or_default().to_string(),
            label: row["label"].as_str().unwrap_or_default().to_string(),
            created_at: row["created_at"].as_i64().unwrap_or(0),
            last_used_at: row["last_used_at"].as_i64(),
        })
        .collect())
}

pub async fn count(core: &Surreal<Client>, user: &str) -> Result<usize, PasskeyError> {
    Ok(list(core, user).await?.len())
}

/// `false` when the person has no passkey with that id.
pub async fn remove(core: &Surreal<Client>, user: &str, id: &str) -> Result<bool, PasskeyError> {
    let gone: Vec<Value> = core
        .query("SELECT VALUE credential_id FROM (DELETE passkeys WHERE user = $user AND credential_id = $id RETURN BEFORE);")
        .bind(("user", user.to_string()))
        .bind(("id", id.to_string()))
        .await?
        .check()?
        .take(0)?;
    Ok(!gone.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::pkcs8::EncodePublicKey;

    fn authenticator(rp_id: &str, flags: u8) -> Vec<u8> {
        let mut data = Sha256::digest(rp_id.as_bytes()).to_vec();
        data.push(flags);
        data.extend_from_slice(&7u32.to_be_bytes());
        data
    }

    #[test]
    fn a_signature_is_right_only_for_its_key_and_message() {
        let key = p256::ecdsa::SigningKey::from_bytes(&[7u8; 32].into()).expect("key");
        let other = p256::ecdsa::SigningKey::from_bytes(&[9u8; 32].into()).expect("key");
        let spki = |key: &p256::ecdsa::SigningKey| key.verifying_key().to_public_key_der().expect("der").into_vec();
        let signature: p256::ecdsa::Signature = key.sign(b"message");
        let signature = signature.to_der();
        assert!(signed(ES256, &spki(&key), b"message", signature.as_bytes()));
        assert!(!signed(ES256, &spki(&key), b"massage", signature.as_bytes()));
        assert!(!signed(ES256, &spki(&other), b"message", signature.as_bytes()));
        assert!(!signed(RS256, &spki(&key), b"message", signature.as_bytes()), "not an RSA key");
        assert!(!signed(0, &spki(&key), b"message", signature.as_bytes()), "unknown algorithm");
    }

    #[test]
    fn the_authenticator_must_answer_for_this_site_with_someone_there() {
        assert_eq!(checked_authenticator(&authenticator("example.com", USER_PRESENT), "example.com").expect("ok"), (USER_PRESENT, 7));
        assert!(checked_authenticator(&authenticator("evil.com", USER_PRESENT), "example.com").is_err());
        assert!(checked_authenticator(&authenticator("example.com", USER_VERIFIED), "example.com").is_err(), "not present");
        assert!(checked_authenticator(b"short", "example.com").is_err());
    }
}
