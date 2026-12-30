// Modules that depend on nothing else in this crate live in `aether_core_base` and are
// re-exported here so every `crate::<module>` and `aether_core::<module>` path still works.
pub use aether_core_base::{
    app_dir, cache, company_context, company_db, data_model, databases, error_pages, magic_link, media_image, org_admin, org_storage, roles,
    request_stats, secrets, services, session_cache, super_users, user_avatar,
};

pub use aether_kernel::{kernel, plugin_events};

pub mod access;
pub mod application;
pub mod bridges;
pub mod chatter;
pub mod mail;
pub mod manuals_api;
pub mod config_manager;
pub mod media;
pub mod media_api;
pub mod bridge_credentials;
pub mod delete_account;
pub mod export;
pub mod import;
pub mod edge;
pub mod inbound;
pub mod webhooks;
pub mod webhooks_api;
pub mod report_job;
pub mod media_cleanup;
pub mod member_mail;
pub mod messaging;
pub mod ai_jobs;
pub mod approvals;
pub mod automation;
pub mod ocr_jobs;
pub mod notifications;
pub mod overlay_store;
pub mod pages_api;
pub mod system_screens;
pub mod plugin_files;
pub mod plugin_manager;
pub mod request_log;
pub mod scheduler;
pub mod realtime;
pub mod sfu;
pub mod sign_up;
pub mod start_ways;
pub mod state;
pub mod tenancy;
