//! Nexus sign-in against a real SurrealDB (see `host_db_audit.rs` for how to run): login codes, refresh
//! rotation with proof of possession and reuse detection, access tokens, and revoking a device.

use aether_core::access::nexus_auth::{self as auth, AuthError, GRACE};
use aether_core::access::nexus_store::{self as store, NewDevice, Owner, RefreshProof, StoreError};
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::Value;
use surrealdb::{
    Surreal,
    engine::any::Any as Client,
    opt::auth::Root,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NAMESPACE: &str = "aether_nexus_test";
// RFC 7636 appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const REDIRECT: &str = "http://127.0.0.1:4000/cb";

/// The test device's key, and its public half as the app would send it.
fn key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}
fn public() -> String {
    base64::engine::general_purpose::STANDARD.encode(key().verifying_key().to_bytes())
}

async fn connect() -> Result<Option<Surreal<Client>>, Box<dyn std::error::Error>> {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(None);
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    Ok(Some(db))
}

static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn fresh_core(db: &Surreal<Client>) -> Result<(), Box<dyn std::error::Error>> {
    let _one_at_a_time = SETUP.lock().await;
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.subsec_nanos();
    let name = format!("core_{unique}");
    aether_orm::migrate_core(db, NAMESPACE, &name).await?;
    db.use_ns(NAMESPACE).use_db(&name).await?;
    db.query("CREATE users:ann SET username = 'ann', is_active = true; CREATE users:bob SET username = 'bob', is_active = true;")
        .await?
        .check()?;
    Ok(())
}

fn owner(user: &str) -> Owner {
    Owner { user: user.into(), org_db: "org_acme".into() }
}

fn device(public_key: &str) -> NewDevice<'_> {
    NewDevice { name: "Laptop", platform: "linux", app_version: "1.0.0", public_key }
}

/// Sign in as `user` the way the router will: code, redeem, register, first tokens.
async fn sign_in(db: &Surreal<Client>, user: &str, now: u64) -> Result<store::Tokens, Box<dyn std::error::Error>> {
    let code = store::create_code(db, &owner(user), CHALLENGE, REDIRECT, now).await?;
    let who = store::redeem_code(db, &code, VERIFIER, REDIRECT, now + 5).await?;
    let id = store::register_device(db, &who, device(&public())).await?;
    Ok(store::start_session(db, &id, &who, now + 5).await?)
}

/// Refresh with a proof signed by `signer` at `stamp`.
async fn refresh_as(db: &Surreal<Client>, signer: &SigningKey, raw: &str, stamp: u64, now: u64) -> Result<store::Tokens, StoreError> {
    let sig = signer.sign(&auth::refresh_proof_message(&auth::hash(raw), stamp)).to_bytes();
    store::refresh(db, raw, RefreshProof { timestamp: stamp, signature: &sig }, now).await
}

/// Refresh the way the real device does.
async fn refresh(db: &Surreal<Client>, raw: &str, now: u64) -> Result<store::Tokens, StoreError> {
    refresh_as(db, &key(), raw, now, now).await
}

