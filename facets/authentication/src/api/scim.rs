//! SCIM 2.0 `Users`: the organization's identity provider creates, disables and removes its members.
//!
//! The provider sends the organization's `bridge.oidc.scim_token` as a bearer token; cookies are never read. Only this
//! organization's membership is touched: an existing account's login details are never changed.

use std::collections::HashMap;

use aether_core::access::visitor::record_id_string;
use aether_core::application::settings::{Scope, get_setting_plain_in};
use aether_core::org_admin::{self, OrgMemberRow, OrganizationError};
use aether_core::state::AppState;
use aether_core::tenancy::OrgRef;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use surrealdb::types::{RecordId, SurrealValue};

use crate::sso;

/// Who the log and the membership rows say did it.
const ACTOR: &str = "scim";
/// Shorter tokens are refused: nothing else limits guessing.
const MIN_TOKEN: usize = 32;

type Answer = Result<Response, Response>;

fn fail(status: StatusCode, detail: &str) -> Response {
    let body = json!({
        "schemas": ["urn:ietf:params:scim:api:messages:2.0:Error"],
        "status": status.as_u16().to_string(),
        "detail": detail,
    });
    (status, Json(body)).into_response()
}

fn broken(error: impl std::fmt::Display) -> Response {
    log::error!("scim: {error}");
    fail(StatusCode::INTERNAL_SERVER_ERROR, "the request could not be completed")
}

fn refused(error: OrganizationError) -> Response {
    match error {
        OrganizationError::CannotTargetOwner => fail(StatusCode::FORBIDDEN, "the organization's owner cannot be changed"),
        OrganizationError::OwnerRequired => fail(StatusCode::CONFLICT, "the organization has no owner"),
        other => broken(other),
    }
}

/// The organization in the address, if the request carries its token.
async fn organization(state: &AppState, slug: &str, headers: &HeaderMap) -> Result<OrgRef, Response> {
    let denied = || fail(StatusCode::UNAUTHORIZED, "a valid bearer token is required");
    // Not `api_token::bearer`: that reads only this server's own `aet_` tokens.
    let sent = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer ").or_else(|| value.strip_prefix("bearer ")))
        .map(str::trim)
        .ok_or_else(denied)?;
    let org = sso::scim_org(state, headers, slug).await.ok_or_else(denied)?;
    let token = get_setting_plain_in(state, "bridge.oidc.scim_token", Scope::Org(&org)).await.map_err(broken)?;
    match token.as_ref().and_then(Value::as_str) {
        Some(token) if token.len() >= MIN_TOKEN && crate::csrf::tokens_equal(sent, token) => Ok(org),
        _ => Err(denied()),
    }
}

fn key(user_id: &str) -> &str {
    user_id.strip_prefix("users:").unwrap_or(user_id)
}

fn resource(member: &OrgMemberRow) -> Value {
    let user_name = member.email.clone().or_else(|| member.username.clone()).unwrap_or_default();
    let emails: Vec<Value> = member.email.iter().map(|email| json!({ "value": email, "primary": true })).collect();
    json!({
        "schemas": ["urn:ietf:params:scim:schemas:core:2.0:User"],
        "id": key(&member.user_id),
        "userName": user_name,
        "displayName": member.display_name,
        "emails": emails,
        "active": member.is_active,
        "meta": { "resourceType": "User" },
    })
}

async fn members(state: &AppState, org: &OrgRef) -> Result<Vec<OrgMemberRow>, Response> {
    org_admin::list_members(state.databases(), &org.db_name).await.map_err(broken)
}

async fn member(state: &AppState, org: &OrgRef, id: &str) -> Result<OrgMemberRow, Response> {
    members(state, org)
        .await?
        .into_iter()
        .find(|m| key(&m.user_id) == id)
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "no such user"))
}

pub async fn service_provider(State(state): State<AppState>, Path(slug): Path<String>, headers: HeaderMap) -> Answer {
    organization(&state, &slug, &headers).await?;
    let no = json!({ "supported": false });
    Ok(Json(json!({
        "schemas": ["urn:ietf:params:scim:schemas:core:2.0:ServiceProviderConfig"],
        "patch": { "supported": true },
        "filter": { "supported": true, "maxResults": 200 },
        "bulk": no, "sort": no, "etag": no, "changePassword": no,
        "authenticationSchemes": [{ "type": "oauthbearertoken", "name": "Bearer token", "description": "A token set in the organization's settings" }],
    }))
    .into_response())
}

