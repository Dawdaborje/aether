//! Credentials for the native Nexus client (`nexus/docs/design/security.md` section 5). Pure logic, no database:
//! the router stores these values and calls these functions, so the rules below can be tested alone.
//!
//! * Access token `aen_…` (10 minutes) and refresh token `aer_…` are separate from `aet_` API tokens. Each kind is
//!   refused where the other is expected (NXS-SEC-05).
//! * Login is authorization code + PKCE S256. A code lives 60 seconds and works once (NXS-SEC-06).
//! * A refresh token rotates on every use. Using an old one after the grace window means a copy exists somewhere, so
//!   the whole family is revoked (NXS-SEC-07).
//! * A refresh request proves possession of the device key by signing a server nonce (NXS-SEC-39).

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const ACCESS_PREFIX: &str = "aen_";
pub const REFRESH_PREFIX: &str = "aer_";
pub const CODE_PREFIX: &str = "aec_";
/// Access tokens live at most this long (NXS-SEC-08 allows 15 minutes).
pub const ACCESS_TTL: u64 = 10 * 60;
pub const CODE_TTL: u64 = 60;
/// A lost refresh response is survivable: the old token still works this long after rotation.
pub const GRACE: u64 = 30;
/// Server settings in the design; these are the defaults.
pub const IDLE_TTL: u64 = 30 * 24 * 3600;
pub const ABSOLUTE_TTL: u64 = 90 * 24 * 3600;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuthError {
    #[error("the code has expired or was already used")]
    CodeUnusable,
    #[error("the redirect address does not match the one the login started with")]
    RedirectMismatch,
    #[error("the code verifier does not match")]
    PkceMismatch,
    #[error("the code verifier is not 43 to 128 URL-safe characters")]
    BadVerifier,
    #[error("the refresh token is not valid")]
    InvalidRefresh,
    #[error("the session has expired")]
    Expired,
    #[error("the session was revoked")]
    Revoked,
    #[error("a refresh token was used twice: the session is revoked")]
    ReuseDetected,
    #[error("the device proof is not valid")]
    BadProof,
    #[error("the device key is not a usable ed25519 public key")]
    BadDeviceKey,
}

