//! The sign-in challenge store against a real SurrealDB (see `host_db_audit.rs` for how to run).

use aether_orm::{
    create_challenge, fail_attempt, find_challenge, hash_token, take_challenge, Attempt, NewChallenge,
};
use surrealdb::{Surreal, engine::any::Any as Client, opt::auth::Root, types::RecordId};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NAMESPACE: &str = "aether_challenge_test";

/// A migrated core database with one user, or `None` when `AETHER_TEST_DB` is not set.
async fn fresh_core() -> Result<Option<Surreal<Client>>, Box<dyn std::error::Error>> {
    let Ok(address) = std::env::var("AETHER_TEST_DB") else {
        eprintln!("AETHER_TEST_DB is not set; skipping");
        return Ok(None);
    };
    let db = Surreal::<Client>::init();
    db.connect(format!("ws://{address}")).await?;
    db.signin(Root { username: "root".into(), password: "root".into() }).await?;
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.subsec_nanos();
    let name = format!("core_{unique}");
    aether_orm::migrate_core(&db, NAMESPACE, &name).await?;
    db.use_ns(NAMESPACE).use_db(&name).await?;
    db.query("CREATE users:ann SET username = 'ann', is_active = true;").await?.check()?;
    Ok(Some(db))
}

fn ann() -> RecordId {
    RecordId::new("users", "ann")
}

fn new_challenge(need: &str) -> NewChallenge<'_> {
    NewChallenge { user: ann(), org_database_id: Some("org_acme".into()), provider: "local", need }
}

async fn count(db: &Surreal<Client>) -> Result<usize, Box<dyn std::error::Error>> {
    let ids: Vec<RecordId> = db.query("SELECT VALUE id FROM sign_in_challenges;").await?.check()?.take(0)?;
    Ok(ids.len())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_challenge_is_found_by_its_token_and_stored_only_as_a_hash() -> TestResult {
    let Some(db) = fresh_core().await? else { return Ok(()) };
    let raw = create_challenge(&db, new_challenge("enroll")).await?;

    let stored: Vec<String> =
        db.query("SELECT VALUE token_hash FROM sign_in_challenges;").await?.check()?.take(0)?;
    assert_eq!(stored, vec![hash_token(&raw)]);
    assert_ne!(stored[0], raw);

    let found = find_challenge(&db, &raw).await?.ok_or("challenge not found")?;
    assert_eq!(found.user, ann());
    assert_eq!(found.need, "enroll");
    assert_eq!(found.provider, "local");
    assert_eq!(found.org_database_id.as_deref(), Some("org_acme"));
    assert_eq!(found.attempts, 0);
    assert!(find_challenge(&db, "not-a-token").await?.is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_expired_challenge_is_not_found() -> TestResult {
    let Some(db) = fresh_core().await? else { return Ok(()) };
    db.query(
        "CREATE sign_in_challenges SET token_hash = $hash, user = users:ann, provider = 'local', \
         need = 'code', expires_at = time::now() - 1s;",
    )
    .bind(("hash", hash_token("old")))
    .await?
    .check()?;
    assert!(find_challenge(&db, "old").await?.is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn five_wrong_codes_delete_the_challenge() -> TestResult {
    let Some(db) = fresh_core().await? else { return Ok(()) };
    let raw = create_challenge(&db, new_challenge("code")).await?;
    let id = find_challenge(&db, &raw).await?.ok_or("challenge not found")?.id;

    for number in 1..=5 {
        assert_eq!(fail_attempt(&db, &id).await?, Attempt::Allowed(number));
    }
    assert_eq!(fail_attempt(&db, &id).await?, Attempt::Exhausted);
    assert!(find_challenge(&db, &raw).await?.is_none());
    // A late wrong code on the deleted challenge must not bring it back.
    assert_eq!(fail_attempt(&db, &id).await?, Attempt::Gone);
    assert_eq!(count(&db).await?, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn a_challenge_is_taken_once() -> TestResult {
    let Some(db) = fresh_core().await? else { return Ok(()) };
    let raw = create_challenge(&db, new_challenge("code")).await?;
    let id = find_challenge(&db, &raw).await?.ok_or("challenge not found")?.id;

    let (a, b) = tokio::join!(take_challenge(&db, &id), take_challenge(&db, &id));
    assert_eq!([a?, b?].iter().filter(|taken| **taken).count(), 1);
    assert!(find_challenge(&db, &raw).await?.is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn making_a_challenge_sweeps_expired_ones() -> TestResult {
    let Some(db) = fresh_core().await? else { return Ok(()) };
    db.query(
        "CREATE sign_in_challenges SET token_hash = 'stale', user = users:ann, provider = 'local', \
         need = 'code', expires_at = time::now() - 1s;",
    )
    .await?
    .check()?;
    let raw = create_challenge(&db, new_challenge("code")).await?;

    let stored: Vec<String> =
        db.query("SELECT VALUE token_hash FROM sign_in_challenges;").await?.check()?.take(0)?;
    assert_eq!(stored, vec![hash_token(&raw)]);
    Ok(())
}

#[tokio::test]
#[ignore = "needs AETHER_TEST_DB"]
async fn an_expired_challenge_cannot_be_taken() -> TestResult {
    let Some(db) = fresh_core().await? else { return Ok(()) };
    let raw = create_challenge(&db, new_challenge("code")).await?;
    let id = find_challenge(&db, &raw).await?.ok_or("challenge not found")?.id;
    db.query("UPDATE $id SET expires_at = time::now() - 1s;").bind(("id", id.clone())).await?.check()?;
    assert!(!take_challenge(&db, &id).await?);
    Ok(())
}
