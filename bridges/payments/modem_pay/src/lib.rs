//! Modem Pay payments (Gambia: Wave, Afrimoney, QMoney and cards). <https://docs.modempay.com>
//!
//! A plugin starts a payment with `create_payment`, sends the customer to the returned `payment_url`, and later asks for the
//! result with `verify_payment`. Amounts are whole dalasi (GMD). The secret key stays in the kernel's settings; the plugin never
//! sees it. Modem Pay can send a webhook, but its signature (HMAC-SHA512) is not one of the kinds an inbound hook checks, so
//! plugins ask instead.

use std::time::Duration;

use aether_communication::{Action, ActionBridge, ConfigError, Field, REQUEST_TIMEOUT_SECS, SendError, Spec, Values};
use async_trait::async_trait;
use serde_json::{Value, json};

pub const SPEC: Spec = Spec {
    key: "modem_pay",
    label: "Modem Pay",
    account: &[Field { name: "secret_key", label: "Secret key", secret: true, required: true, default: None }],
    options: &[
        Field { name: "base_url", label: "API address", secret: false, required: false, default: Some("https://api.modempay.com/v1") },
        Field { name: "max_amount", label: "Largest payment (dalasi)", secret: false, required: false, default: Some("5000") },
    ],
};

pub const ACTIONS: &[Action] = &[
    Action {
        name: "create_payment",
        help: "{ amount (whole dalasi, at least 10), reference, return_url, cancel_url (https), phone?, title?, network? (wave, afrimoney, qmoney, aps, nafa, yonna, with account_number: 7 or 9 digits; or card) } -> { intent_secret, payment_url, expires_at }",
    },
    Action {
        name: "verify_payment",
        help: "{ intent_secret } -> { status (Modem Pay's own: requires_payment_method, processing, successful, failed, cancelled, expired), amount, currency, reference }",
    },
];

const MIN_AMOUNT: u64 = 10;
const DEFAULT_MAX: u64 = 5000;

/// Modem Pay's docs show the create call with its fields inside `data`, and also flat. The curl examples are the wire format, so
/// they are wrapped; flip this if the sandbox says otherwise.
const WRAP_IN_DATA: bool = true;

pub struct ModemPay {
    secret_key: String,
    base_url: String,
    max_amount: u64,
}

impl ModemPay {
    pub fn new(values: &Values) -> Result<Self, ConfigError> {
        Ok(Self {
            secret_key: aether_communication::required(values, "modem_pay", "secret_key")?.trim().to_string(),
            base_url: values
                .get("base_url")
                .filter(|url| !url.is_empty())
                .map_or("https://api.modempay.com/v1", String::as_str)
                .trim_end_matches('/')
                .to_string(),
            max_amount: values.get("max_amount").and_then(|v| v.trim().parse().ok()).filter(|m| *m >= MIN_AMOUNT).unwrap_or(DEFAULT_MAX),
        })
    }

    /// Talk to another server (tests).
    #[must_use]
    pub fn with_base_url(mut self, url: &str) -> Self {
        self.base_url = url.trim_end_matches('/').to_string();
        self
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Value, SendError> {
        let response = request
            .bearer_auth(&self.secret_key)
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .send()
            .await
            .map_err(|e| SendError::transient(format!("Modem Pay could not be reached ({})", if e.is_timeout() { "timed out" } else { "network error" })))?;
        let status = response.status();
        let body: Value = response.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let message = body["message"].as_str().or_else(|| body["error"].as_str()).unwrap_or("no message");
            return Err(SendError::from_status(status.as_u16(), message));
        }
        // The answer is `{ data: {...} }`; take the inside when there is one.
        Ok(if body["data"].is_object() { body["data"].clone() } else { body })
    }
}

fn only(value: &str, extra: &str, max: usize, what: &str) -> Result<(), SendError> {
    if value.is_empty() || value.len() > max || !value.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c)) {
        return Err(SendError::permanent(format!("`{what}` is not valid")));
    }
    Ok(())
}

fn https(params: &Value, name: &str) -> Result<String, SendError> {
    let url = params[name].as_str().unwrap_or("");
    if !url.starts_with("https://") || url.len() > 500 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(SendError::permanent(format!("`{name}` must be an https address")));
    }
    Ok(url.to_string())
}

