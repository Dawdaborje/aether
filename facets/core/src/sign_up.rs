//! People creating their own account, and joining an organization with an invitation. See `docs/architecture/sign_up.md`.
//!
//! The rules are the settings `auth.sign_up.*`. Anything missing or unreadable means closed. The same endpoints serve the
//! web and the app, so hiding a button is never what keeps someone out.

use serde::Serialize;
use serde_json::{Value, json};
use surrealdb::types::{RecordId, SurrealValue, ToSql};
use thiserror::Error;

use crate::access::nexus_auth::{self, hash};
use crate::access::visitor::record_id_string;
use crate::application::settings::{self, SettingsError};
use crate::chatter::org_ref;
use crate::member_mail::{self, MailResult};
use crate::messaging::{self, Message};
use crate::org_admin::{self, OrganizationError};
use crate::roles::{self, permission};
use crate::state::AppState;

pub const PASSWORD: std::ops::RangeInclusive<usize> = 12..=128;
pub const KEY_PREFIX: &str = "auth.sign_up.";
const KEYS: &[&str] = &[
    "auth.sign_up.mode",
    "auth.sign_up.shop",
    "auth.sign_up.join",
    "auth.sign_up.business",
    "auth.sign_up.max_businesses",
    "auth.sign_up.confirm_email",
    "auth.sign_up.limit",
    "auth.sign_up.ways",
];
/// Wrong tries at one emailed code.
const CODE_TRIES: i64 = 5;
/// Attempts an hour: for one email address (always), and for one address and one network (`auth.sign_up.limit`).
const PER_EMAIL: i64 = 3;
const PER_ADDRESS: i64 = 10;
const PER_NETWORK: i64 = 50;
/// No letters or digits that look alike: 32 of them, so eight are 40 random bits.
const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