fn random_hex() -> String {
    let mut bytes = [0u8; 32];
    rand::RngExt::fill(&mut rand::rng(), &mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A short random identifier such as `req_9f2c…` (request ids, the server id): not a secret.
pub fn random_id(prefix: &str) -> String {
    format!("{prefix}{}", &random_hex()[..32])
}

/// `aen_` plus 256 random bits.
pub fn generate_access() -> String {
    format!("{ACCESS_PREFIX}{}", random_hex())
}
pub fn generate_refresh() -> String {
    format!("{REFRESH_PREFIX}{}", random_hex())
}
pub fn generate_code() -> String {
    format!("{CODE_PREFIX}{}", random_hex())
}

/// Only this is stored (NXS-SEC-09).
pub use super::api_token::hash;

/// The Nexus access token a request carries. Cookies and `aet_` tokens are not looked at (NXS-SEC-05).
pub fn bearer(headers: &axum::http::HeaderMap) -> Option<&str> {
    let value = headers.get(axum::http::header::AUTHORIZATION)?.to_str().ok()?;
    let raw = value.strip_prefix("Bearer ").or_else(|| value.strip_prefix("bearer "))?.trim();
    (raw.starts_with(ACCESS_PREFIX) && raw.len() > ACCESS_PREFIX.len()).then_some(raw)
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Does `verifier` produce `challenge` under S256? (RFC 7636: 43 to 128 characters of `A-Za-z0-9-._~`.)
pub fn verify_pkce(verifier: &str, challenge: &str) -> Result<(), AuthError> {
    let ok_char = |c: char| c.is_ascii_alphanumeric() || "-._~".contains(c);
    if !(43..=128).contains(&verifier.len()) || !verifier.chars().all(ok_char) {
        return Err(AuthError::BadVerifier);
    }
    let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    if same(expected.as_bytes(), challenge.as_bytes()) { Ok(()) } else { Err(AuthError::PkceMismatch) }
}

/// A stored authorization code (by hash), bound to the PKCE challenge and redirect address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeGrant {
    pub challenge: String,
    pub redirect_uri: String,
    pub issued_at: u64,
    pub used: bool,
}

impl CodeGrant {
    /// Spend the code. It is marked used **before** it is checked, so guessing a verifier burns the code.
    /// The caller must make the "mark used" step atomic in the database (`UPDATE ... WHERE used = false`).
    pub fn redeem(&mut self, verifier: &str, redirect_uri: &str, now: u64) -> Result<(), AuthError> {
        let spent = std::mem::replace(&mut self.used, true);
        if spent || now.saturating_sub(self.issued_at) > CODE_TTL {
            return Err(AuthError::CodeUnusable);
        }
        if redirect_uri != self.redirect_uri {
            return Err(AuthError::RedirectMismatch);
        }
        verify_pkce(verifier, &self.challenge)
    }
}

/// One device registration's refresh tokens (a "family"). Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    pub created_at: u64,
    pub last_used_at: u64,
    pub current: String,
    pub previous: Option<(String, u64)>,
    pub revoked: bool,
}

impl Family {
    pub fn new(refresh_hash: String, now: u64) -> Self {
        Self { created_at: now, last_used_at: now, current: refresh_hash, previous: None, revoked: false }
    }

    /// Use a refresh token (by hash) and replace it with `next` (the hash of the new token).
    /// `ReuseDetected` also revokes the family; the caller must store that and write the audit row.
    pub fn rotate(&mut self, presented: &str, next: String, now: u64) -> Result<(), AuthError> {
        if self.revoked {
            return Err(AuthError::Revoked);
        }
        let known = same(presented.as_bytes(), self.current.as_bytes());
        let old = self.previous.as_ref().filter(|(h, _)| same(presented.as_bytes(), h.as_bytes()));
        if !known && old.is_none() {
            return Err(AuthError::InvalidRefresh);
        }
        if now.saturating_sub(self.last_used_at) > IDLE_TTL || now.saturating_sub(self.created_at) > ABSOLUTE_TTL {
            return Err(AuthError::Expired);
        }
        if let Some((_, rotated_at)) = old {
            if now.saturating_sub(*rotated_at) > GRACE {
                self.revoked = true;
                return Err(AuthError::ReuseDetected);
            }
            // Lost response: the client retries with the old token. Replace the current one, keep the old as is.
            self.current = next;
            self.last_used_at = now;
            return Ok(());
        }
        self.previous = Some((std::mem::replace(&mut self.current, next), now));
        self.last_used_at = now;
        Ok(())
    }
}

/// A refresh proof is valid for this long either side of the server's clock.
pub const PROOF_SKEW: u64 = 60;

/// The 32 bytes of a device public key (standard base64), refusing keys of small order, which can be forged against.
pub fn device_key(base64: &str) -> Result<[u8; 32], AuthError> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(base64).map_err(|_| AuthError::BadDeviceKey)?;
    let key = <[u8; 32]>::try_from(bytes).map_err(|_| AuthError::BadDeviceKey)?;
    match VerifyingKey::from_bytes(&key) {
        Ok(k) if !k.is_weak() => Ok(key),
        _ => Err(AuthError::BadDeviceKey),
    }
}

/// Check the device's signature over `message` (ed25519 public key, 32 bytes; signature, 64 bytes).
pub fn verify_proof(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), AuthError> {
    let key = <[u8; 32]>::try_from(public_key).ok().and_then(|k| VerifyingKey::from_bytes(&k).ok());
    let sig = Signature::from_slice(signature).ok();
    match (key, sig) {
        (Some(key), Some(sig)) => key.verify_strict(message, &sig).map_err(|_| AuthError::BadProof),
        _ => Err(AuthError::BadProof),
    }
}

