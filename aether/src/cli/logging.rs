//! Process logging: stderr and/or a file under `app_dir` / CLI overrides.

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    str::FromStr,
};

use aether_core::config_manager::services::peek_logging;
use log::LevelFilter;

use super::args::Args;

/// Where log lines go after `init_logger`.
#[derive(Debug, Clone)]
pub struct LogDestination {
    /// Append target; `None` means stderr only.
    pub file: Option<PathBuf>,
    /// Also write to stderr when `file` is set. Ignored when `file` is `None`.
    pub stdout: bool,
}

/// Resolve file path + stdout from CLI flags and an optional `aether.toml` peek.
pub fn resolve_log_destination(args: &Args) -> LogDestination {
    let want_stdout = !args.no_log_stdout;
    if args.no_log_file {
        return LogDestination {
            file: None,
            stdout: true,
        };
    }
    if let Some(path) = args.log_file.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        return LogDestination {
            file: Some(absolute_from_cwd(path)),
            stdout: want_stdout,
        };
    }

    let app_dir_override = args.app_dir.as_deref().map(absolute_from_cwd);
    let (mut logging, app_dir) = peek_logging(peek_config_file(args).as_deref(), app_dir_override);
    if let Some(dir) = args.log_dir.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        logging.file = true;
        // Resolve against cwd so relative `--log-dir` is not tied to `app_dir`.
        logging.dir = absolute_from_cwd(dir).to_string_lossy().into_owned();
    }

    let file = if logging.file {
        let base = app_dir.unwrap_or_else(|| {
            env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        });
        logging.file_path(&base)
    } else {
        None
    };

    let stdout = if file.is_some() {
        logging.stdout && want_stdout
    } else {
        true
    };
    LogDestination { file, stdout }
}

fn absolute_from_cwd(raw: &str) -> PathBuf {
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        return path;
    }
    env::current_dir()
        .map(|cwd| cwd.join(path))
        .unwrap_or_else(|_| PathBuf::from(raw))
}

fn peek_config_file(args: &Args) -> Option<PathBuf> {
    if let Some(path) = args.config_file.as_deref() {
        let path = PathBuf::from(path);
        return path.exists().then_some(path);
    }
    let default = PathBuf::from("aether.toml");
    default.exists().then_some(default)
}

/// Writes every record to each sink; one failing sink does not stop the others.
struct Fanout(Vec<Box<dyn Write + Send>>);

impl Write for Fanout {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for sink in &mut self.0 {
            let _ = sink.write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        for sink in &mut self.0 {
            let _ = sink.flush();
        }
        Ok(())
    }
}

/// Where SurrealDB's own log lines go, when not into the main log: `--db-log-file`, else
/// `[logging] db_filename`.
fn resolve_db_log_file(args: &Args) -> Option<PathBuf> {
    if let Some(path) = args.db_log_file.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        return Some(absolute_from_cwd(path));
    }
    let app_dir_override = args.app_dir.as_deref().map(absolute_from_cwd);
    let (logging, app_dir) = peek_logging(peek_config_file(args).as_deref(), app_dir_override);
    let base = app_dir.unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    logging.db_file_path(&base)
}

/// Whether the database's lines are logged: not with `--no-db-log` or `[logging] database = false`.
fn db_log_on(args: &Args) -> bool {
    let app_dir_override = args.app_dir.as_deref().map(absolute_from_cwd);
    !args.no_db_log && peek_logging(peek_config_file(args).as_deref(), app_dir_override).0.database
}

/// Records from the embedded SurrealDB and its storage engines.
fn is_db_target(target: &str) -> bool {
    let root = target.split("::").next().unwrap_or(target);
    root.starts_with("surreal") || root == "rocksdb"
}

/// Sends SurrealDB's records to their own logger, everything else to the main one.
struct Router {
    main: env_logger::Logger,
    /// `None`: the database's lines go to the main log.
    db: Option<env_logger::Logger>,
    /// The most detailed database line to keep.
    db_level: LevelFilter,
}

impl Router {
    /// Where a line goes, or `None` to drop it.
    fn pick(&self, level: log::Level, target: &str, module: Option<&str>) -> Option<&env_logger::Logger> {
        // SurrealDB's tracing spans reach `log` with the target `tracing::span`; only their module path says whose they are.
        if !(is_db_target(target) || module.is_some_and(is_db_target)) {
            return Some(&self.main);
        }
        (level <= self.db_level).then(|| self.db.as_ref().unwrap_or(&self.main))
    }
}

impl log::Log for Router {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        self.pick(metadata.level(), metadata.target(), None).is_some_and(|logger| logger.enabled(metadata))
    }

    fn log(&self, record: &log::Record) {
        if let Some(logger) = self.pick(record.level(), record.target(), record.module_path()) {
            logger.log(record);
        }
    }

    fn flush(&self) {
        self.main.flush();
        if let Some(db) = &self.db {
            db.flush();
        }
    }
}

/// Open `path` for appending, creating its directory. `None` (with a note on stderr) when it cannot be.
fn open_log_file(path: &PathBuf, what: &str) -> Option<Box<dyn Write + Send>> {
    if let Some(parent) = path.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        eprintln!("Could not create {what} directory {}: {error}", parent.display());
        return None;
    }
    match OpenOptions::new().create(true).append(true).open(path) {
        Ok(file) => {
            eprintln!("Logging {what} to {}", path.display());
            Some(Box::new(file))
        }
        Err(error) => {
            eprintln!("Could not open {what} file {}: {error}", path.display());
            None
        }
    }
}