#[derive(Debug, Error)]
pub enum SignUpError {
    #[error("Sign-up is closed on this server.")]
    Closed,
    #[error("{0}")]
    Invalid(String),
    #[error("Too many attempts. Wait an hour and try again.")]
    Limited,
    #[error("This server cannot send email yet, so nobody can sign up. Tell its administrator.")]
    NoEmail,
    #[error("That code is wrong or too old.")]
    WrongCode,
    #[error("This invitation cannot be used. It may be for another email address, used already or too old.")]
    Invitation,
    #[error("An account with this email address already exists.")]
    Taken,
    #[error("{0}")]
    Refused(String),
    #[error("There is nothing here with that name.")]
    NotFound,
    #[error("database error: {0}")]
    Database(#[from] surrealdb::Error),
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Organization(#[from] OrganizationError),
    #[error("password hashing failed: {0}")]
    Hash(String),
}

impl SignUpError {
    /// The HTTP status and what the person may read. A failure on our side says nothing about itself.
    pub fn http(&self) -> (u16, String) {
        let status = match self {
            Self::Closed | Self::Refused(_) => 403,
            Self::Invalid(_) | Self::WrongCode | Self::Invitation => 400,
            Self::Limited => 429,
            Self::NoEmail => 503,
            Self::Taken => 409,
            Self::NotFound => 404,
            Self::Organization(OrganizationError::Role(message)) => return (400, message.clone()),
            Self::Organization(error @ (OrganizationError::Forbidden | OrganizationError::CannotManageAdminRole)) => return (403, error.to_string()),
            Self::Database(_) | Self::Settings(_) | Self::Organization(_) | Self::Hash(_) => {
                log::error!("sign-up: {self}");
                return (500, "Something went wrong. Try again.".into());
            }
        };
        (status, self.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    Invited,
    Approval,
    Open,
}

impl Mode {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "off" => Self::Off,
            "invited" => Self::Invited,
            "approval" => Self::Approval,
            "open" => Self::Open,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rules {
    pub mode: Mode,
    pub shop: bool,
    pub join: bool,
    pub business: bool,
    pub max_businesses: i64,
    pub confirm_email: bool,
    pub limit: bool,
}

impl Rules {
    /// Built from the stored values. The protections stay on unless a value plainly turns them off.
    fn from_values(value: impl Fn(&str) -> Option<Value>) -> Self {
        let on = |key: &str| value(key) == Some(Value::Bool(true));
        let mode = value("mode").and_then(|v| v.as_str().and_then(Mode::parse)).unwrap_or_default();
        Self {
            mode,
            shop: on("shop"),
            // An invitation is the only way in when only invited people may come.
            join: mode != Mode::Off && (on("join") || mode == Mode::Invited),
            business: mode != Mode::Off && on("business"),
            max_businesses: value("max_businesses").and_then(|v| v.as_i64()).unwrap_or(1),
            confirm_email: value("confirm_email") != Some(Value::Bool(false)),
            limit: value("limit") != Some(Value::Bool(false)),
        }
    }

    /// What a new person can be offered today. Shops are not built yet, so `shop` never is.
    pub fn choices(&self) -> Vec<&'static str> {
        [("join", self.join), ("business", self.business)].into_iter().filter_map(|(name, on)| on.then_some(name)).collect()
    }

    /// The `sign_up` part of what the server tells a visitor; nothing when sign-up is off.
    pub fn public(&self) -> Option<Value> {
        (self.mode != Mode::Off).then(|| json!({ "mode": self.mode, "choices": self.choices(), "confirm_email": self.confirm_email }))
    }
}

/// The one organization a new account joins. Open source holds one organization, so there always is one.
pub fn sole_org(state: &AppState) -> Option<String> {
    Some(state.config.tenancy.single_org_db_name.clone())
}

/// The stored values by their short name: the one organization's, or the whole server's where there are many.
pub async fn stored(state: &AppState) -> Result<std::collections::BTreeMap<String, Value>, SettingsError> {
    let values = match sole_org(state) {
        Some(org) => settings::get_org_effective_settings(state, &org_ref(&org), KEYS).await?,
        None => settings::get_effective_settings(state, KEYS).await?,
    };
    Ok(values.into_iter().map(|v| (v.key.trim_start_matches(KEY_PREFIX).to_string(), v.value)).collect())
}

/// The rules in force.
pub async fn rules(state: &AppState) -> Rules {
    match stored(state).await {
        Ok(values) => {
            let mut rules = Rules::from_values(|key| values.get(key).cloned());
            rules.business &= sole_org(state).is_none();
            rules
        }
        Err(error) => {
            log::error!("sign-up settings, so sign-up is closed: {error}");
            Rules::default()
        }
    }
}

/// Is this value one the setting can hold? Says why not.
pub fn check_setting(key: &str, value: &Value) -> Result<(), String> {
    let fits = match key.strip_prefix(KEY_PREFIX) {
        Some("mode") => value.as_str().and_then(Mode::parse).is_some(),
        Some("max_businesses") => value.as_i64().is_some_and(|n| (1..=100).contains(&n)),
        Some("ways") => return crate::start_ways::parse(value).map(drop),
        _ => value.is_boolean(),
    };
    if fits { Ok(()) } else { Err("that is not a value this sign-up setting can have".into()) }
}

/// Where a request came from: the address and its network (IPv4 /24, IPv6 /48). One IPv6 home has a whole /64, so that
/// counts as one address.
pub fn places(ip: std::net::IpAddr) -> (String, String) {
    match ip.to_canonical() {
        std::net::IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            (ip.to_string(), format!("{a}.{b}.{c}"))
        }
        std::net::IpAddr::V6(ip) => {
            let s = ip.segments();
            (format!("{:x}:{:x}:{:x}:{:x}", s[0], s[1], s[2], s[3]), format!("{:x}:{:x}:{:x}", s[0], s[1], s[2]))
        }
    }
}

fn clean_email(email: &str) -> Result<String, SignUpError> {
    messaging::message::check_email(email.trim())
        .map(|email| email.to_lowercase())
        .map_err(|_| SignUpError::Invalid("Enter a valid email address.".into()))
}

fn clean_name(name: &str) -> Result<String, SignUpError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(SignUpError::Invalid("Enter your name, 100 characters at most.".into()));
    }
    Ok(name.to_string())
}

fn digits() -> String {
    use rand::RngExt;
    format!("{:06}", rand::rng().random_range(0..1_000_000))
}

/// The emailed code as stored: useless without the browser's token.
pub fn code_hash(token: &str, code: &str) -> String {
    hash(&format!("{token}:{}", code.trim()))
}

fn new_invitation_code() -> String {
    let mut bytes = [0u8; 8];
    rand::RngExt::fill(&mut rand::rng(), &mut bytes);
    let code: String = bytes.iter().map(|b| ALPHABET[(*b % 32) as usize] as char).collect();
    format!("{}-{}", &code[..4], &code[4..])
}

/// An invitation code however it was typed: spaces, dashes and small letters do not matter.
fn invitation_hash(code: &str) -> String {
    hash(&code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect::<String>())
}

/// Send one email in the background, so how long it takes tells the visitor nothing. `org_db` may be empty.
fn send_later(state: &AppState, org_db: &str, to: &str, (subject, plain, html): (String, String, String)) {
    let (state, org_db) = (state.clone(), org_db.to_string());
    let message = Message::Email { to: to.to_string(), reply_to: None, subject, text: Some(plain), html: Some(html) };
    tokio::spawn(async move {
        if let Err(error) = messaging::deliver(&state, &org_db, &message.to_payload()).await {
            log::error!("sign-up: an email was not sent: {}", error.message);
        }
    });
}

pub struct Request<'a> {
    pub name: &'a str,
    pub email: &'a str,
    pub password: &'a str,
    pub invitation: Option<&'a str>,
    pub from: Option<std::net::IpAddr>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// A code was emailed; `token` is the browser's half.
    Code { token: String },
    /// An administrator decides.
    Waiting,
    /// The account is there (or was already): sign in.
    Ready,
}

