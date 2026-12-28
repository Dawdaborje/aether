use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use surrealdb::Surreal;

use crate::access::audit::AuditContext;
use crate::notifications::NotificationHub;

/// Per-model access granted to a plugin (from `access_models` / plugin.toml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelGrant {
    /// Logical model name plugins use (e.g. `partner`).
    pub name: String,
    /// Physical Surreal table (e.g. `base_partner`). Defaults to `name` when unset.
    pub table: String,
    pub can_read: bool,
    pub can_write: bool,
    /// How the model's fields are stored; none for a grant made without a model definition.
    #[serde(skip)]
    pub schema: Option<std::sync::Arc<crate::data_model::ModelSchema>>,
    /// Who may see and change which records and fields; none: nothing beyond the grant.
    #[serde(skip)]
    pub rules: Option<std::sync::Arc<crate::data_model::RuleSet>>,
    /// A read the caller makes as themselves: the model's rules name roles of the plugin that
    /// owns the model (not of the calling plugin), and a `via:` marker earned by going through
    /// plugin functions opens nothing. Set for models reached through `"*"` in
    /// `optional_dependencies`, so a reporting plugin never shows what the person could not open.
    #[serde(skip)]
    pub direct: bool,
}

impl ModelGrant {
    pub fn from_access(name: &str, permissions: &[String], table: Option<&str>) -> Self {
        let perms: HashSet<_> = permissions.iter().map(|p| p.to_lowercase()).collect();
        Self {
            name: name.to_string(),
            table: table.unwrap_or(name).to_string(),
            can_read: perms.contains("read") || perms.is_empty(),
            can_write: perms.contains("write")
                || perms.contains("create")
                || perms.contains("update")
                || perms.contains("delete"),
            schema: None,
            rules: None,
            direct: false,
        }
    }

    /// The plugin whose roles the model's rules name: the model's own plugin for a `direct`
    /// grant (`plugin.model`), else the calling plugin.
    pub fn rule_owner<'a>(&'a self, caller: &'a str) -> &'a str {
        if self.direct {
            self.name.split_once('.').map_or(caller, |(plugin, _)| plugin)
        } else {
            caller
        }
    }

    /// Build the model allowlist from a plugin manifest's `access_models`.
    pub fn map_from_access(
        access: &[crate::plugin_manager::models::plugin_def::AccessModelDef],
    ) -> HashMap<String, ModelGrant> {
        access
            .iter()
            .map(|m| {
                let grant = Self::from_access(&m.name, &m.permissions, None);
                (m.name.clone(), grant)
            })
            .collect()
    }
}

/// Which SurrealDB namespace and database a plugin invocation works in
/// (always an organization's database).
#[derive(Debug, Clone)]
pub struct DbScope {
    pub namespace: String,
    pub database: String,
}

impl DbScope {
    pub fn new(namespace: impl Into<String>, database: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            database: database.into(),
        }
    }
}

/// Who is calling which plugin function, for the audit trail.
#[derive(Debug, Clone)]
pub struct CallInfo {
    pub audit: AuditContext,
    pub function: String,
}

impl CallInfo {
    pub fn new(audit: AuditContext, function: impl Into<String>) -> Self {
        Self {
            audit,
            function: function.into(),
        }
    }
}

/// Runs another plugin's function for `plugins::call`. The kernel supplies it per call, already
/// holding the original caller's identity: the called plugin runs as that same actor, under its
/// own capabilities and model grants, so a call can never gain access the caller did not have.
#[async_trait::async_trait]
pub trait PluginCaller: Send + Sync {
    /// `trail` lists the `plugin.function` calls that led here, the current one last.
    async fn call(
        &self,
        plugin: &str,
        function: &str,
        payload: serde_json::Value,
        trail: Vec<String>,
    ) -> Result<serde_json::Value, super::error::HostError>;

    /// [`Self::call`] as a dry run (see [`PluginHostContext::dry_run`]): the called function's writes
    /// are taken back and it has no effect outside the database. A caller that cannot do this refuses,
    /// so a dry run never becomes a real call.
    async fn call_dry(
        &self,
        plugin: &str,
        function: &str,
        _payload: serde_json::Value,
        _trail: Vec<String>,
    ) -> Result<serde_json::Value, super::error::HostError> {
        Err(super::error::HostError::Message(format!("`{plugin}.{function}` cannot be called in a dry run here")))
    }

