//! Map tiles for `map` views, fetched by the kernel through the `open_street_map` bridge, so the
//! browser never talks to the tile server and pages hold no key
//! (docs/architecture/views_reports.md).
//!
//! `GET /api/map/tiles/{z}/{x}/{y}` for a signed-in member.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{LazyLock, Mutex};

use axum::{
    Extension, Router,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::Engine as _;
use serde_json::json;

use aether_core::state::AppState;

use crate::ui_member::{failure, member};

// shortcut: kept in memory and emptied when full; move to the media store if the tile server is slow or limits us.
const CACHE_TILES: usize = 2048;

type Key = (String, u32, u32, u32);
static CACHE: LazyLock<Mutex<HashMap<Key, (String, Vec<u8>)>>> = LazyLock::new(Mutex::default);

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/map/tiles/{z}/{x}/{y}", get(tile))
}

fn picture(content_type: String, bytes: Vec<u8>) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "private, max-age=604800".to_string()),
        ],
        bytes,
    )
        .into_response()
}

async fn tile(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    Path((z, x, y)): Path<(u32, u32, u32)>,
) -> Response {
    let member = match member(&state, &headers, peer, &uri).await {
        Ok(member) => member,
        Err(response) => return response,
    };
    let key = (member.org_db.clone(), z, x, y);
    let cached = CACHE.lock().ok().and_then(|cache| cache.get(&key).cloned());
    if let Some((content_type, bytes)) = cached {
        return picture(content_type, bytes);
    }
    let answer = aether_core::bridges::call(
        &state,
        &member.org_db,
        "open_street_map",
        "tile",
        &json!({ "z": z, "x": x, "y": y }),
    )
    .await;
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => {
            log::warn!("map tile {z}/{x}/{y}: {}", error.message);
            return failure(StatusCode::BAD_GATEWAY, "the map could not be loaded");
        }
    };
    let content_type = answer["content_type"].as_str().unwrap_or("image/png").to_string();
    let Ok(bytes) = base64::engine::general_purpose::STANDARD
        .decode(answer["data"].as_str().unwrap_or_default())
    else {
        return failure(StatusCode::BAD_GATEWAY, "the map could not be loaded");
    };
    if let Ok(mut cache) = CACHE.lock() {
        if cache.len() >= CACHE_TILES {
            cache.clear();
        }
        cache.insert(key, (content_type.clone(), bytes.clone()));
    }
    picture(content_type, bytes)
}