#[derive(Debug, Clone, SurrealValue)]
struct Attempt {
    id: RecordId,
    email: String,
    name: String,
    code_hash: Option<String>,
    hashed_password: Option<String>,
    confirmed: bool,
    invitation_hash: Option<String>,
}

async fn account_exists(state: &AppState, email: &str) -> Result<bool, SignUpError> {
    let found: Vec<RecordId> = state
        .core()
        .await?
        .query("SELECT VALUE id FROM users WHERE string::lowercase(email ?? '') = $email LIMIT 1;")
        .bind(("email", email.to_string()))
        .await?
        .check()?
        .take(0)?;
    Ok(!found.is_empty())
}

/// Begin. The answer is the same whether or not the address has an account; its owner is told by email.
pub async fn start(state: &AppState, request: Request<'_>) -> Result<Step, SignUpError> {
    let rules = rules(state).await;
    if rules.mode == Mode::Off {
        return Err(SignUpError::Closed);
    }
    let (name, email) = (clean_name(request.name)?, clean_email(request.email)?);
    if !PASSWORD.contains(&request.password.chars().count()) {
        return Err(SignUpError::Invalid(format!("The password must be {} to {} characters.", PASSWORD.start(), PASSWORD.end())));
    }
    let core = state.core().await?;
    let places = request.from.map(places);

    core.query(
        "DELETE sign_ups WHERE (state != 'waiting' AND date_created < time::now() - 1d) OR date_created < time::now() - 30d; \
         UPDATE sign_ups SET address = NONE, network = NONE WHERE date_created < time::now() - 1d AND network != NONE;",
    )
    .await?
    .check()?;
    let mut counted = core
        .query(
            "LET $hour = time::now() - 1h;
             RETURN count(SELECT VALUE id FROM sign_ups WHERE email = $email AND date_created > $hour);
             RETURN count(SELECT VALUE id FROM sign_ups WHERE network = $network AND address = $address AND date_created > $hour);
             RETURN count(SELECT VALUE id FROM sign_ups WHERE network = $network AND date_created > $hour);",
        )
        .bind(("email", email.clone()))
        .bind(("address", places.as_ref().map(|(address, _)| address.clone())))
        .bind(("network", places.as_ref().map(|(_, network)| network.clone())))
        .await?
        .check()?;
    let mut count = |index: usize| counted.take::<Option<i64>>(index).map(Option::unwrap_or_default);
    let (by_email, by_address, by_network) = (count(1)?, count(2)?, count(3)?);
    let crowded = rules.limit && places.is_some() && (by_address >= PER_ADDRESS || by_network >= PER_NETWORK);
    if by_email >= PER_EMAIL || crowded {
        return Err(SignUpError::Limited);
    }

    let invitation = match request.invitation.map(str::trim).filter(|code| !code.is_empty()) {
        Some(code) if rules.join => {
            let hash = invitation_hash(code);
            Some((open_invitation(state, &hash, &email).await?, hash))
        }
        Some(_) => return Err(SignUpError::Invitation),
        None if rules.mode == Mode::Invited => return Err(SignUpError::Invitation),
        None => None,
    };
    // Whose email settings to use: the organization's, or the server's own when there is none yet.
    let mail_org = sole_org(state).or_else(|| invitation.as_ref().map(|(i, _)| i.org_db.clone())).unwrap_or_default();
    if rules.confirm_email && let Err(error) = messaging::check_configured(state, &mail_org, "email").await {
        log::error!("sign-up needs email: {}", error.message);
        return Err(SignUpError::NoEmail);
    }

    let taken = account_exists(state, &email).await?;
    let hashed = aether_orm::hash_password(request.password).map_err(|e| SignUpError::Hash(e.to_string()))?;
    let (token, code) = (nexus_auth::random_id("sup_"), digits());
    let waits = rules.mode == Mode::Approval && invitation.is_none();
    let stage = match (rules.confirm_email, waits, taken) {
        (true, ..) => "code",
        (false, true, false) => "waiting",
        _ => "done",
    };
    let keep = stage != "done" && !taken;
    let mut made = core
        .query(
            "CREATE sign_ups SET token_hash = $browser, code_hash = $code, state = $state, email = $email, name = $name, \
             hashed_password = $password, invitation_hash = $invitation, address = $address, network = $network, \
             expires_at = time::now() + 15m;",
        )
        .bind(("browser", hash(&token)))
        // No code ever fits an address that already has an account.
        .bind(("code", (stage == "code" && !taken).then(|| code_hash(&token, &code))))
        .bind(("state", stage))
        .bind(("email", email.clone()))
        .bind(("name", name.clone()))
        .bind(("password", keep.then(|| hashed.clone())))
        .bind(("invitation", invitation.as_ref().map(|(_, hash)| hash.clone())))
        .bind(("address", places.as_ref().map(|(address, _)| address.clone())))
        .bind(("network", places.as_ref().map(|(_, network)| network.clone())))
        .await?
        .check()?;
    let attempt: Vec<Attempt> = made.take(0)?;

    let base = member_mail::public_base_for(state, &mail_org).await;
    if taken {
        send_later(state, &mail_org, &email, member_mail::has_account_bodies(&format!("{base}/web/login")));
    } else if rules.confirm_email {
        send_later(state, &mail_org, &email, member_mail::code_bodies(&code));
    }
    if rules.confirm_email {
        return Ok(Step::Code { token });
    }
    // Without the code step an address that has an account can be told apart by trying to sign in: the settings page says so.
    if waits {
        return Ok(Step::Waiting);
    }
    if !taken && let Some(mut attempt) = attempt.into_iter().next() {
        attempt.hashed_password = Some(hashed);
        create(state, &attempt).await?;
    }
    Ok(Step::Ready)
}

