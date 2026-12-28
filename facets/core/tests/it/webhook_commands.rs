//! `webhooks::*` and a token's address allow-list against the real migrations, on the database
//! engine's in-memory store (no server needed).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use aether_core::access::api_token::{self, NewToken, Scopes, TokenError};
use aether_core::access::audit::{Actor, AuditContext};
use aether_core::kernel::{CallInfo, DbScope, HostServices, PluginHostContext, kernel_command};
use aether_core::notifications::NotificationHub;
use serde_json::{Value, json};
use surrealdb::{Surreal, engine::any::Any as Client};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NAMESPACE: &str = "aether_webhook_test";

/// The in-memory engine runs on the caller's stack, which is deeper than a test thread's 2 MiB.
fn on_a_deep_stack<F: Future<Output = TestResult> + 'static>(test: fn() -> F) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
            runtime.block_on(test()).expect("test");
        })
        .expect("thread")
        .join()
        .expect("passes");
}

async fn memory() -> Result<Surreal<Client>, surrealdb::Error> {
    let db = Surreal::<Client>::init();
    db.connect("mem://").await?;
    Ok(db)
}

fn plugin(db: &Surreal<Client>, name: &str) -> Result<PluginHostContext, Box<dyn std::error::Error>> {
    let mut ctx = PluginHostContext::new(
        name,
        HashSet::from(["webhooks::manage".to_string()]),
        HashMap::new(),
        Arc::new(db.clone()),
        DbScope::new(NAMESPACE, "org_hooks"),
        NotificationHub::default(),
        CallInfo::new(
            AuditContext {
                actor: Actor::User("users:ann".into()),
                request_id: "req-1".into(),
                ip: None,
                user_agent: None,
            },
            "connect",
        ),
    )
    .with_webhook_events(HashMap::from([("lead_won".to_string(), vec!["id".to_string()])]));
    ctx.services = Some(HostServices {
        cache: aether_core::cache::Cache::from_config(&aether_core::cache::CacheConfig::default())?,
        media: Arc::new(aether_storage::ObjectStoreBackend::new(object_store::memory::InMemory::new())),
        scheduler: None,
        files_root: None,
        package: None,
        bridges: None,
        core: None,
        public_base: String::new(),
        databases: None,
        overlays: None,
        secrets: Some(aether_core::secrets::SecretBox::from_key_text("a long random test key 123456")?),
    });
    Ok(ctx)
}

#[test]
fn a_plugin_manages_only_the_webhooks_it_made() {
    on_a_deep_stack(manages_own_webhooks);
}

async fn manages_own_webhooks() -> TestResult {
    let db = memory().await?;
    aether_orm::migrate_org(&db, NAMESPACE, "org_hooks").await?;
    db.use_ns(NAMESPACE).use_db("org_hooks").await?;
    let crm = plugin(&db, "crm")?;
    let shop = plugin(&db, "shop")?;

    let wanted = json!({ "name": "sales", "url": "https://example.com/hook", "events": ["lead_won"] });
    let made = kernel_command(&crm, "webhooks::subscribe", wanted).await?;
    let id = made["id"].as_str().ok_or("no id")?.to_string();
    assert!(made["secret"].as_str().is_some_and(|s| s.starts_with("whsec_")));

    let plain_http = json!({ "name": "x", "url": "http://example.com/hook", "events": ["lead_won"] });
    assert!(kernel_command(&crm, "webhooks::subscribe", plain_http).await.is_err());

    let listed = kernel_command(&crm, "webhooks::list", json!({})).await?;
    assert_eq!(listed["subscriptions"].as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(listed["subscriptions"][0]["events"], json!(["crm.lead_won"]));
    assert!(listed["subscriptions"][0].get("secret").is_none());

    let retry = aether_core::webhooks::Retry { attempts: 1, backoff_secs: 1 };
    aether_core::webhooks::queue_delivery(&db, &id, "crm.lead_won", &Default::default(), None, retry, None).await?;
    let log = kernel_command(&crm, "webhooks::deliveries", json!({ "id": id })).await?;
    assert_eq!(log["deliveries"].as_array().map(Vec::len), Some(1), "{log}");

    // Another plugin with the same capability sees and removes none of it.
    let theirs = kernel_command(&shop, "webhooks::list", json!({})).await?;
    assert_eq!(theirs["subscriptions"], json!([]));
    assert!(kernel_command(&shop, "webhooks::deliveries", json!({ "id": id })).await.is_err());
    let refused = kernel_command(&shop, "webhooks::unsubscribe", json!({ "id": id })).await?;
    assert_eq!(refused["removed"], Value::Bool(false));

    let removed = kernel_command(&crm, "webhooks::unsubscribe", json!({ "id": id })).await?;
    assert_eq!(removed["removed"], Value::Bool(true));
    let left = kernel_command(&crm, "webhooks::list", json!({})).await?;
    assert_eq!(left["subscriptions"], json!([]));
    Ok(())
}

#[test]
fn a_tokens_allow_list_is_checked_stored_and_found() {
    on_a_deep_stack(stores_an_allow_list);
}

async fn stores_an_allow_list() -> TestResult {
    let db = memory().await?;
    aether_orm::migrate_core(&db, NAMESPACE, "core").await?;
    db.use_ns(NAMESPACE).use_db("core").await?;
    db.query("CREATE users:ann SET username = 'ann', is_active = true;").await?.check()?;
    let scopes = Scopes { plugins: vec!["crm".into()], ..Scopes::default() };
    let token = |ips: &'static [String]| NewToken {
        user: "users:ann",
        org_db: "org_acme",
        name: "sync",
        scopes: &scopes,
        allowed_ips: ips,
        expires_days: None,
    };

    let bad: &'static [String] = Vec::leak(vec!["office".to_string()]);
    assert!(matches!(api_token::create(&db, token(bad)).await, Err(TokenError::Invalid(_))));

    let ips: &'static [String] = Vec::leak(vec!["203.0.113.0/24".to_string()]);
    let (_, raw) = api_token::create(&db, token(ips)).await?;
    let found = api_token::lookup(&db, &raw).await?.ok_or("not found")?;
    assert_eq!(found.allowed_ips, ips);
    let listed = api_token::list(&db, "users:ann", "org_acme").await?;
    assert_eq!(listed[0].allowed_ips, json!(["203.0.113.0/24"]));
    Ok(())
}
