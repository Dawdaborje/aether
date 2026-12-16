//! `aether --serve` in an empty folder: write the settings a new installation starts from.

use std::path::Path;

use super::args::Args;

/// Listens on this machine only: until the setup page is filled in, whoever reaches it becomes admin.
const CONFIG: &str = r#"# Written by `aether --serve` in an empty folder. Every setting: `aether --gen aether_config`.
app_dir = "app_dir"

[server]
# "0.0.0.0" lets other machines connect. Finish the setup page first.
host = "127.0.0.1"
port = 7890

[database]
# The database inside Aether. For an external SurrealDB use host, port, user and password instead.
path = "db_data"

[configuration]
is_development_mode = false
"#;

/// Write `aether.toml` into `folder` when it is empty and no setting was given on the command line.
/// Returns whether it was written; anywhere else the loader reports what is missing, as before.
pub fn write_config_if_empty(args: &Args, folder: &Path) -> std::io::Result<bool> {
    let told_where = args.config_file.is_some()
        || args.app_dir.is_some()
        || args.db_path.is_some()
        || args.db_host.is_some();
    if told_where || !is_empty_apart_from(folder, std::env::current_exe().ok().as_deref())? {
        return Ok(false);
    }
    std::fs::write(folder.join("aether.toml"), CONFIG)?;
    Ok(true)
}

/// Hidden files and the running program itself do not count: people download Aether into the
/// folder they start it from.
fn is_empty_apart_from(folder: &Path, program: Option<&Path>) -> std::io::Result<bool> {
    let program = program.and_then(|path| path.canonicalize().ok());
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if program.is_some() && entry.path().canonicalize().ok() == program {
            continue;
        }
        return Ok(false);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use aether_core::config_manager::services::{ConfigOverrides, load_config};
    use clap::Parser;

    use super::*;

    #[test]
    fn an_empty_folder_gets_settings_that_load_and_stay_private() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let args = Args::parse_from(["aether", "--serve"]);
        std::fs::write(folder.path().join(".env"), "")?;

        assert!(write_config_if_empty(&args, folder.path())?);

        let path = folder.path().join("aether.toml");
        let config = load_config(Some(&path.to_string_lossy()), &ConfigOverrides::default())?;
        assert_eq!(config.server.map(|s| s.host), Some("127.0.0.1".to_string()));
        assert_eq!(config.app_dir, folder.path().join("app_dir"));
        // Now the folder has something in it.
        assert!(!write_config_if_empty(&args, folder.path())?);
        Ok(())
    }

    #[test]
    fn a_folder_with_files_or_a_flag_saying_where_is_left_alone() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let flagged = Args::parse_from(["aether", "--serve", "--app-dir", "x"]);
        assert!(!write_config_if_empty(&flagged, folder.path())?);
        std::fs::write(folder.path().join("notes.txt"), "mine")?;
        assert!(!write_config_if_empty(&Args::parse_from(["aether", "--serve"]), folder.path())?);
        assert!(!folder.path().join("aether.toml").exists());
        Ok(())
    }

    #[test]
    fn the_program_itself_does_not_make_a_folder_full() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let program = folder.path().join("aether");
        std::fs::write(&program, "")?;
        assert!(is_empty_apart_from(folder.path(), Some(&program))?);
        Ok(())
    }
}