/// The person typed the emailed code. Returns the new account and the organization it is in, or `None` when an
/// administrator decides first.
pub async fn confirm(state: &AppState, token: &str, code: &str) -> Result<Option<Account>, SignUpError> {
    let rules = rules(state).await;
    if rules.mode == Mode::Off {
        return Err(SignUpError::Closed);
    }
    let core = state.core().await?;
    // The try is counted before it is looked at, so tries sent together all count.
    let found: Vec<Attempt> = core
        .query(
            "UPDATE sign_ups SET attempts += 1 \
             WHERE token_hash = $browser AND state = 'code' AND attempts < $tries AND expires_at > time::now();",
        )
        .bind(("browser", hash(token)))
        .bind(("tries", CODE_TRIES))
        .await?
        .check()?
        .take(0)?;
    let attempt = found.into_iter().next().ok_or(SignUpError::WrongCode)?;
    if attempt.code_hash.as_deref() != Some(code_hash(token, code).as_str()) {
        return Err(SignUpError::WrongCode);
    }
    match (rules.mode, &attempt.invitation_hash) {
        (_, Some(hash)) => {
            open_invitation(state, hash, &attempt.email).await?;
        }
        (Mode::Invited, None) => return Err(SignUpError::Invitation),
        _ => {}
    }
    let waits = rules.mode == Mode::Approval && attempt.invitation_hash.is_none();
    // Spent in one statement, so the code works once.
    let claimed: Vec<Attempt> = core
        .query("UPDATE $id SET state = $state, confirmed = true, code_hash = NONE, hashed_password = IF $state = 'waiting' { hashed_password } ELSE { NONE } WHERE state = 'code';")
        .bind(("id", attempt.id.clone()))
        .bind(("state", if waits { "waiting" } else { "done" }))
        .await?
        .check()?
        .take(0)?;
    if claimed.is_empty() {
        return Err(SignUpError::WrongCode);
    }
    if waits {
        return Ok(None);
    }
    create(state, &Attempt { confirmed: true, ..attempt }).await.map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub user_id: String,
    pub org_db: Option<String>,
}

