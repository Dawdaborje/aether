//! Reading an organization's published overlays for a page (`ui_overlays`, see
//! docs/architecture/customization.md, "Overlays"), with a short-lived cache per organization
//! and page route. Publishing, reverting, archiving and importing call [`invalidate`].

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use surrealdb::types::SurrealValue;

use crate::state::AppState;

/// How long a page's overlays are kept in the cache; a publish invalidates them sooner.
const WARM: Duration = Duration::from_secs(300);

/// One published overlay of a page.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct PublishedOverlay {
    pub id: String,
    pub roles: Vec<String>,
    pub sort: i64,
    pub version: i64,
    pub document: Value,
}

fn key(route: &str) -> String {
    format!("ui_overlays:{route}")
}

/// Forget the cached overlays of `route` in `org_db`.
pub fn invalidate(state: &AppState, org_db: &str, route: &str) {
    let _ = state.cache.kernel_org_invalidate(org_db, &key(route));
}

/// The published, active overlays of the page declared at `route`: those without roles first,
/// then those with roles, each group in the order the admin set.
pub async fn published_for_page(
    state: &AppState,
    org_db: &str,
    route: &str,
) -> Result<Vec<PublishedOverlay>, surrealdb::Error> {
    let cache_key = key(route);
    if let Ok(Some(value)) = state.cache.kernel_org_get(org_db, &cache_key)
        && let Ok(rows) = serde_json::from_slice::<Vec<PublishedOverlay>>(value.as_slice())
    {
        return Ok(rows);
    }
    let org = state.org(org_db).await?;
    let mut response = org
        .query(
            "SELECT <string> id AS id, roles, sort, version, published AS document FROM ui_overlays \
             WHERE page = $page AND state = 'active' AND published != NONE \
             ORDER BY sort ASC, id ASC;",
        )
        .bind(("page", route.to_string()))
        .await?
        .check()?;
    let mut rows: Vec<PublishedOverlay> = response.take(0)?;
    // Organization-wide overlays apply before role overlays (a stable sort keeps the order).
    rows.sort_by_key(|row| !row.roles.is_empty());
    if let Ok(bytes) = serde_json::to_vec(&rows) {
        let _ = state
            .cache
            .kernel_org_set(org_db, &cache_key, bytes, Some(WARM));
    }
    Ok(rows)
}