    /// Whether `plugin` is installed and enabled for the organization of this call. The default
    /// (no organization to ask) is no.
    async fn available(&self, _plugin: &str) -> bool {
        false
    }

    /// The companies (or other working scope) the caller may work in, as the scope's provider answers. `None` when no
    /// plugin provides one, or there is no organization to ask.
    async fn working_choices(&self) -> Option<Vec<crate::company_context::CompanyChoice>> {
        None
    }

    /// The plugins installed and enabled for this call's organization, as `{ name, label, scope, working_scope, dependencies }`
    /// (`scope` is the provided scope the plugin keeps its data in, or null; `working_scope` the one it provides). Empty where there is no organization.
    async fn installed(&self) -> Vec<serde_json::Value> {
        Vec::new()
    }

    /// `i18n::t`: the text of `key` in `plugin`'s catalogs, in the caller's language or in `locale`
    /// when one is named. `None` when this call has no catalogs to ask (a background job).
    async fn translate(
        &self,
        _plugin: &str,
        _key: &str,
        _params: &serde_json::Map<String, serde_json::Value>,
        _locale: Option<&str>,
    ) -> Option<String> {
        None
    }
}

/// Defaults for jobs, from the settings of the organization the job is for.
#[derive(Debug, Clone, Copy)]
pub struct JobDefaults {
    pub max_attempts: i64,
    pub backoff_secs: i64,
}

/// What `scheduler::*` and `communication::send` need from the rest of the kernel.
#[async_trait::async_trait]
pub trait SchedulerHandle: Send + Sync {
    /// Work was added to the organization's queue: make the scheduler look now.
    fn wake(&self, org: &str);
    /// A plugin's schedules changed.
    fn reload(&self);
    /// Attempts and retry delay for a job that does not say.
    async fn defaults(&self, org: &str) -> JobDefaults;
    /// Why a message of this type cannot be sent in this organization (no provider chosen, or
    /// its settings incomplete), or `Ok` when it can.
    async fn check_messaging(&self, org: &str, kind: &str) -> Result<(), String>;
    /// `automation::run` and `automation::simulate`, which need the plugin that owns the record.
    async fn automation(
        &self,
        _org: &str,
        _user: &str,
        _command: &str,
        _payload: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        Err("automations are not available here".into())
    }
    /// `approval::*`, as the person `user`: the last approval makes the move, which needs the plugin that owns the record.
    async fn approval(
        &self,
        _org: &str,
        _user: &str,
        _command: &str,
        _payload: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        Err("approvals are not available here".into())
    }
}