/// What a device signs to refresh: the hash of the refresh token it presents and the time. Binding the token
/// means a signature cannot be reused for another token; the time means a captured request cannot be replayed later.
pub fn refresh_proof_message(refresh_hash: &str, timestamp: u64) -> Vec<u8> {
    format!("nexus-refresh:{refresh_hash}:{timestamp}").into_bytes()
}

/// Verify a refresh request's proof of possession (NXS-SEC-39).
pub fn verify_refresh_proof(public_key: &[u8], refresh_hash: &str, timestamp: u64, signature: &[u8], now: u64) -> Result<(), AuthError> {
    if now.abs_diff(timestamp) > PROOF_SKEW {
        return Err(AuthError::BadProof);
    }
    verify_proof(public_key, &refresh_proof_message(refresh_hash, timestamp), signature)
}

/// Where a login may send the code: a loopback address the app listens on (`http://127.0.0.1:<port>/cb`, RFC 8252)
/// or the app's own scheme. Anything else would let a code reach another party.
// shortcut: no https app links yet; add an organization allow-list of hosts when the mobile app needs universal links.
pub fn valid_redirect(uri: &str) -> bool {
    let Ok(url) = url::Url::parse(uri) else { return false };
    if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.scheme() {
        "http" => {
            let loopback = matches!(url.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback())
                || matches!(url.host(), Some(url::Host::Ipv6(ip)) if ip.is_loopback());
            loopback && url.port().is_some() && url.path() == "/cb" && url.query().is_none()
        }
        "myaether" => url.host_str() == Some("callback") && url.query().is_none(),
        _ => false,
    }
}