fn auth_error(e: StoreError) -> AuthError {
    match e {
        StoreError::Auth(a) => a,
        StoreError::Reused(_) => AuthError::ReuseDetected,
        other => panic!("expected an auth error, got {other}"),
    }
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn signing_in_gives_tokens_that_are_found_by_secret_and_stored_only_as_hashes() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let t = sign_in(&db, "users:ann", 1000).await?;
    assert!(t.access.starts_with("aen_") && t.refresh.starts_with("aer_"));

    let session = store::lookup_access(&db, &t.access, 1100).await?.ok_or("not found")?;
    assert_eq!((session.owner, session.device), (owner("users:ann"), t.device.clone()));
    assert!(store::lookup_access(&db, "aen_not-a-real-token", 1100).await?.is_none());
    assert!(store::lookup_access(&db, &t.refresh, 1100).await?.is_none(), "a refresh token is not an access token");
    assert!(store::lookup_access(&db, &t.access, t.access_expires_at + 1).await?.is_none(), "10 minutes");

    for table in ["nexus_access", "nexus_families", "nexus_codes", "nexus_devices"] {
        let mut r = db.query(format!("SELECT * FROM {table};")).await?.check()?;
        let rows: Vec<Value> = r.take(0)?;
        let all = Value::Array(rows).to_string();
        assert!(!all.contains(&t.access) && !all.contains(&t.refresh), "{table} keeps a secret");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_login_code_works_once_and_a_wrong_try_burns_it() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let ann = owner("users:ann");

    let code = store::create_code(&db, &ann, CHALLENGE, REDIRECT, 1000).await?;
    assert_eq!(store::redeem_code(&db, &code, VERIFIER, REDIRECT, 1010).await?, ann);
    let again = store::redeem_code(&db, &code, VERIFIER, REDIRECT, 1011).await.unwrap_err();
    assert_eq!(auth_error(again), AuthError::CodeUnusable);

    let code = store::create_code(&db, &ann, CHALLENGE, REDIRECT, 1000).await?;
    let wrong = store::redeem_code(&db, &code, &"a".repeat(43), REDIRECT, 1001).await.unwrap_err();
    assert_eq!(auth_error(wrong), AuthError::PkceMismatch);
    let burnt = store::redeem_code(&db, &code, VERIFIER, REDIRECT, 1002).await.unwrap_err();
    assert_eq!(auth_error(burnt), AuthError::CodeUnusable);

    let code = store::create_code(&db, &ann, CHALLENGE, REDIRECT, 1000).await?;
    let late = store::redeem_code(&db, &code, VERIFIER, REDIRECT, 1061).await.unwrap_err();
    assert_eq!(auth_error(late), AuthError::CodeUnusable, "after 60 seconds");

    assert!(store::create_code(&db, &ann, "short", REDIRECT, 1000).await.is_err());
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn two_requests_cannot_both_spend_one_code() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let code = store::create_code(&db, &owner("users:ann"), CHALLENGE, REDIRECT, 1000).await?;
    let (a, b) = tokio::join!(
        store::redeem_code(&db, &code, VERIFIER, REDIRECT, 1001),
        store::redeem_code(&db, &code, VERIFIER, REDIRECT, 1001)
    );
    assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn refresh_rotates_and_a_reused_token_revokes_the_whole_device() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let t0 = sign_in(&db, "users:ann", 1000).await?;

    let t1 = refresh(&db, &t0.refresh, 2000).await?;
    assert_ne!(t1.refresh, t0.refresh);
    assert!(store::lookup_access(&db, &t1.access, 2001).await?.is_some());

    let t2 = refresh(&db, &t1.refresh, 2100).await?;
    // A copy of t1 is used after the grace window: the family dies, for the copy and the owner.
    let reuse = refresh(&db, &t1.refresh, 2100 + GRACE + 1).await.unwrap_err();
    assert_eq!(auth_error(reuse), AuthError::ReuseDetected);
    let owner_too = refresh(&db, &t2.refresh, 2200).await.unwrap_err();
    assert_eq!(auth_error(owner_too), AuthError::Revoked);
    assert!(store::lookup_access(&db, &t2.access, 2200).await?.is_none(), "its access tokens went with it");

    let nonsense = refresh(&db, "aer_nothing", 2300).await.unwrap_err();
    assert_eq!(auth_error(nonsense), AuthError::InvalidRefresh);
    let wrong_kind = refresh(&db, &t0.access, 2300).await.unwrap_err();
    assert_eq!(auth_error(wrong_kind), AuthError::InvalidRefresh, "an access token is not a refresh token");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_stolen_refresh_token_is_useless_without_the_device_key() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let t0 = sign_in(&db, "users:ann", 1000).await?;
    let thief = SigningKey::from_bytes(&[9u8; 32]);

    let denied = refresh_as(&db, &thief, &t0.refresh, 2000, 2000).await.unwrap_err();
    assert_eq!(auth_error(denied), AuthError::BadProof);
    let stale = refresh_as(&db, &key(), &t0.refresh, 2000 - auth::PROOF_SKEW - 1, 2000).await.unwrap_err();
    assert_eq!(auth_error(stale), AuthError::BadProof, "a captured request cannot be replayed later");

    // The owner rotates; the thief then tries the old token. With no key they can neither refresh nor cause a revocation.
    let t1 = refresh(&db, &t0.refresh, 2000).await?;
    let late = refresh_as(&db, &thief, &t0.refresh, 3000, 3000).await.unwrap_err();
    assert_eq!(auth_error(late), AuthError::BadProof);
    assert!(refresh(&db, &t1.refresh, 3001).await.is_ok(), "the owner's session is intact");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_lost_refresh_response_can_be_retried_within_the_grace_window() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let t0 = sign_in(&db, "users:ann", 1000).await?;
    refresh(&db, &t0.refresh, 2000).await?; // the response never arrived
    let retry = refresh(&db, &t0.refresh, 2000 + GRACE).await?;
    assert!(refresh(&db, &retry.refresh, 2100).await.is_ok(), "and the session carries on");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn revoking_a_device_ends_it_and_only_its_owner_can() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let ann = sign_in(&db, "users:ann", 1000).await?;
    let bob = sign_in(&db, "users:bob", 1000).await?;

    assert!(!store::revoke_device(&db, &ann.device, &owner("users:bob")).await?, "not someone else's device");
    assert!(store::lookup_access(&db, &ann.access, 1100).await?.is_some());

    assert_eq!(store::list_devices(&db, &owner("users:ann")).await?.len(), 1);
    assert!(store::revoke_device(&db, &ann.device, &owner("users:ann")).await?);
    assert!(!store::revoke_device(&db, &ann.device, &owner("users:ann")).await?, "already revoked");
    assert!(store::lookup_access(&db, &ann.access, 1100).await?.is_none());
    let gone = refresh(&db, &ann.refresh, 1200).await.unwrap_err();
    assert_eq!(auth_error(gone), AuthError::Revoked);
    assert!(store::lookup_access(&db, &bob.access, 1100).await?.is_some(), "bob is untouched");
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn a_deactivated_person_loses_every_device_and_device_registration_is_checked_and_capped() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let t = sign_in(&db, "users:ann", 1000).await?;
    db.query("UPDATE users:ann SET is_active = false;").await?.check()?;
    assert!(store::lookup_access(&db, &t.access, 1100).await?.is_none());
    let denied = refresh(&db, &t.refresh, 1200).await.unwrap_err();
    assert_eq!(auth_error(denied), AuthError::Revoked);

    let bob = owner("users:bob");
    for _ in 0..store::MAX_DEVICES {
        store::register_device(&db, &bob, device(&public())).await?;
    }
    let over = store::register_device(&db, &bob, device(&public())).await;
    assert!(matches!(over, Err(StoreError::Invalid(_))));

    let ann = owner("users:ann");
    for bad in ["not-a-key", &base64::engine::general_purpose::STANDARD.encode([0u8; 32])] {
        let result = store::register_device(&db, &ann, device(bad)).await;
        assert!(matches!(result, Err(StoreError::Invalid(_))), "{bad}: a missing, malformed or small-order key");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs SurrealDB (AETHER_TEST_DB)"]
async fn the_server_id_is_made_once_and_never_changes() -> TestResult {
    let Some(db) = connect().await? else { return Ok(()) };
    fresh_core(&db).await?;
    let first = store::server_id(&db).await?;
    assert!(first.starts_with("srv_") && first.len() == 4 + 32);
    let (a, b) = tokio::join!(store::server_id(&db), store::server_id(&db));
    assert_eq!((a?, b?), (first.clone(), first.clone()), "the app pins this value; it must be stable");
    fresh_core(&db).await?;
    assert_ne!(store::server_id(&db).await?, first, "another database is another server");
    Ok(())
}