/// Calls a bridge on a plugin's behalf, with the organization's settings and credentials.
#[async_trait::async_trait]
pub trait BridgeHandle: Send + Sync {
    async fn call(
        &self,
        org: &str,
        bridge: &str,
        action: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, aether_communication::SendError>;

    /// Calls a bridge that only the kernel's own commands use (the document-parsing engines): never a
    /// plugin directly, so it needs no entry in a plugin's `bridges`. Not available unless overridden.
    async fn call_internal(
        &self,
        _org: &str,
        bridge: &str,
        _action: &str,
        _params: serde_json::Value,
    ) -> Result<serde_json::Value, aether_communication::SendError> {
        Err(aether_communication::SendError::permanent(format!(
            "`{bridge}` is not available here"
        )))
    }
}

/// Reads and publishes the organization's overlays for `overlay::*`. The kernel's HTTP layer
/// provides it, so the commands check, version and cache exactly as the editor does.
#[async_trait::async_trait]
pub trait OverlayHandle: Send + Sync {
    /// The published, active overlays of the page declared at `page`.
    async fn get(&self, org: &str, page: &str) -> Result<serde_json::Value, String>;
    /// Check `document` (or, when absent, the overlay's draft) and publish it as a new version,
    /// for `actor` (`users:…` or a system name) in request `request_id`.
    async fn apply(
        &self,
        org: &str,
        actor: &crate::access::audit::Actor,
        request_id: &str,
        overlay: &str,
        document: Option<serde_json::Value>,
        reason: Option<String>,
    ) -> Result<serde_json::Value, String>;
    /// Publish version `version` of the overlay again (0: no changes).
    async fn revert(
        &self,
        org: &str,
        actor: &crate::access::audit::Actor,
        request_id: &str,
        overlay: &str,
        version: i64,
        reason: Option<String>,
    ) -> Result<serde_json::Value, String>;
}

/// Kernel services a plugin reaches through host commands. They are handed in already scoped
/// to the organization of the call, so a command never has to pick the scope itself.
#[derive(Clone)]
pub struct HostServices {
    /// The application cache. Keys are namespaced per organization and plugin by the commands.
    pub cache: crate::cache::Cache,
    /// The organization's media storage (every key already lives under `orgs/<organization>/`).
    pub media: std::sync::Arc<dyn aether_storage::MediaBackend>,
    /// The job scheduler; absent where background work is not available.
    pub scheduler: Option<std::sync::Arc<dyn SchedulerHandle>>,
    /// The plugin's folder on disk for this organization, for `fs::*`.
    pub files_root: Option<std::path::PathBuf>,
    /// Where the plugin's installed files are and its installed version, for the templates in `documents/`.
    pub package: Option<(crate::app_dir::AppDir, String)>,
    /// The bridges plugins call with `bridge::call`.
    pub bridges: Option<std::sync::Arc<dyn BridgeHandle>>,
    /// Core database session for host tables that live outside the org (e.g. magic links).
    pub core: Option<crate::databases::Db>,
    /// Public site origin for links in email (`http://localhost:5173`). Empty when unknown.
    pub public_base: String,
    /// The database sessions, for host commands that reach core and an organization.
    pub databases: Option<crate::databases::Databases>,
    /// The organization's overlays, for `overlay::*`; absent where the HTTP layer is not running.
    pub overlays: Option<std::sync::Arc<dyn OverlayHandle>>,
    /// Encrypts the secrets a command stores (webhook signing secrets); absent without a key.
    pub secrets: Option<crate::secrets::SecretBox>,
}

/// Execution context for one plugin invocation.
#[derive(Clone)]
pub struct PluginHostContext {
    pub plugin_name: String,
    pub granted_capabilities: HashSet<String>,
    pub models: HashMap<String, ModelGrant>,
    pub namespace: String,
    pub database: String,
    /// The organization database's session (shared; never switched).
    pub db: crate::databases::Db,
    pub notifications: NotificationHub,
    /// Who is calling and for which request; every database access is
    /// recorded against it.
    pub audit: AuditContext,
    /// The plugin function being run.
    pub function: String,
    /// Cache and storage; commands that need them fail with a clear error when absent.
    pub services: Option<HostServices>,
    /// Hosts `http::request` may call (`http_hosts` in plugin.toml). Empty: none.
    pub http_hosts: Vec<String>,
    /// Plugins this one may call with `plugins::call` (`dependencies` in plugin.toml).
    pub dependencies: Vec<String>,
    /// The `plugin.function` calls that led to this one, this call last.
    pub call_trail: Vec<String>,
    /// Runs other plugins' functions; absent when the call cannot make plugin calls.
    pub caller: Option<std::sync::Arc<dyn PluginCaller>>,
    /// How many event handlers in a row led to this call (0 for a call that is not an event handler).
    pub event_depth: u32,
    /// The events this plugin emits that webhooks may send (`webhook` in `[[events]]`), by short name,
    /// with the payload fields that may leave.
    pub webhook_events: std::collections::HashMap<String, Vec<String>>,
    /// Whether the plugin declared `[media_guard]`: only then may it guard files (`media::protect`).
    pub has_media_guard: bool,
    /// The live topics this plugin declared (`[[realtime]]`); `realtime::` commands reach only these.
    pub realtime_topics: Vec<crate::plugin_manager::models::plugin_def::PluginRealtimeDef>,
    /// The mail aliases this plugin declared (`[[mail_routes]]`); `mail::routes` and `mail::assign` reach only these.
    pub mail_routes: Vec<crate::plugin_manager::models::plugin_def::PluginMailRouteDef>,
    /// The meeting rooms this plugin declared (`[[sfu]]`); `sfu::` commands reach only these.
    pub sfu_rooms: Vec<crate::plugin_manager::models::plugin_def::PluginSfuDef>,
    /// Every write is run as it would be and then taken back: it is checked by the database, its rules
    /// and its checks, and nothing is kept (not the record, not its audit row, not its history). Used by
    /// the importer's dry run.
    pub dry_run: bool,
    /// The bridges this plugin may call (`bridges` in plugin.toml).
    pub bridge_names: Vec<String>,
    /// Record and field rules are not applied to this call: the kernel's own jobs, and the small
    /// functions that answer a rule's variables (they would otherwise need the rules they feed).
    pub bypass_rules: bool,
    /// The caller's roles, read once per call when a rule needs them.
    pub roles_cache: std::sync::Arc<tokio::sync::OnceCell<Vec<String>>>,
    /// The tables installed automations watch, read once per call that writes.
    pub automated: std::sync::Arc<tokio::sync::OnceCell<HashSet<String>>>,
    /// Record access an administrator gave the caller's custom roles, read once per call.
    pub role_grants_cache: std::sync::Arc<tokio::sync::OnceCell<Vec<crate::roles::RoleGrant>>>,
    /// Answers to rule variables for the whole request, shared by the plugins it calls.
    pub rule_cache: crate::access::RuleCache,
    /// When the caller's browser session last gave its second factor; none for jobs, events and API tokens.
    pub mfa_at_unix: Option<i64>,
    /// The caller is a person in a browser who has a second factor to be asked for.
    pub has_factor: bool,
}

/// Where a request notes that something in it was refused for want of a recent factor, so the reply can ask for one.
/// The value says whether the person has a factor to give.
pub const STEP_UP_WANTED: &str = "step_up.wanted";

impl PluginHostContext {
    pub fn new(
        plugin_name: impl Into<String>,
        granted: HashSet<String>,
        models: HashMap<String, ModelGrant>,
        db: crate::databases::Db,
        scope: DbScope,
        notifications: NotificationHub,
        call: CallInfo,
    ) -> Self {
        Self {
            plugin_name: plugin_name.into(),
            granted_capabilities: granted,
            models,
            namespace: scope.namespace,
            database: scope.database,
            db,
            notifications,
            audit: call.audit,
            function: call.function,
            services: None,
            http_hosts: Vec::new(),
            dependencies: Vec::new(),
            call_trail: Vec::new(),
            caller: None,
            event_depth: 0,
            webhook_events: std::collections::HashMap::new(),
            realtime_topics: Vec::new(),
            mail_routes: Vec::new(),
            sfu_rooms: Vec::new(),
            has_media_guard: false,
            dry_run: false,
            bridge_names: Vec::new(),
            bypass_rules: false,
            roles_cache: std::sync::Arc::default(),
            automated: std::sync::Arc::default(),
            role_grants_cache: std::sync::Arc::default(),
            rule_cache: Default::default(),
            mfa_at_unix: None,
            has_factor: false,
        }
    }