pub async fn list(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Answer {
    let org = organization(&state, &slug, &headers).await?;
    let mut found = members(&state, &org).await?;
    if let Some(filter) = query.get("filter") {
        let wanted = filter
            .strip_prefix("userName eq \"")
            .and_then(|rest| rest.strip_suffix('"'))
            .ok_or_else(|| fail(StatusCode::BAD_REQUEST, "only `userName eq \"…\"` can be filtered on"))?;
        found.retain(|m| {
            [&m.email, &m.username].into_iter().flatten().any(|name| name.eq_ignore_ascii_case(wanted))
        });
    }
    let number = |name: &str, default: usize| query.get(name).and_then(|v| v.parse().ok()).unwrap_or(default);
    let start = number("startIndex", 1).max(1);
    let page: Vec<Value> = found.iter().skip(start - 1).take(number("count", 100).min(200)).map(resource).collect();
    Ok(Json(json!({
        "schemas": ["urn:ietf:params:scim:api:messages:2.0:ListResponse"],
        "totalResults": found.len(),
        "startIndex": start,
        "itemsPerPage": page.len(),
        "Resources": page,
    }))
    .into_response())
}

pub async fn get(State(state): State<AppState>, Path((slug, id)): Path<(String, String)>, headers: HeaderMap) -> Answer {
    let org = organization(&state, &slug, &headers).await?;
    Ok(Json(resource(&member(&state, &org, &id).await?)).into_response())
}

#[derive(serde::Deserialize, SurrealValue)]
struct Found {
    id: RecordId,
}

/// The address a new user resource names: its primary email, else its `userName` when that is one.
fn address(body: &Value) -> Option<String> {
    let emails = body["emails"].as_array();
    let listed = emails
        .and_then(|all| all.iter().find(|e| e["primary"] == true).or_else(|| all.first()))
        .and_then(|e| e["value"].as_str());
    listed
        .or_else(|| body["userName"].as_str())
        .map(|value| value.trim().to_lowercase())
        .filter(|value| value.contains('@'))
}

pub async fn create(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let org = organization(&state, &slug, &headers).await?;
    let email = address(&body).ok_or_else(|| fail(StatusCode::BAD_REQUEST, "an email address is required"))?;
    let name = body["displayName"]
        .as_str()
        .or_else(|| body["name"]["formatted"].as_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&email)
        .to_string();

    let core = state.core().await.map_err(broken)?;
    let mut response = core
        .query("SELECT id FROM users WHERE string::lowercase(email ?? '') = $email LIMIT 1;")
        .bind(("email", email.clone()))
        .await
        .and_then(|r| r.check())
        .map_err(broken)?;
    let existing = response.take::<Vec<Found>>(0).map_err(broken)?.pop().map(|row| row.id);
    let taken = || fail(StatusCode::CONFLICT, "the user is already a member");
    let user = match existing {
        Some(user) => {
            let id = record_id_string(&user);
            if members(&state, &org).await?.iter().any(|m| m.user_id == id) {
                return Err(taken());
            }
            user
        }
        None => {
            let mut response = core
                .query("CREATE users SET email = $email, display_name = $name, is_active = true, is_email_verified = false RETURN id;")
                .bind(("email", email.clone()))
                .bind(("name", name.clone()))
                .await
                .and_then(|r| r.check())
                .map_err(broken)?;
            let user = response.take::<Vec<Found>>(0).map_err(broken)?.pop().ok_or_else(|| broken("no account was made"))?.id;
            // Marks an account this organization's provider made, so its first sign-in may claim it.
            core.query("CREATE user_identities SET user = $user, provider = $provider, provider_user_id = $key, email = $email;")
                .bind(("user", user.clone()))
                .bind(("provider", sso::scim_identity(&org)))
                .bind(("key", key(&record_id_string(&user)).to_string()))
                .bind(("email", email.clone()))
                .await
                .and_then(|r| r.check())
                .map_err(broken)?;
            org_admin::mark_made_for(state.databases(), &org.db_name, &record_id_string(&user)).await.map_err(refused)?;
            user
        }
    };
    let id = record_id_string(&user);
    org_admin::assign_user_by_id(state.databases(), &id, &name, &org.db_name).await.map_err(refused)?;
    sso::grant_default_role(&state, &org, &id).await.map_err(broken)?;
    if body["active"] == false {
        set_active(&state, &org, &user, false).await?;
    }
    forget(&state, &org, &id);
    let made = member(&state, &org, key(&id)).await?;
    Ok((StatusCode::CREATED, Json(resource(&made))).into_response())
}

fn forget(state: &AppState, org: &OrgRef, user_id: &str) {
    let _ = state.cache.warm_invalidate_memberships(user_id);
    let _ = state.cache.warm_invalidate_roles(&org.db_name, user_id);
}

/// End the person's sessions, so losing access takes effect at once. Someone who also belongs to another organization
/// keeps them: this organization's membership is checked on every request, and its provider must not sign them out of
/// the others.
async fn sign_out(state: &AppState, org: &OrgRef, user: &RecordId) -> Result<(), Response> {
    let core = state.core().await.map_err(broken)?;
    let mut elsewhere = core
        .query("SELECT VALUE organization_id FROM organization_users WHERE user_id = $user AND deleted_at = NONE AND organization_id != $here;")
        .bind(("user", record_id_string(user)))
        .bind(("here", format!("organizations:{}", org.db_name)))
        .await
        .and_then(|r| r.check())
        .map_err(broken)?;
    if !elsewhere.take::<Vec<String>>(0).map_err(broken)?.is_empty() {
        return Ok(());
    }
    aether_core::session_cache::revoke_all_for_user(&state.cache, &core, user).await.map_err(broken)?;
    Ok(())
}

async fn set_active(state: &AppState, org: &OrgRef, user: &RecordId, active: bool) -> Result<(), Response> {
    let id = record_id_string(user);
    org_admin::set_member_active(state.databases(), &org.db_name, &id, active, ACTOR).await.map_err(refused)?;
    if !active {
        sign_out(state, org, user).await?;
    }
    forget(state, org, &id);
    Ok(())
}

/// `true`, `false`, or the strings some providers send instead.
fn flag(value: &Value) -> Option<bool> {
    value.as_bool().or_else(|| match value.as_str()?.to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    })
}

