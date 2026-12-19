//! All of the core crate's integration tests, built and linked as one program.
//! Run one file's tests with `cargo test -p aether_core --test it <file>::`.

mod api_tokens;
mod approvals;
mod audit_chain;
mod automation_runs;
mod automation_scopes;
mod chatter_store;
mod data_models;
mod export_run;
mod host_db_audit;
mod manuals;
mod nexus_auth;
mod notifications;
mod org_admin;
mod plugin_docs;
mod plugin_revisions;
mod roles;
mod scheduler;
mod schema_status;
mod scope_jobs;
mod scope_owned;
mod settings_levels;
mod sign_in_challenge;
mod tenant_scopes;
mod webhook_commands;

/// Migrations must not run against the database at the same time, whichever file a test is in.
static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