    /// What the caller's session knows about their second factor.
    #[must_use]
    pub fn with_factor(mut self, mfa_at_unix: Option<i64>, has_factor: bool) -> Self {
        self.mfa_at_unix = mfa_at_unix;
        self.has_factor = has_factor;
        self
    }

    /// Refuse unless the caller gave their factor within `max_age_secs`. A job or a token never has.
    pub fn require_recent_mfa(&self, max_age_secs: i64) -> Result<(), crate::kernel::HostError> {
        use crate::access::{mfa, nexus_store::unix_now};
        if mfa::is_recent(self.mfa_at_unix, max_age_secs, unix_now() as i64) {
            return Ok(());
        }
        self.rule_cache.set(STEP_UP_WANTED, serde_json::Value::Bool(self.has_factor));
        Err(crate::kernel::HostError::StepUp { enrolled: self.has_factor })
    }

    /// [`Self::require_recent_mfa`] for the kernel's own sensitive commands: asked only of a person who has a factor.
    pub fn require_recent_factor(&self) -> Result<(), crate::kernel::HostError> {
        if !self.has_factor {
            return Ok(());
        }
        self.require_recent_mfa(crate::access::mfa::RECENT_MFA_SECS)
    }

    /// Say whether the rules apply to this call, and share the request's answers to rule variables.
    #[must_use]
    pub fn with_rules(mut self, bypass: bool, cache: crate::access::RuleCache) -> Self {
        self.bypass_rules = bypass;
        self.rule_cache = cache;
        self
    }