/// Configure `env_logger` for stderr and/or a log file, and optionally a separate sink
/// (file and/or terminal pane) for SurrealDB's lines.
pub fn init_logger(args: &Args) {
    let level = match LevelFilter::from_str(&args.log) {
        Ok(l) => l,
        Err(_) => {
            eprintln!("Invalid log level '{}', defaulting to 'debug'", args.log);
            LevelFilter::Debug
        }
    };

    let destination = resolve_log_destination(args);
    let mut builder = env_logger::Builder::new();
    builder.filter_level(level);

    let enable_framework_debug =
        args.verbose || matches!(level, LevelFilter::Debug | LevelFilter::Trace);
    if enable_framework_debug {
        builder
            .filter_module("axum", LevelFilter::Debug)
            .filter_module("tower_http", LevelFilter::Debug)
            .filter_module("hyper", LevelFilter::Debug);
    }

    // The WASM compiler logs a line per pass per function at debug level: thousands of
    // lines for one plugin, written while the compile runs. Keep its warnings only, even
    // when the rest of the program is at debug.
    builder
        .filter_module("cranelift_codegen", LevelFilter::Warn)
        .filter_module("cranelift_frontend", LevelFilter::Warn)
        .filter_module("cranelift_entity", LevelFilter::Warn)
        .filter_module("wasmtime", LevelFilter::Warn)
        .filter_module("wasmtime_internal_cranelift", LevelFilter::Warn)
        .filter_module("wasmtime_internal_cache", LevelFilter::Warn)
        .filter_module("regalloc2", LevelFilter::Warn)
        .filter_module("extism", LevelFilter::Info);

    let panes = super::split_logs::start(args);
    let split = panes.is_some();

    let mut main_sinks: Vec<Box<dyn Write + Send>> = Vec::new();
    let mut db_sinks: Vec<Box<dyn Write + Send>> = Vec::new();
    if let Some(path) = &destination.file
        && let Some(file) = open_log_file(path, "log")
    {
        main_sinks.push(file);
    }
    // stderr when nothing else takes the main log, or when asked for alongside the file.
    if !split && (main_sinks.is_empty() || destination.stdout) {
        main_sinks.push(Box::new(io::stderr()));
    }
    if let Some(path) = resolve_db_log_file(args)
        && let Some(file) = open_log_file(&path, "database log")
    {
        db_sinks.push(file);
    }
    if let Some(panes) = panes {
        main_sinks.push(panes.aether);
        db_sinks.push(panes.db);
        // Colour codes would be drawn as text inside the panes.
        builder.write_style(env_logger::WriteStyle::Never);
    }

    builder.target(env_logger::Target::Pipe(Box::new(Fanout(main_sinks))));
    let db_level = if db_log_on(args) { level } else { LevelFilter::Error };
    if db_sinks.is_empty() && db_level == level {
        builder.init();
        return;
    }
    let db = (!db_sinks.is_empty()).then(|| {
        let mut db_builder = env_logger::Builder::new();
        db_builder
            .filter_level(level)
            .write_style(if split {
                env_logger::WriteStyle::Never
            } else {
                env_logger::WriteStyle::Auto
            })
            .target(env_logger::Target::Pipe(Box::new(Fanout(db_sinks))));
        db_builder.build()
    });
    let main = builder.build();
    let max = main.filter().max(db.as_ref().map_or(LevelFilter::Off, |db| db.filter()));
    if log::set_boxed_logger(Box::new(Router { main, db, db_level })).is_ok() {
        log::set_max_level(max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use clap::Parser;

    fn args_with(rest: &[&str]) -> Args {
        Args::try_parse_from(std::iter::once("aether").chain(rest.iter().copied()))
            .expect("parse args")
    }

    #[test]
    fn database_targets_are_routed_apart() {
        for target in ["surrealdb::core::kvs", "surrealdb_core::dbs", "surrealkv::lsm", "rocksdb::db"] {
            assert!(is_db_target(target), "{target}");
        }
        for target in ["aether::server", "aether_core::databases", "hyper::proto"] {
            assert!(!is_db_target(target), "{target}");
        }
    }

    #[test]
    fn db_log_is_on_unless_turned_off() {
        assert!(db_log_on(&args_with(&[])));
        assert!(!db_log_on(&args_with(&["--no-db-log"])));
    }

    #[test]
    fn db_log_file_flag_sets_path() {
        let path = resolve_db_log_file(&args_with(&["--db-log-file", "/tmp/aether-db.log"]));
        assert_eq!(path.as_deref(), Some(Path::new("/tmp/aether-db.log")));
    }

    #[test]
    fn no_log_file_disables_file() {
        let dest = resolve_log_destination(&args_with(&[
            "--no-log-file",
            "--log-file",
            "/tmp/x.log",
        ]));
        assert!(dest.file.is_none());
    }

    #[test]
    fn log_file_flag_sets_path() {
        let dest = resolve_log_destination(&args_with(&["--log-file", "/tmp/aether-test.log"]));
        assert_eq!(
            dest.file.as_deref(),
            Some(Path::new("/tmp/aether-test.log"))
        );
        assert!(dest.stdout);
    }

    #[test]
    fn no_log_stdout_with_file() {
        let dest = resolve_log_destination(&args_with(&[
            "--log-file",
            "/tmp/aether-test.log",
            "--no-log-stdout",
        ]));
        assert!(!dest.stdout);
    }

    #[test]
    fn log_dir_enables_file_under_dir() {
        let dest = resolve_log_destination(&args_with(&["--log-dir", "/var/log/aether"]));
        assert_eq!(
            dest.file.as_deref(),
            Some(Path::new("/var/log/aether/aether.log"))
        );
        assert!(dest.stdout);
    }
}