/// Make the account. It has no role; only an invitation gives one.
async fn create(state: &AppState, attempt: &Attempt) -> Result<Account, SignUpError> {
    if account_exists(state, &attempt.email).await? {
        return Err(SignUpError::Taken);
    }
    let password = attempt.hashed_password.as_deref().ok_or(SignUpError::WrongCode)?;
    let user_id = match org_admin::create_account(state.databases(), &attempt.email, &attempt.name, password, attempt.confirmed).await {
        Err(OrganizationError::AccountAlreadyExists) => return Err(SignUpError::Taken),
        other => other?,
    };
    log::info!("sign-up: account {user_id} created");
    if let Some(hash) = &attempt.invitation_hash {
        let org_db = join(state, &user_id, Invited::Hash(hash)).await?;
        return Ok(Account { user_id, org_db: Some(org_db) });
    }
    let Some(org_db) = sole_org(state) else { return Ok(Account { user_id, org_db: None }) };
    org_admin::admit_user_by_id(state.databases(), &user_id, &attempt.name, &org_db).await?;
    joined(state, &org_db, &user_id, &attempt.email, None).await;
    Ok(Account { user_id, org_db: Some(org_db) })
}

/// Forget what was cached about the person and tell the plugins that listen.
async fn joined(state: &AppState, org_db: &str, user_id: &str, email: &str, inviter: Option<&str>) {
    let _ = state.cache.warm_invalidate_memberships(user_id);
    let _ = state.cache.warm_invalidate_roles(org_db, user_id);
    let Ok(org) = state.org(org_db).await else { return };
    let held = match inviter {
        Some(inviter) => roles::roles_of_cached(&state.cache, org_db, &org, inviter).await.unwrap_or_default(),
        None => Vec::new(),
    };
    crate::plugin_events::member_added(&org, org_db, user_id, email, &Value::Null, inviter.map(|id| (id, held.as_slice()))).await;
}

// ---- Requests an administrator decides on ----

#[derive(Debug, Serialize, SurrealValue)]
pub struct Waiting {
    pub id: String,
    pub name: String,
    pub email: String,
    pub confirmed: bool,
    pub asked_at: String,
}

pub async fn waiting(state: &AppState) -> Result<Vec<Waiting>, SignUpError> {
    Ok(state
        .core()
        .await?
        .query(
            "SELECT record::id(id) AS id, name, email, confirmed, <string> date_created AS asked_at, date_created \
             FROM sign_ups WHERE state = 'waiting' ORDER BY date_created LIMIT 200;",
        )
        .await?
        .check()?
        .take(0)?)
}

/// Accept or decline one request, and tell the person.
pub async fn decide(state: &AppState, id: &str, accept: bool) -> Result<(), SignUpError> {
    let core = state.core().await?;
    let found: Vec<Attempt> = core
        .query("SELECT * FROM type::record('sign_ups', $id) WHERE state = 'waiting';")
        .bind(("id", id.to_string()))
        .await?
        .check()?
        .take(0)?;
    let attempt = found.into_iter().next().ok_or(SignUpError::NotFound)?;
    let made = if accept { create(state, &attempt).await.map(|_| ()) } else { Ok(()) };
    // A request whose address got an account meanwhile can never be accepted: it goes too.
    if made.is_ok() || matches!(made, Err(SignUpError::Taken)) {
        core.query("DELETE $id;").bind(("id", attempt.id.clone())).await?.check()?;
    }
    made?;
    let org = sole_org(state).unwrap_or_default();
    let base = member_mail::public_base_for(state, &org).await;
    send_later(state, &org, &attempt.email, member_mail::decided_bodies(accept, &format!("{base}/web/login")));
    Ok(())
}

// ---- Invitations ----

#[derive(Debug, Clone, SurrealValue)]
struct Invitation {
    id: RecordId,
    org_db: String,
    email: Option<String>,
    role: Option<String>,
    invited_by: String,
}

const OPEN: &str = "accepted_at = NONE AND revoked_at = NONE AND expires_at > time::now()";

async fn open_invitation(state: &AppState, hash: &str, email: &str) -> Result<Invitation, SignUpError> {
    let found: Vec<Invitation> = state
        .core()
        .await?
        .query(format!("SELECT * FROM org_invitations WHERE code_hash = $hash AND {OPEN} AND (email = NONE OR email = $email) LIMIT 1;"))
        .bind(("hash", hash.to_string()))
        .bind(("email", email.to_string()))
        .await?
        .check()?
        .take(0)?;
    let invitation = found.into_iter().next().ok_or(SignUpError::Invitation)?;
    still_allowed(state, &invitation).await?;
    Ok(invitation)
}

/// The organization is in use, and whoever invited could still do so today.
async fn still_allowed(state: &AppState, invitation: &Invitation) -> Result<(), SignUpError> {
    match may_invite(state, &invitation.org_db, &invitation.invited_by, invitation.role.as_deref()).await {
        Ok(()) if org_name(state, &invitation.org_db).await?.is_some() => Ok(()),
        Ok(()) | Err(SignUpError::Organization(_) | SignUpError::Invalid(_)) => Err(SignUpError::Invitation),
        Err(error) => Err(error),
    }
}

