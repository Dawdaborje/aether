use aether_core::config_manager::{
    models::{AetherConfig, DatabaseConfig},
    services::{ConfigOverrides, load_config},
};
use std::{env, path::PathBuf, sync::LazyLock};
use surrealdb::{
    Surreal,
    engine::any::Any as SurrealClient,
    opt::auth::Root,
};

use super::args::Args;

static DB: LazyLock<Surreal<SurrealClient>> = LazyLock::new(Surreal::init);

pub struct DbContext {
    pub config: AetherConfig,
    /// Absolute path of the config file when one was used.
    pub config_path: Option<PathBuf>,
    pub db: &'static Surreal<SurrealClient>,
    /// The same connection through the session pool: use this instead of switching `db` by hand.
    pub databases: aether_core::databases::Databases,
}

/// Load the configuration and connect to SurrealDB.
///
/// Nothing is assumed: the connection details and `app_dir` must come from the
/// config file or from flags. Anything missing is reported together, naming the
/// key to set and the flag that can supply it.
pub async fn get_prerequisites(args: &Args) -> Result<DbContext, String> {
    let config_file = resolve_config_file(args)?;
    let overrides = ConfigOverrides {
        app_dir: args
            .app_dir
            .as_deref()
            .map(|raw| absolute_from_cwd(raw, "--app-dir"))
            .transpose()?,
        db_path: args.db_path.clone(),
        db_host: args.db_host.clone(),
        db_port: args.db_port,
        db_user: args.db_user.clone(),
        db_password: args.db_password.clone(),
        dev_mode: args.dev_mode,
    };
    let mut configuration = load_config(config_file.as_deref(), &overrides)
        .map_err(|err| format!("Failed to load configuration: {err}"))?;
    if let Some(media_dir) = &args.media_dir {
        configuration
            .media
            .override_local_dir(absolute_from_cwd(media_dir, "--media-dir")?)?;
    }

    let db_config = configuration
        .database
        .clone()
        .ok_or_else(|| "Failed to load configuration: the [database] section is missing".to_string())?;
    let db = connect(&db_config).await?;

    let databases = aether_core::databases::Databases::new(db.clone(), "");
    Ok(DbContext {
        config: configuration,
        config_path: config_file.map(PathBuf::from),
        db,
        databases,
    })
}

/// Resolve a CLI path flag against the current directory.
fn absolute_from_cwd(raw: &str, flag: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        return Ok(path);
    }
    env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|err| format!("Failed to resolve {flag}: {err}"))
}

/// Directories used to resolve bare workspace names for `--load-plugins`
/// (the current directory, and the config file's directory when there is one).
pub fn load_search_roots(args: &Args) -> Result<Vec<PathBuf>, String> {
    let cwd =
        env::current_dir().map_err(|err| format!("Failed to get current directory: {err}"))?;
    let mut roots = vec![cwd.clone()];
    if let Some(config_file) = resolve_config_file(args)?
        && let Some(parent) = PathBuf::from(config_file).parent()
    {
        let parent = parent.to_path_buf();
        if parent != cwd {
            roots.push(parent);
        }
    }
    Ok(roots)
}

/// The config file to use: `--config-file`, else `./aether.toml` when it exists.
/// `None` means there is no file, which the loader reports unless flags cover
/// every required setting.
pub(crate) fn resolve_config_file(args: &Args) -> Result<Option<String>, String> {
    let current_dir =
        env::current_dir().map_err(|err| format!("Failed to get current directory: {err}"))?;
    let configured_path = args.config_file.as_ref().map(PathBuf::from);
    let path = configured_path.or_else(|| {
        let default_path = current_dir.join("aether.toml");
        default_path.is_file().then_some(default_path)
    });
    let Some(path) = path else {
        return Ok(None);
    };
    let absolute_path = if path.is_absolute() {
        path
    } else {
        current_dir.join(path)
    };
    let full_path = absolute_path.canonicalize().unwrap_or(absolute_path);

    log::info!("Using configuration file: {}", full_path.display());
    Ok(Some(full_path.to_string_lossy().into_owned()))
}

/// SurrealKV refuses a folder another process holds; say so plainly, else keep `message`.
fn in_use_or(path: &std::path::Path, message: String) -> String {
    if message.contains("already locked") {
        format!(
            "The embedded database at {} is in use by a running Aether. Stop it first, or use an external SurrealDB.",
            path.display()
        )
    } else {
        message
    }
}

/// Connect to the embedded database when `path` is set, else to the server with exactly the configured details.
async fn connect(db_config: &DatabaseConfig) -> Result<&'static Surreal<SurrealClient>, String> {
    if let Some(path) = &db_config.path {
        let endpoint = if path.as_os_str() == "memory" {
            log::info!("Using embedded SurrealDB in memory");
            "mem://".to_string()
        } else {
            std::fs::create_dir_all(path).map_err(|err| {
                format!("Failed to create the embedded database folder {}: {err}", path.display())
            })?;
            log::info!("Using embedded SurrealDB at {}", path.display());
            format!("surrealkv://{}", path.display())
        };
        // The embedded engine runs without authentication, so there is no sign-in.
        DB.connect(endpoint)
            .await
            .map_err(|err| in_use_or(path, format!("Failed to open the embedded database at {}: {err}", path.display())))?;
        return Ok(&*DB);
    }
    let addr = format!("{}:{}", db_config.host, db_config.port);
    log::info!("Connecting to SurrealDB: ws://{addr}");

    DB.connect(format!("ws://{addr}")).await.map_err(|err| {
        format!(
            "Failed to connect to SurrealDB at ws://{addr}: {err}\nIs SurrealDB running there? The address comes from `host` and `port` under [database] (or --db-host / --db-port)."
        )
    })?;
    DB.signin(Root {
        username: db_config.user.clone(),
        password: db_config.password.clone(),
    })
    .await
    .map_err(|err| {
        format!(
            "Failed to sign in to SurrealDB at ws://{addr} as `{}`: {err}\nCheck `user` and `password` under [database] (or --db-user / --db-password).",
            db_config.user
        )
    })?;
    log::info!("Connected to SurrealDB");

    Ok(&*DB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_second_open_of_the_same_folder_says_it_is_in_use() -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("aether_lock_{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let _first = surrealdb::engine::any::connect(format!("surrealkv://{}", folder.display())).await?;
        let second = surrealdb::engine::any::connect(format!("surrealkv://{}", folder.display())).await;
        let message = second.err().map(|e| in_use_or(&folder, e.to_string())).ok_or("opened twice")?;
        assert!(message.contains("is in use by a running Aether"), "{message}");
        let _ = std::fs::remove_dir_all(folder);
        Ok(())
    }

    #[tokio::test]
    async fn an_embedded_database_round_trips_a_record() -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("aether_embedded_{}", std::process::id()));
        let config = DatabaseConfig { path: Some(folder.clone()), ..DatabaseConfig::default() };
        let db = connect(&config).await?;
        db.use_ns("t").use_db("t").await?;
        db.query("CREATE note:one SET text = 'hi'").await?.check()?;
        let text: Option<String> = db.query("SELECT VALUE text FROM ONLY note:one").await?.take(0)?;
        assert_eq!(text.as_deref(), Some("hi"));
        // Shutdown ends the session this way; it must be harmless without a sign-in.
        db.invalidate().await?;
        let _ = std::fs::remove_dir_all(folder);
        Ok(())
    }
}
