use std::sync::{Arc, Mutex};

use axum::{Form, Json, Router, extract::State, routing::{get, post}};
use jsonwebtoken::{EncodingKey, Header, encode};
use p256::pkcs8::EncodePrivateKey;
use serde_json::{Value, json};

use super::*;

/// What the pretend provider signs next, and the form the last token request sent.
#[derive(Default)]
struct Provider {
    claims: Value,
    sent: Vec<(String, String)>,
}

type Shared = Arc<Mutex<Provider>>;

fn key(seed: u8) -> p256::ecdsa::SigningKey {
    p256::ecdsa::SigningKey::from_bytes(&[seed; 32].into()).expect("key")
}

fn sign(seed: u8, claims: &Value) -> String {
    let pem = p256::SecretKey::from_slice(&[seed; 32]).expect("key").to_pkcs8_pem(Default::default()).expect("pem");
    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some("one".into());
    encode(&header, claims, &EncodingKey::from_ec_pem(pem.as_bytes()).expect("encoding key")).expect("token")
}

/// Serve discovery, keys (of key 7) and a token signed with `signer` over the claims set.
async fn provider(signer: u8) -> (String, Shared) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let issuer = format!("http://127.0.0.1:{}", listener.local_addr().expect("address").port());
    let shared = Shared::default();
    let point = key(7).verifying_key().to_encoded_point(false);
    let part = |bytes: Option<&p256::FieldBytes>| URL_SAFE_NO_PAD.encode(bytes.expect("coordinate"));
    let jwks = json!({ "keys": [{ "kty": "EC", "crv": "P-256", "kid": "one", "x": part(point.x()), "y": part(point.y()) }] });
    let discovery = json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/auth"),
        "token_endpoint": format!("{issuer}/token"),
        "jwks_uri": format!("{issuer}/keys"),
    });
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(move || async move { Json(discovery) }))
        .route("/keys", get(move || async move { Json(jwks) }))
        .route(
            "/token",
            post(move |State(shared): State<Shared>, Form(form): Form<Vec<(String, String)>>| async move {
                let mut provider = shared.lock().expect("lock");
                provider.sent = form;
                Json(json!({ "id_token": sign(signer, &provider.claims) }))
            }),
        )
        .with_state(shared.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (issuer, shared)
}

fn bridge(issuer: &str, flow: &str) -> OidcBridge {
    let config = Config { issuer: issuer.into(), client_id: "app".into(), client_secret: "s3cret".into(), scopes: "email".into(), allowed_address: None };
    OidcBridge::new(config, flow)
}

fn claims(issuer: &str, nonce: &str) -> Value {
    let exp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("time").as_secs() + 300;
    json!({ "iss": issuer, "aud": "app", "sub": "u1", "exp": exp, "nonce": nonce, "email": "ann@x.test", "name": "Ann" })
}

#[tokio::test]
async fn the_authorize_link_carries_pkce_and_a_nonce_and_the_token_is_accepted() {
    let (issuer, shared) = provider(7).await;
    let url = bridge(&issuer, "flow").authorize_url("flow", "https://app/cb").await.expect("url");
    let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["scope"], "openid email");
    assert_eq!(query["code_challenge_method"], "S256");
    assert!(!url.as_str().contains("s3cret"));

    shared.lock().expect("lock").claims = claims(&issuer, &query["nonce"]);
    let who = bridge(&issuer, "flow").exchange_code("code", "https://app/cb").await.expect("identity");
    assert_eq!((who.provider.as_str(), who.provider_user_id.as_str()), (format!("oidc:{issuer}").as_str(), "u1"));
    assert_eq!(who.email.as_deref(), Some("ann@x.test"));
    let sent: std::collections::HashMap<_, _> = shared.lock().expect("lock").sent.clone().into_iter().collect();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(sent["code_verifier"].as_bytes()));
    assert_eq!(challenge, query["code_challenge"], "the verifier answers the challenge");
}

#[tokio::test]
async fn a_token_that_is_not_for_this_sign_in_is_refused() {
    let (issuer, shared) = provider(7).await;
    let nonce = bridge(&issuer, "flow").derived("nonce");
    let mut wrong: Vec<(&str, Value)> = vec![("another sign-in", claims(&issuer, "other"))];
    for (what, field, value) in [("another client", "aud", json!("else")), ("another issuer", "iss", json!("http://else")), ("expired", "exp", json!(1))] {
        let mut changed = claims(&issuer, &nonce);
        changed[field] = value;
        wrong.push((what, changed));
    }
    for (what, claims) in wrong {
        shared.lock().expect("lock").claims = claims;
        assert!(bridge(&issuer, "flow").exchange_code("code", "https://app/cb").await.is_err(), "{what}");
    }
}

#[tokio::test]
async fn a_token_signed_with_another_key_is_refused() {
    let (issuer, shared) = provider(9).await;
    shared.lock().expect("lock").claims = claims(&issuer, &bridge(&issuer, "flow").derived("nonce"));
    assert!(bridge(&issuer, "flow").exchange_code("code", "https://app/cb").await.is_err());
}

#[tokio::test]
async fn plain_http_elsewhere_and_refused_addresses_are_not_contacted() {
    for issuer in ["http://idp.example.com", "ftp://x", "not a url"] {
        assert!(bridge(issuer, "f").authorize_url("f", "https://app/cb").await.is_err(), "{issuer}");
    }
    let (issuer, _) = provider(7).await;
    let mut closed = bridge(&issuer, "f");
    closed.config.allowed_address = Some(|_| false);
    assert!(closed.authorize_url("f", "https://app/cb").await.is_err());
}