/// The name of an organization in use.
pub async fn org_name(state: &AppState, org_db: &str) -> Result<Option<String>, SignUpError> {
    Ok(state
        .core()
        .await?
        .query("SELECT VALUE name FROM organizations WHERE db_name = $org AND disabled_at = NONE LIMIT 1;")
        .bind(("org", org_db.to_string()))
        .await?
        .check()?
        .take::<Vec<String>>(0)?
        .into_iter()
        .next())
}

/// Inviting takes the right to manage members, and giving a role the same rights as giving it to a member.
async fn may_invite(state: &AppState, org_db: &str, actor: &str, role: Option<&str>) -> Result<(), SignUpError> {
    let databases = state.databases();
    if !org_admin::has_permission(databases, org_db, actor, permission::MEMBERS_MANAGE).await? {
        return Err(OrganizationError::Forbidden.into());
    }
    let Some(role) = role else { return Ok(()) };
    if !org_admin::has_permission(databases, org_db, actor, permission::ROLES_MANAGE).await? {
        return Err(OrganizationError::Forbidden.into());
    }
    if role == roles::ORG_ADMIN && !org_admin::can_manage_admin_role(databases, org_db, actor).await? {
        return Err(OrganizationError::CannotManageAdminRole.into());
    }
    if !roles::all_names(&*state.org(org_db).await?).await?.iter().any(|name| name == role) {
        return Err(SignUpError::Invalid("That role does not exist here.".into()));
    }
    Ok(())
}

pub struct Invite {
    /// Shown once, to whoever made it.
    pub code: String,
    pub url: String,
    pub mail: Option<MailResult>,
}

pub async fn invite(state: &AppState, org_db: &str, actor: &str, email: Option<&str>, role: Option<&str>) -> Result<Invite, SignUpError> {
    let email = email.map(str::trim).filter(|e| !e.is_empty()).map(clean_email).transpose()?;
    let role = role.map(str::trim).filter(|r| !r.is_empty());
    may_invite(state, org_db, actor, role).await?;
    if !rules(state).await.join {
        return Err(SignUpError::Refused("Joining with an invitation is turned off in the sign-up settings.".into()));
    }
    let name = org_name(state, org_db).await?.ok_or(SignUpError::NotFound)?;
    let code = new_invitation_code();
    state
        .core()
        .await?
        .query(
            "DELETE org_invitations WHERE expires_at < time::now() - 90d; \
             CREATE org_invitations SET org_db = $org, code_hash = $hash, email = $email, role = $role, invited_by = $by, \
             expires_at = time::now() + 7d;",
        )
        .bind(("org", org_db.to_string()))
        .bind(("hash", invitation_hash(&code)))
        .bind(("email", email.clone()))
        .bind(("role", role.map(str::to_string)))
        .bind(("by", actor.to_string()))
        .await?
        .check()?;
    let base = member_mail::public_base_for(state, org_db).await;
    // After the `#`, so the code reaches neither server logs nor another site's referrer.
    let url = format!("{base}/web/register#invite={code}");
    let mail = match &email {
        Some(email) => {
            let (subject, plain, html) = member_mail::join_bodies(&name, &url, &code);
            Some(member_mail::queue_email(state, org_db, email, &subject, &plain, &html, Some(actor)).await)
        }
        None => None,
    };
    Ok(Invite { code, url, mail })
}

#[derive(Debug, Serialize, SurrealValue)]
pub struct OpenInvitation {
    pub id: String,
    pub org_db: String,
    pub organization: Option<String>,
    pub email: Option<String>,
    pub role: Option<String>,
    /// How the organization calls the role.
    pub role_label: Option<String>,
    pub invited_by: Option<String>,
    pub expires_at: String,
}

