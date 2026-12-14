//! Sign-in through any OpenID Connect provider (authorization code flow with PKCE): the provider's addresses come from
//! its discovery document, and the person is who its signed ID token says. One value of [`OidcBridge`] serves one
//! sign-in: it is built from the organization's settings and the `state` of that flow.

use std::net::IpAddr;
use std::time::Duration;

use aether_auth_bridge::{AuthBridge, BridgeError, ExternalIdentity};
use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

/// Signatures accepted. Never an HMAC one: that key would be the client secret, and `none` is no signature.
const ALGORITHMS: [Algorithm; 6] =
    [Algorithm::RS256, Algorithm::RS384, Algorithm::RS512, Algorithm::PS256, Algorithm::ES256, Algorithm::ES384];

#[derive(Debug, Clone)]
pub struct Config {
    /// The provider's issuer address, exactly as its tokens name it.
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// Space-separated; `openid` is always asked for.
    pub scopes: String,
    /// When set, every address contacted must resolve only to addresses this accepts.
    pub allowed_address: Option<fn(IpAddr) -> bool>,
}

pub struct OidcBridge {
    config: Config,
    /// The `state` of this sign-in, from the browser's cookie.
    flow: String,
}

#[derive(Debug, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
}

fn oauth(message: impl Into<String>) -> BridgeError {
    BridgeError::OAuth(message.into())
}

fn http(message: impl std::fmt::Display) -> BridgeError {
    BridgeError::Http(message.to_string())
}

impl OidcBridge {
    #[must_use]
    pub fn new(config: Config, flow: &str) -> Self {
        Self { config, flow: flow.to_string() }
    }

    /// A value only this server can compute for this flow: it never travels, unlike `state`.
    fn derived(&self, label: &str) -> String {
        let text = format!("{label}\0{}\0{}", self.flow, self.config.client_secret);
        URL_SAFE_NO_PAD.encode(Sha256::digest(text.as_bytes()))
    }

    /// An `https` address (`http` only on this machine), allowed where the config restricts addresses.
    async fn address(&self, text: &str) -> Result<Url, BridgeError> {
        let url = Url::parse(text).map_err(|_| oauth("the provider's address is not a URL"))?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https" || url.scheme() == "http" && local) {
            return Err(oauth("the provider's address must start with https"));
        }
        if let Some(allowed) = self.config.allowed_address {
            // shortcut: resolved here and again by the request, so a name that changes in between gets through;
            // give the client a checking resolver if organizations are not trusted that far.
            let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']).to_string();
            let found: Vec<_> = tokio::net::lookup_host((host, url.port_or_known_default().unwrap_or(443)))
                .await
                .map_err(http)?
                .collect();
            if found.is_empty() || !found.iter().all(|address| allowed(address.ip())) {
                return Err(oauth("the provider's address is not one this server may contact"));
            }
        }
        Ok(url)
    }

    fn client() -> Result<reqwest::Client, BridgeError> {
        // No redirects: an endpoint that moves must be found through discovery, not followed with the secret.
        reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(http)
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, address: &str) -> Result<T, BridgeError> {
        let url = self.address(address).await?;
        Self::client()?.get(url).send().await.and_then(reqwest::Response::error_for_status).map_err(http)?.json().await.map_err(http)
    }

    async fn discover(&self) -> Result<Discovery, BridgeError> {
        if self.config.issuer.is_empty() || self.config.client_id.is_empty() || self.config.client_secret.is_empty() {
            return Err(BridgeError::NotConfigured("oidc".into()));
        }
        let issuer = self.config.issuer.trim_end_matches('/');
        let found: Discovery = self.get(&format!("{issuer}/.well-known/openid-configuration")).await?;
        if found.issuer.trim_end_matches('/') != issuer {
            return Err(oauth("the provider names another issuer than the one set"));
        }
        Ok(found)
    }

    /// The claims of an ID token that is signed by the provider, for this client and this sign-in.
    async fn claims(&self, discovery: &Discovery, token: &str) -> Result<Value, BridgeError> {
        let header = decode_header(token).map_err(|_| oauth("the ID token cannot be read"))?;
        if !ALGORITHMS.contains(&header.alg) {
            return Err(oauth("the ID token is not signed in a way this server accepts"));
        }
        let keys: JwkSet = self.get(&discovery.jwks_uri).await?;
        let key = match &header.kid {
            Some(kid) => keys.find(kid),
            None if keys.keys.len() == 1 => keys.keys.first(),
            None => None,
        };
        let key = key.ok_or_else(|| oauth("the ID token is signed with a key the provider does not list"))?;
        let key = DecodingKey::from_jwk(key).map_err(|_| oauth("the provider's key cannot be read"))?;
        let mut validation = Validation::new(header.alg);
        validation.set_audience(&[&self.config.client_id]);
        validation.set_issuer(&[&discovery.issuer]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        let claims = decode::<Value>(token, &key, &validation).map_err(|e| oauth(format!("the ID token was refused: {e}")))?.claims;
        if claims["nonce"].as_str() != Some(&self.derived("nonce")) {
            return Err(oauth("the ID token is for another sign-in"));
        }
        // With several audiences the token must say it was made for this client.
        if claims["aud"].as_array().is_some_and(|aud| aud.len() > 1) && claims["azp"].as_str() != Some(&self.config.client_id) {
            return Err(oauth("the ID token was made for another application"));
        }
        Ok(claims)
    }
}

#[async_trait]
impl AuthBridge for OidcBridge {
    fn name(&self) -> &'static str {
        "oidc"
    }

    async fn authorize_url(&self, state: &str, redirect_uri: &str) -> Result<Url, BridgeError> {
        let discovery = self.discover().await?;
        let mut url = self.address(&discovery.authorization_endpoint).await?;
        let mut scopes: Vec<&str> = self.config.scopes.split_whitespace().collect();
        if !scopes.contains(&"openid") {
            scopes.insert(0, "openid");
        }
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.config.client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", &scopes.join(" "))
            .append_pair("state", state)
            .append_pair("nonce", &self.derived("nonce"))
            .append_pair("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(self.derived("pkce").as_bytes())))
            .append_pair("code_challenge_method", "S256");
        Ok(url)
    }

    async fn exchange_code(&self, code: &str, redirect_uri: &str) -> Result<ExternalIdentity, BridgeError> {
        let discovery = self.discover().await?;
        let verifier = self.derived("pkce");
        let url = self.address(&discovery.token_endpoint).await?;
        let response = Self::client()?
            .post(url)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("client_id", self.config.client_id.as_str()),
                ("client_secret", self.config.client_secret.as_str()),
                ("code_verifier", verifier.as_str()),
            ])
            .send()
            .await
            .map_err(http)?;
        if !response.status().is_success() {
            return Err(oauth(format!("the provider refused the code ({})", response.status())));
        }
        let tokens: Value = response.json().await.map_err(http)?;
        let token = tokens["id_token"].as_str().ok_or_else(|| oauth("the provider sent no ID token"))?;
        let claims = self.claims(&discovery, token).await?;
        let text = |name: &str| claims[name].as_str().filter(|v| !v.is_empty()).map(str::to_string);
        Ok(ExternalIdentity {
            // The issuer is part of the name: two providers may hand out the same `sub`.
            provider: format!("oidc:{}", discovery.issuer),
            provider_user_id: text("sub").ok_or_else(|| oauth("the ID token names nobody"))?,
            email: text("email"),
            display_name: text("name").or_else(|| text("preferred_username")),
            access_token: None,
            refresh_token: None,
            raw_claims: Some(claims),
        })
    }
}

#[cfg(test)]
mod tests;