/// The address the browser is sent back to: `redirect_uri` with `code` (and `state`, when the app sent one) added.
/// Returns `None` for a redirect that [`valid_redirect`] refuses.
pub fn redirect_with_code(redirect_uri: &str, code: &str, state: Option<&str>) -> Option<String> {
    if !valid_redirect(redirect_uri) {
        return None;
    }
    let mut url = url::Url::parse(redirect_uri).ok()?;
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("code", code);
        if let Some(state) = state {
            query.append_pair("state", state);
        }
    }
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue, header::AUTHORIZATION};
    use ed25519_dalek::{Signer, SigningKey};

    fn challenge_for(verifier: &str) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    }
    const V: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"; // RFC 7636 appendix B

    fn grant() -> CodeGrant {
        CodeGrant { challenge: challenge_for(V), redirect_uri: "http://127.0.0.1:4000/cb".into(), issued_at: 1000, used: false }
    }

    #[test]
    fn tokens_have_distinct_prefixes_and_are_never_cross_accepted() {
        let (a, r) = (generate_access(), generate_refresh());
        assert!(a.starts_with("aen_") && a.len() == 4 + 64 && r.starts_with("aer_") && r.len() == 4 + 64);
        assert_ne!(generate_access(), a);
        assert_ne!(hash(&a), a);
        let with = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(AUTHORIZATION, HeaderValue::from_str(v).unwrap());
            h
        };
        assert_eq!(bearer(&with(&format!("Bearer {a}"))), Some(a.as_str()));
        assert_eq!(bearer(&with("Bearer aet_abc123")), None, "an API token is not a Nexus token");
        assert_eq!(bearer(&with(&format!("Bearer {r}"))), None, "a refresh token is not an access token");
        assert_eq!(super::super::api_token::bearer(&with(&format!("Bearer {a}"))), None, "and the reverse");
        let mut cookie_only = HeaderMap::new();
        cookie_only.insert("cookie", HeaderValue::from_static("aether_session=abc"));
        assert_eq!(bearer(&cookie_only), None, "cookies are ignored");
    }

    #[test]
    fn pkce_matches_the_rfc_vector_and_rejects_the_rest() {
        assert_eq!(challenge_for(V), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(verify_pkce(V, &challenge_for(V)), Ok(()));
        assert_eq!(verify_pkce(&"a".repeat(43), &challenge_for(V)), Err(AuthError::PkceMismatch));
        assert_eq!(verify_pkce("short", &challenge_for("short")), Err(AuthError::BadVerifier));
        assert_eq!(verify_pkce(&"a".repeat(129), "x"), Err(AuthError::BadVerifier));
        assert_eq!(verify_pkce(&format!("{}!", "a".repeat(43)), "x"), Err(AuthError::BadVerifier));
    }

    #[test]
    fn a_code_works_once_within_a_minute_for_the_same_redirect() {
        let uri = "http://127.0.0.1:4000/cb";
        let mut g = grant();
        assert_eq!(g.redeem(V, uri, 1060), Ok(()));
        assert_eq!(g.redeem(V, uri, 1061), Err(AuthError::CodeUnusable), "second use");

        let mut late = grant();
        assert_eq!(late.redeem(V, uri, 1061), Err(AuthError::CodeUnusable), "61 seconds");

        let mut other = grant();
        assert_eq!(other.redeem(V, "http://evil.example/cb", 1001), Err(AuthError::RedirectMismatch));
        assert_eq!(other.redeem(V, uri, 1002), Err(AuthError::CodeUnusable), "a failed try burns the code");

        let mut guess = grant();
        assert_eq!(guess.redeem(&"a".repeat(43), uri, 1001), Err(AuthError::PkceMismatch));
        assert!(guess.used);
    }

    #[test]
    fn refresh_rotates_and_the_old_token_stops_working_after_the_grace_window() {
        let mut f = Family::new("h0".into(), 0);
        assert_eq!(f.rotate("h0", "h1".into(), 100), Ok(()));
        assert_eq!(f.rotate("h1", "h2".into(), 200), Ok(()));
        assert_eq!(f.rotate("nope", "x".into(), 201), Err(AuthError::InvalidRefresh));
        assert!(!f.revoked, "an unknown token does not revoke the family");
        assert_eq!(f.rotate("h1", "h3".into(), 200 + GRACE + 1), Err(AuthError::ReuseDetected));
        assert!(f.revoked);
        assert_eq!(f.rotate("h2", "h4".into(), 300), Err(AuthError::Revoked), "the stolen and the real copy both fail");
    }

    #[test]
    fn a_lost_response_can_be_retried_inside_the_grace_window() {
        let mut f = Family::new("h0".into(), 0);
        f.rotate("h0", "h1".into(), 100).unwrap();
        assert_eq!(f.rotate("h0", "h2".into(), 100 + GRACE), Ok(()), "client never saw h1");
        assert_eq!(f.rotate("h2", "h3".into(), 150), Ok(()));
        assert!(!f.revoked);
    }

    #[test]
    fn sessions_expire_when_idle_or_at_the_absolute_limit() {
        let mut idle = Family::new("h0".into(), 0);
        assert_eq!(idle.rotate("h0", "h1".into(), IDLE_TTL + 1), Err(AuthError::Expired));

        let mut f = Family::new("h0".into(), 0);
        let mut t = 0;
        let mut cur = "h0".to_string();
        for i in 1..=3 {
            t += IDLE_TTL - 1;
            let next = format!("h{i}");
            assert_eq!(f.rotate(&cur, next.clone(), t), Ok(()), "active use keeps it alive");
            cur = next;
        }
        assert_eq!(f.rotate(&cur, "last".into(), ABSOLUTE_TTL + 1), Err(AuthError::Expired), "but not past 90 days");
    }

    #[test]
    fn device_proof_needs_the_device_key() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let public = key.verifying_key().to_bytes();
        let sig = key.sign(b"msg-1").to_bytes();
        assert_eq!(verify_proof(&public, b"msg-1", &sig), Ok(()));
        assert_eq!(verify_proof(&public, b"msg-2", &sig), Err(AuthError::BadProof), "another message");
        let thief = SigningKey::from_bytes(&[9u8; 32]).sign(b"msg-1").to_bytes();
        assert_eq!(verify_proof(&public, b"msg-1", &thief), Err(AuthError::BadProof));
        assert_eq!(verify_proof(&public[..5], b"n", &sig), Err(AuthError::BadProof));
        assert_eq!(verify_proof(&public, b"n", &sig[..5]), Err(AuthError::BadProof));
    }

    #[test]
    fn a_refresh_proof_is_bound_to_its_token_and_its_moment() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let public = key.verifying_key().to_bytes();
        let sign = |hash: &str, at: u64| key.sign(&refresh_proof_message(hash, at)).to_bytes();
        let sig = sign("h1", 1000);
        assert_eq!(verify_refresh_proof(&public, "h1", 1000, &sig, 1000 + PROOF_SKEW), Ok(()));
        assert_eq!(verify_refresh_proof(&public, "h2", 1000, &sig, 1000), Err(AuthError::BadProof), "another token");
        assert_eq!(verify_refresh_proof(&public, "h1", 1001, &sig, 1001), Err(AuthError::BadProof), "another time");
        assert_eq!(verify_refresh_proof(&public, "h1", 1000, &sig, 1000 + PROOF_SKEW + 1), Err(AuthError::BadProof), "replayed later");
        assert_eq!(verify_refresh_proof(&public, "h1", 1000, &sig, 1000 - PROOF_SKEW - 1), Err(AuthError::BadProof), "from the future");
    }

    #[test]
    fn only_real_device_keys_are_accepted() {
        let good = base64::engine::general_purpose::STANDARD.encode(SigningKey::from_bytes(&[7u8; 32]).verifying_key().to_bytes());
        assert!(device_key(&good).is_ok());
        let zeros = base64::engine::general_purpose::STANDARD.encode([0u8; 32]);
        assert_eq!(device_key(&zeros), Err(AuthError::BadDeviceKey), "a small-order key can be forged against");
        assert_eq!(device_key("not base64!"), Err(AuthError::BadDeviceKey));
        assert_eq!(device_key("AAAA"), Err(AuthError::BadDeviceKey), "wrong length");
    }

    #[test]
    fn the_redirect_carries_the_code_and_the_apps_state_and_nothing_else() {
        assert_eq!(
            redirect_with_code("http://127.0.0.1:4000/cb", "aec_1", Some("s t&")).as_deref(),
            Some("http://127.0.0.1:4000/cb?code=aec_1&state=s+t%26"),
            "the state is escaped, so it cannot add parameters"
        );
        assert_eq!(redirect_with_code("myaether://callback", "aec_1", None).as_deref(), Some("myaether://callback?code=aec_1"));
        assert_eq!(redirect_with_code("http://evil.example/cb", "aec_1", None), None);
        assert!(random_id("req_").starts_with("req_") && random_id("req_").len() == 4 + 32);
        assert_ne!(random_id("x"), random_id("x"));
    }

    #[test]
    fn a_code_may_only_go_to_the_app() {
        for ok in ["http://127.0.0.1:4000/cb", "http://[::1]:5000/cb", "myaether://callback"] {
            assert!(valid_redirect(ok), "{ok}");
        }
        for bad in [
            "http://localhost:4000/cb",
            "http://127.0.0.1/cb",
            "http://127.0.0.1:4000/other",
            "http://127.0.0.1:4000/cb?x=1",
            "http://127.0.0.1:4000/cb#f",
            "http://evil.example/cb",
            "http://127.0.0.1.evil.example:4000/cb",
            "http://user@127.0.0.1:4000/cb",
            "https://127.0.0.1:4000/cb",
            "myaether://evil",
            "javascript:alert(1)",
            "",
        ] {
            assert!(!valid_redirect(bad), "{bad}");
        }
    }
}