async fn listed(state: &AppState, condition: &str, value: &str) -> Result<Vec<OpenInvitation>, SignUpError> {
    let mut found: Vec<OpenInvitation> = state
        .core()
        .await?
        .query(format!(
            "SELECT record::id(id) AS id, org_db, email, role, NONE AS role_label, <string> expires_at AS expires_at, date_created, \
               array::first((SELECT VALUE name FROM organizations WHERE db_name = $parent.org_db AND disabled_at = NONE)) AS organization, \
               (SELECT VALUE display_name ?? username FROM ONLY type::record($parent.invited_by)) AS invited_by \
             FROM org_invitations WHERE {condition} AND {OPEN} ORDER BY date_created DESC LIMIT 200;"
        ))
        .bind(("value", value.to_string()))
        .await?
        .check()?
        .take(0)?;
    found.retain(|row| row.organization.is_some());
    for row in &mut found {
        let Some(role) = row.role.clone() else { continue };
        let labels: Vec<Option<String>> = state
            .org(&row.org_db)
            .await?
            .query("SELECT VALUE label FROM roles WHERE name = $role LIMIT 1;")
            .bind(("role", role.clone()))
            .await?
            .check()?
            .take(0)?;
        // A label that is a translation key reads worse than the role's own name.
        row.role_label = labels.into_iter().flatten().next().filter(|l| !l.starts_with('%')).or(Some(role));
    }
    Ok(found)
}

/// The organization's invitations nobody used yet.
pub async fn invitations(state: &AppState, org_db: &str) -> Result<Vec<OpenInvitation>, SignUpError> {
    listed(state, "org_db = $value", org_db).await
}

pub async fn revoke(state: &AppState, org_db: &str, id: &str) -> Result<(), SignUpError> {
    let done: Vec<Invitation> = state
        .core()
        .await?
        .query(format!("UPDATE type::record('org_invitations', $id) SET revoked_at = time::now() WHERE org_db = $org AND {OPEN};"))
        .bind(("id", id.to_string()))
        .bind(("org", org_db.to_string()))
        .await?
        .check()?
        .take(0)?;
    if done.is_empty() { Err(SignUpError::NotFound) } else { Ok(()) }
}

#[derive(Debug, Clone, SurrealValue)]
struct Person {
    email: Option<String>,
    username: Option<String>,
    display_name: Option<String>,
    is_email_verified: bool,
}

async fn person(state: &AppState, user_id: &str) -> Result<Person, SignUpError> {
    let found: Vec<Person> = state
        .core()
        .await?
        .query("SELECT email, username, display_name, is_email_verified FROM type::record($user) WHERE is_active = true;")
        .bind(("user", user_id.to_string()))
        .await?
        .check()?
        .take(0)?;
    found.into_iter().next().ok_or(SignUpError::NotFound)
}

/// The invitations sent to this person's own address. Only a confirmed address says whose they are.
pub async fn my_invitations(state: &AppState, user_id: &str) -> Result<Vec<OpenInvitation>, SignUpError> {
    if !rules(state).await.join {
        return Ok(Vec::new());
    }
    match person(state, user_id).await? {
        Person { email: Some(email), is_email_verified: true, .. } => listed(state, "email = $value", &email.to_lowercase()).await,
        _ => Ok(Vec::new()),
    }
}