#[async_trait]
impl ActionBridge for ModemPay {
    async fn call(&self, action: &str, params: &Value) -> Result<Value, SendError> {
        match action {
            "create_payment" => {
                let amount = params["amount"].as_u64().ok_or_else(|| SendError::permanent("`amount` is required: whole dalasi"))?;
                if !(MIN_AMOUNT..=self.max_amount).contains(&amount) {
                    return Err(SendError::permanent(format!("the amount must be from {MIN_AMOUNT} to {} dalasi", self.max_amount)));
                }
                let reference = params["reference"].as_str().unwrap_or("");
                only(reference, "-_:", 100, "reference")?;
                let title: String = params["title"].as_str().unwrap_or("Payment").chars().take(60).collect();
                let mut data = json!({
                    "amount": amount, "currency": "GMD", "title": title,
                    "return_url": https(params, "return_url")?, "cancel_url": https(params, "cancel_url")?,
                    "metadata": { "reference": reference },
                });
                if let Some(phone) = params["phone"].as_str().filter(|p| !p.is_empty()) {
                    only(phone, "+", 20, "phone")?;
                    data["customer_phone"] = json!(phone);
                }
                // The customer chose how to pay already: a wallet is charged at once and the link only asks them to approve it.
                match params["network"].as_str().unwrap_or("") {
                    "" => {}
                    "card" => data["payment_methods"] = json!(["card"]),
                    network => {
                        only(network, "_", 30, "network")?;
                        let number = params["account_number"].as_str().unwrap_or("");
                        if !matches!(number.len(), 7 | 9) || !number.bytes().all(|b| b.is_ascii_digit()) {
                            return Err(SendError::permanent("`account_number` must be 7 or 9 digits, without the country code"));
                        }
                        data["network"] = json!(network);
                        data["account_number"] = json!(number);
                    }
                }
                let body = if WRAP_IN_DATA { json!({ "data": data, "from_sdk": false }) } else { data };
                let client = reqwest::Client::new();
                let data = self.send(client.post(format!("{}/payments", self.base_url)).json(&body)).await?;
                let (Some(secret), Some(link)) = (data["intent_secret"].as_str(), data["payment_link"].as_str()) else {
                    return Err(SendError::permanent("Modem Pay answered without a payment link"));
                };
                Ok(json!({ "intent_secret": secret, "payment_url": link, "expires_at": data["expires_at"] }))
            }
            "verify_payment" => {
                let secret = params["intent_secret"].as_str().unwrap_or("");
                only(secret, "-_", 200, "intent_secret")?;
                let client = reqwest::Client::new();
                // `secret` is letters, digits, `-` and `_` only (checked above), so it needs no escaping.
                let data = self.send(client.get(format!("{}/payments/verify?intent_secret={secret}", self.base_url))).await?;
                Ok(json!({
                    "status": data["status"], "amount": data["amount"], "currency": data["currency"],
                    "reference": data["metadata"]["reference"],
                }))
            }
            other => Err(SendError::permanent(format!(
                "modem_pay has no action `{other}`; it offers: {}",
                ACTIONS.iter().map(|a| a.name).collect::<Vec<_>>().join(", ")
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_communication::testing::serve_once;

    fn bridge(port: u16) -> ModemPay {
        let values: Values = [("secret_key".to_string(), "sk_test_123".to_string())].into_iter().collect();
        ModemPay::new(&values).unwrap_or_else(|e| panic!("{e}")).with_base_url(&format!("http://127.0.0.1:{port}"))
    }

    fn create() -> Value {
        json!({ "amount": 450, "reference": "pay:abc123", "return_url": "https://portal.example.com/paid", "cancel_url": "https://portal.example.com", "phone": "+2207001234" })
    }

    #[tokio::test]
    async fn a_payment_is_created_with_the_key_and_the_answer_is_trimmed() {
        let reply = r#"{"status":true,"data":{"intent_secret":"ik_1","payment_link":"https://checkout.example/x","expires_at":"2026-12-15T12:00:00Z","extra":"hidden"}}"#;
        let (port, seen) = serve_once(200, reply).await;
        let answer = bridge(port).call("create_payment", &create()).await;
        assert_eq!(answer, Ok(json!({ "intent_secret": "ik_1", "payment_url": "https://checkout.example/x", "expires_at": "2026-12-15T12:00:00Z" })));
        let request = seen.await.unwrap_or_default();
        assert!(request.starts_with("POST /payments"), "{request}");
        assert!(request.to_ascii_lowercase().contains("authorization: bearer sk_test_123"), "{request}");
        let body: Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap_or_default();
        let d = &body["data"];
        assert_eq!((d["amount"].as_u64(), d["currency"].as_str(), d["metadata"]["reference"].as_str()), (Some(450), Some("GMD"), Some("pay:abc123")));
        assert_eq!(d["customer_phone"], "+2207001234");
    }

    #[tokio::test]
    async fn the_way_to_pay_goes_along_when_it_was_chosen() {
        let sent = |extra: Value| async move {
            let (port, seen) = serve_once(200, r#"{"data":{"intent_secret":"ik_1","payment_link":"https://checkout.example/x"}}"#).await;
            let mut p = create();
            for (k, v) in extra.as_object().into_iter().flatten() { p[k] = v.clone(); }
            assert!(bridge(port).call("create_payment", &p).await.is_ok());
            let body: Value = serde_json::from_str(seen.await.unwrap_or_default().split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap_or_default();
            [body["data"]["network"].clone(), body["data"]["account_number"].clone(), body["data"]["payment_methods"].clone()]
        };
        assert_eq!(sent(json!({ "network": "afrimoney", "account_number": "7012345" })).await, [json!("afrimoney"), json!("7012345"), Value::Null]);
        assert_eq!(sent(json!({ "network": "card" })).await, [Value::Null, Value::Null, json!(["card"])]);
        assert_eq!(sent(json!({})).await, [Value::Null, Value::Null, Value::Null]);
    }

    #[tokio::test]
    async fn a_payment_is_verified_by_its_secret_and_keeps_modem_pays_own_state() {
        let reply = r#"{"data":{"status":"successful","amount":450,"currency":"GMD","metadata":{"reference":"pay:abc123"},"log":"big"}}"#;
        let (port, seen) = serve_once(200, reply).await;
        let answer = bridge(port).call("verify_payment", &json!({ "intent_secret": "ik_1" })).await;
        assert_eq!(answer, Ok(json!({ "status": "successful", "amount": 450, "currency": "GMD", "reference": "pay:abc123" })));
        assert!(seen.await.unwrap_or_default().starts_with("GET /payments/verify?intent_secret=ik_1"));
    }

    #[tokio::test]
    async fn mistakes_are_refused_before_anything_is_sent() {
        let b = bridge(1);
        let with = |name: &str, value: Value| {
            let mut p = create();
            p[name] = value;
            p
        };
        for (action, params) in [
            ("create_payment", with("amount", json!(9))),
            ("create_payment", with("amount", json!(5001))),
            ("create_payment", with("amount", json!(12.5))),
            ("create_payment", with("reference", json!("a b"))),
            ("create_payment", with("return_url", json!("http://portal.example.com"))),
            ("create_payment", with("cancel_url", json!("https://x.example\nHost: evil"))),
            ("create_payment", with("phone", json!("123; drop"))),
            ("create_payment", with("network", json!("wave"))),
            ("create_payment", with("network", json!("wave\"}"))),
            ("verify_payment", json!({})),
            ("verify_payment", json!({ "intent_secret": "abc&x=1" })),
            ("refund_everything", json!({})),
        ] {
            let error = b.call(action, &params).await.err();
            assert!(error.as_ref().is_some_and(|e| e.permanent), "{action} {params}: {error:?}");
        }
    }

    #[tokio::test]
    async fn a_refusal_is_permanent_and_a_server_error_is_not() {
        let (port, _) = serve_once(401, r#"{"message":"Invalid key"}"#).await;
        assert!(matches!(bridge(port).call("verify_payment", &json!({ "intent_secret": "ik_1" })).await, Err(e) if e.permanent && e.message.contains("Invalid key")));
        let (port, _) = serve_once(503, "{}").await;
        assert!(matches!(bridge(port).call("verify_payment", &json!({ "intent_secret": "ik_1" })).await, Err(e) if !e.permanent));
        let (port, _) = serve_once(200, r#"{"data":{"nothing":"useful"}}"#).await;
        assert!(matches!(bridge(port).call("create_payment", &create()).await, Err(e) if e.permanent));
    }

    #[test]
    fn the_key_is_required() {
        assert!(ModemPay::new(&Values::new()).is_err());
    }

    #[test]
    fn the_largest_payment_can_be_set_and_never_below_the_minimum() {
        let mut values: Values = [("secret_key".to_string(), "sk_live_1".to_string())].into_iter().collect();
        assert_eq!(ModemPay::new(&values).map(|b| b.max_amount).ok(), Some(5000));
        values.insert("max_amount".into(), "20000".into());
        assert_eq!(ModemPay::new(&values).map(|b| b.max_amount).ok(), Some(20000));
        values.insert("max_amount".into(), "3".into());
        assert_eq!(ModemPay::new(&values).map(|b| b.max_amount).ok(), Some(5000));
    }
}
