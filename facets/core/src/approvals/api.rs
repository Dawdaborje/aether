//! The approval endpoints of the web app, for the signed-in person. Each is one `approval::*` command.
//!
//! - `GET  /api/ui/approvals[?mine=true]`, `GET /api/ui/approvals/count`
//! - `GET  /api/ui/approvals/record?plugin=&model=&id=`
//! - `POST /api/ui/approvals/request`
//! - `POST /api/ui/approvals/{id}/answer|delegate|withdraw|recheck`
//! - `GET|POST|DELETE /api/ui/approvals/away`

use std::net::SocketAddr;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, Query},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::Refusal;
use crate::access::{
    audit::Actor,
    identity::{IdentityError, identify, with_retry_after},
};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ui/approvals", get(pending))
        .route("/api/ui/approvals/count", get(count))
        .route("/api/ui/approvals/record", get(of_record))
        .route("/api/ui/approvals/request", post(request))
        .route("/api/ui/approvals/away", get(away).post(set_away).delete(back))
        .route("/api/ui/approvals/{id}/{action}", post(act))
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// Who is asking, and from where.
struct Caller {
    state: AppState,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
}

impl Caller {
    async fn run(self, command: &str, payload: Value) -> Response {
        let Self { state, peer, headers, uri } = self;
        let peer_ip = peer.map(|Extension(ConnectInfo(address))| address.ip());
        let identity = match identify(&state, &headers, peer_ip, &uri).await {
            Ok(identity) => identity,
            Err(error) => {
                if matches!(error, IdentityError::Database(_) | IdentityError::Audit(_)) {
                    log::error!("approvals identity: {error}");
                }
                let (status, message) = error.http();
                return with_retry_after(failure(status, message));
            }
        };
        let Actor::User(user) = &identity.actor else {
            return failure(StatusCode::UNAUTHORIZED, "sign in first");
        };
        // An approval is a person's own: a program holding their token does not give it.
        if identity.token.is_some() {
            return failure(StatusCode::FORBIDDEN, "an API token cannot be used for approvals");
        }
        match Box::pin(super::command(&state, &identity.org_db, user, command, &payload)).await {
            Ok(reply) => Json(reply).into_response(),
            Err(Refusal::Failed(error)) => {
                log::error!("{}: {command}: {error}", identity.org_db);
                failure(StatusCode::INTERNAL_SERVER_ERROR, "the approval could not be handled")
            }
            Err(refusal) => {
                let status = match refusal {
                    Refusal::NotFound(_) => StatusCode::NOT_FOUND,
                    Refusal::Denied(_) => StatusCode::FORBIDDEN,
                    Refusal::Conflict(_) => StatusCode::CONFLICT,
                    Refusal::Invalid(_) | Refusal::Failed(_) => StatusCode::UNPROCESSABLE_ENTITY,
                };
                failure(status, &refusal.to_string())
            }
        }
    }
}

impl axum::extract::FromRequestParts<AppState> for Caller {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        Ok(Self {
            state: state.clone(),
            peer: parts.extensions.get::<ConnectInfo<SocketAddr>>().cloned().map(Extension),
            headers: parts.headers.clone(),
            uri: parts.uri.clone(),
        })
    }
}

#[derive(Deserialize)]
struct Mine {
    #[serde(default)]
    mine: bool,
}

async fn pending(caller: Caller, Query(query): Query<Mine>) -> Response {
    caller.run("approval::pending", json!({ "mine": query.mine })).await
}

async fn count(caller: Caller) -> Response {
    caller.run("approval::pending", json!({ "count": true })).await
}

#[derive(Deserialize)]
struct OfRecord {
    plugin: String,
    model: String,
    id: String,
}

async fn of_record(caller: Caller, Query(query): Query<OfRecord>) -> Response {
    caller.run("approval::of", json!({ "plugin": query.plugin, "model": query.model, "id": query.id })).await
}

async fn request(caller: Caller, Json(body): Json<Value>) -> Response {
    caller.run("approval::request", body).await
}

async fn act(caller: Caller, Path((id, action)): Path<(String, String)>, Json(mut body): Json<Value>) -> Response {
    let command = match action.as_str() {
        "answer" | "delegate" | "withdraw" | "recheck" => format!("approval::{action}"),
        _ => return failure(StatusCode::NOT_FOUND, "no such action"),
    };
    let Value::Object(fields) = &mut body else {
        return failure(StatusCode::UNPROCESSABLE_ENTITY, "the body is an object");
    };
    fields.insert("request".into(), id.into());
    caller.run(&command, body).await
}

async fn away(caller: Caller) -> Response {
    caller.run("approval::away", json!({})).await
}

async fn set_away(caller: Caller, Json(mut body): Json<Value>) -> Response {
    // Without `to` the command only says who answers now: here that is a mistake.
    if let Value::Object(fields) = &mut body {
        fields.entry("to").or_insert(Value::Null);
    }
    caller.run("approval::away", body).await
}

async fn back(caller: Caller) -> Response {
    caller.run("approval::back", json!({})).await
}