/// How a person names an invitation.
pub enum Invited<'a> {
    /// The code they were given.
    Code(&'a str),
    /// One of [`my_invitations`].
    Listed(&'a str),
    Hash(&'a str),
}

/// Use an invitation: the person becomes a member and gets its role, nothing else. Returns the organization.
pub async fn join(state: &AppState, user_id: &str, invited: Invited<'_>) -> Result<String, SignUpError> {
    if !rules(state).await.join {
        return Err(SignUpError::Closed);
    }
    let person = person(state, user_id).await?;
    let email = person.email.as_deref().unwrap_or_default().to_lowercase();
    let core = state.core().await?;
    let invitation = match invited {
        Invited::Code(code) => open_invitation(state, &invitation_hash(code), &email).await?,
        Invited::Hash(hash) => open_invitation(state, hash, &email).await?,
        Invited::Listed(id) => {
            let found: Vec<Invitation> = core
                .query(format!("SELECT * FROM type::record('org_invitations', $id) WHERE email = $email AND {OPEN};"))
                .bind(("id", id.to_string()))
                .bind(("email", email.clone()))
                .await?
                .check()?
                .take(0)?;
            let found = found.into_iter().next().filter(|_| person.is_email_verified).ok_or(SignUpError::Invitation)?;
            still_allowed(state, &found).await?;
            found
        }
    };
    let org_db = invitation.org_db.clone();

    let member = crate::access::organizations::membership_db_names(state, user_id).await?.contains(&org_db);
    if member {
        let active: Vec<bool> = state
            .org(&org_db)
            .await?
            .query("SELECT VALUE is_active FROM org_users WHERE core_user_id = $user AND deleted_at = NONE LIMIT 1;")
            .bind(("user", user_id.to_string()))
            .await?
            .check()?
            .take(0)?;
        if active.first() == Some(&false) {
            return Err(SignUpError::Refused("An administrator turned off your access to this organization.".into()));
        }
        if invitation.role.is_none() {
            return Err(SignUpError::Refused("You are already in this organization.".into()));
        }
    }

    let claimed: Vec<Invitation> = core
        .query(format!("UPDATE $id SET accepted_at = time::now(), accepted_by = $user WHERE {OPEN};"))
        .bind(("id", invitation.id.clone()))
        .bind(("user", user_id.to_string()))
        .await?
        .check()?
        .take(0)?;
    if claimed.is_empty() {
        return Err(SignUpError::Invitation);
    }
    let placed: Result<(), OrganizationError> = async {
        if !member {
            let name = person.display_name.as_deref().or(person.username.as_deref()).unwrap_or(&email);
            org_admin::admit_user_by_id(state.databases(), user_id, name, &org_db).await?;
        }
        if let Some(role) = &invitation.role {
            // `still_allowed` checked that the inviter may give this one.
            org_admin::grant_member_role(state.databases(), &org_db, user_id, role, true).await?;
        }
        Ok(())
    }
    .await;
    if let Err(error) = placed {
        core.query("UPDATE $id SET accepted_at = NONE, accepted_by = NONE;").bind(("id", invitation.id.clone())).await?.check()?;
        return Err(error.into());
    }
    log::info!("sign-up: {user_id} joined `{org_db}` with invitation {}", invitation.id.to_sql());
    joined(state, &org_db, user_id, &email, Some(&invitation.invited_by)).await;
    Ok(org_db)
}

/// The signed-in person, when they are in no organization and the server lets them join or start one.
pub async fn newcomer(state: &AppState, headers: &axum::http::HeaderMap) -> Result<Option<String>, surrealdb::Error> {
    let jar = axum_extra::extract::CookieJar::from_headers(headers);
    let Some(token) = jar.get(crate::access::identity::SESSION_COOKIE) else { return Ok(None) };
    let core = state.core().await?;
    let Ok(Some(found)) = crate::session_cache::session_from_token(&state.cache, &core, token.value()).await else { return Ok(None) };
    let user = record_id_string(&found.user.id);
    if !found.user.is_active || !crate::access::organizations::membership_db_names(state, &user).await?.is_empty() {
        return Ok(None);
    }
    Ok((!rules(state).await.choices().is_empty()).then_some(user))
}

/// Who decides about sign-up: the one organization's owner and administrators, or super users where there are many.
pub async fn decides(state: &AppState, user: &RecordId, is_super_user: bool) -> Result<bool, SignUpError> {
    match sole_org(state) {
        Some(org) => Ok(org_admin::can_manage_admin_role(state.databases(), &org, &record_id_string(user)).await?),
        None => Ok(is_super_user),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anything_not_plainly_open_is_closed_and_anything_not_plainly_unprotected_is_protected() {
        let none = Rules::from_values(|_| None);
        assert_eq!(none.mode, Mode::Off);
        assert!(none.confirm_email && none.limit && !none.join && !none.business && none.public().is_none());
        let odd = Rules::from_values(|key| Some(json!(if key == "mode" { "OPEN" } else { "true" })));
        assert_eq!(odd.mode, Mode::Off);
        // Switches left on while sign-up is off open nothing.
        let off = Rules::from_values(|key| Some(if key == "mode" { json!("off") } else { json!(true) }));
        assert!(!off.join && !off.business && off.choices().is_empty());
        let invited = Rules::from_values(|key| (key == "mode").then(|| json!("invited")));
        assert_eq!(invited.choices(), ["join"]);
    }

    #[test]
    fn one_home_is_one_address_and_neighbours_share_a_network() {
        let at = |ip: &str| places(ip.parse().unwrap());
        assert_eq!(at("10.1.2.3"), ("10.1.2.3".into(), "10.1.2".into()));
        assert_eq!(at("::ffff:10.1.2.3"), at("10.1.2.3"));
        assert_eq!(at("2001:db8:1:2::9"), at("2001:db8:1:2:ffff::1"));
        assert_eq!(at("2001:db8:1:3::9").1, at("2001:db8:1:2::1").1);
        assert_ne!(at("2001:db8:1:3::9").0, at("2001:db8:1:2::1").0);
    }

    #[test]
    fn an_invitation_code_is_read_however_it_was_typed() {
        let code = new_invitation_code();
        assert_eq!(code.len(), 9);
        assert_eq!(invitation_hash(&code), invitation_hash(&format!(" {} ", code.to_lowercase().replace('-', " "))));
        assert_ne!(invitation_hash(&code), invitation_hash(&new_invitation_code()));
    }
}