/// What a `PUT` body or `PATCH` operations ask to change. Login details (`userName`, `emails`) are not ours to change.
fn changes(body: &Value) -> (Option<bool>, Option<String>) {
    let text = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let Some(operations) = body["Operations"].as_array() else {
        return (flag(&body["active"]), text(&body["displayName"]));
    };
    let (mut active, mut name) = (None, None);
    for operation in operations {
        if operation["op"].as_str().is_some_and(|op| op.eq_ignore_ascii_case("remove")) {
            continue;
        }
        let value = &operation["value"];
        match operation["path"].as_str() {
            Some("active") => active = flag(value).or(active),
            Some("displayName") => name = text(value).or(name),
            Some(_) => {}
            None => {
                active = flag(&value["active"]).or(active);
                name = text(&value["displayName"]).or(name);
            }
        }
    }
    (active, name)
}

/// `PUT` and `PATCH`.
pub async fn update(
    State(state): State<AppState>,
    Path((slug, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let org = organization(&state, &slug, &headers).await?;
    let found = member(&state, &org, &id).await?;
    let (active, name) = changes(&body);
    if let Some(name) = name {
        org_admin::set_org_display_name(state.databases(), &org.db_name, &found.user_id, &name).await.map_err(refused)?;
    }
    if let Some(active) = active.filter(|active| *active != found.is_active) {
        let user = RecordId::new("users", key(&found.user_id));
        set_active(&state, &org, &user, active).await?;
    }
    Ok(Json(resource(&member(&state, &org, &id).await?)).into_response())
}

pub async fn delete(State(state): State<AppState>, Path((slug, id)): Path<(String, String)>, headers: HeaderMap) -> Answer {
    let org = organization(&state, &slug, &headers).await?;
    let found = member(&state, &org, &id).await?;
    let profile = org_admin::get_profile(state.databases(), &org.db_name).await.map_err(refused)?;
    let owner = profile.owner_user_id.ok_or_else(|| refused(OrganizationError::OwnerRequired))?;
    // Removing is the owner's act here; the rows say the provider asked through them.
    org_admin::soft_kick_member(state.databases(), &org.db_name, &found.user_id, &owner).await.map_err(|error| match error {
        OrganizationError::CannotTargetSelf => refused(OrganizationError::CannotTargetOwner),
        other => refused(other),
    })?;
    sign_out(&state, &org, &RecordId::new("users", key(&found.user_id))).await?;
    forget(&state, &org, &found.user_id);
    Ok((StatusCode::NO_CONTENT, [(header::CONTENT_TYPE, "application/scim+json")]).into_response())
}