    /// Give the call access to the kernel's cache and storage.
    #[must_use]
    pub fn with_services(mut self, services: HostServices) -> Self {
        self.services = Some(services);
        self
    }

    /// Allow `http::request` to the hosts the plugin declared.
    #[must_use]
    pub fn with_http_hosts(mut self, hosts: Vec<String>) -> Self {
        self.http_hosts = hosts;
        self
    }

    /// Allow `bridge::call` to the bridges the plugin declared.
    #[must_use]
    pub fn with_bridges(mut self, names: Vec<String>) -> Self {
        self.bridge_names = names;
        self
    }

    /// Take back every write this call makes (see [`Self::dry_run`]).
    #[must_use]
    pub fn with_dry_run(mut self) -> Self {
        self.dry_run = true;
        self
    }

    /// The events webhooks may send, from the plugin's manifest.
    #[must_use]
    pub fn with_webhook_events(mut self, events: std::collections::HashMap<String, Vec<String>>) -> Self {
        self.webhook_events = events;
        self
    }

    /// Whether the plugin declared `[media_guard]`.
    #[must_use]
    pub fn with_media_guard(mut self, declared: bool) -> Self {
        self.has_media_guard = declared;
        self
    }

    /// The live topics the plugin declared.
    #[must_use]
    pub fn with_mail_routes(mut self, routes: Vec<crate::plugin_manager::models::plugin_def::PluginMailRouteDef>) -> Self {
        self.mail_routes = routes;
        self
    }

    pub fn with_realtime_topics(mut self, topics: Vec<crate::plugin_manager::models::plugin_def::PluginRealtimeDef>) -> Self {
        self.realtime_topics = topics;
        self
    }

    /// The meeting rooms the plugin declared.
    #[must_use]
    pub fn with_sfu_rooms(mut self, rooms: Vec<crate::plugin_manager::models::plugin_def::PluginSfuDef>) -> Self {
        self.sfu_rooms = rooms;
        self
    }

    /// Mark the call as an event handler `depth` handlers deep, so events it emits are limited.
    #[must_use]
    pub fn with_event_depth(mut self, depth: u32) -> Self {
        self.event_depth = depth;
        self
    }

    /// Allow `plugins::call`: to the plugin's declared dependencies, through `caller`.
    #[must_use]
    pub fn with_plugin_calls(
        mut self,
        dependencies: Vec<String>,
        trail: Vec<String>,
        caller: std::sync::Arc<dyn PluginCaller>,
    ) -> Self {
        self.dependencies = dependencies;
        self.call_trail = trail;
        self.caller = Some(caller);
        self
    }

    pub fn services(&self) -> Result<&HostServices, super::error::HostError> {
        self.services.as_ref().ok_or_else(|| {
            super::error::HostError::Message("this call has no cache or storage attached".into())
        })
    }

    pub fn require_cap(
        &self,
        key: &str,
    ) -> Result<(), aether_security::capabilities::CapabilityError> {
        aether_security::capabilities::require_capability(&self.granted_capabilities, key)
    }

    pub fn model(&self, name: &str) -> Option<&ModelGrant> {
        self.models.get(name)
    }
}

#[cfg(test)]
mod grant_tests {
    use super::ModelGrant;

    fn grant(name: &str, direct: bool) -> ModelGrant {
        let mut grant = ModelGrant::from_access(name, &["read".to_string()], None);
        grant.direct = direct;
        grant
    }

    #[test]
    fn a_direct_read_is_judged_by_the_roles_of_the_models_own_plugin() {
        assert_eq!(grant("crm_deal.deal", true).rule_owner("prism"), "crm_deal");
    }

    #[test]
    fn any_other_grant_is_judged_as_the_calling_plugin() {
        assert_eq!(grant("crm_deal.deal", false).rule_owner("prism"), "prism");
        assert_eq!(grant("note", true).rule_owner("notes"), "notes");
    }
}
