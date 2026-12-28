//! `aether export`: the Export button of a list from the command line.
//!
//! The records the member named by `--username` may read, written by the kernel to the plugin's
//! storage and copied to a file here. A large export is a job, run here unless a scheduler takes it first.

use std::io::Write;
use std::path::{Path, PathBuf};

use aether_core::plugin_manager::api::run_user_call;
use serde_json::{Value, json};

use super::args::Args;
use super::db::DbContext;
use super::import::{member, run_due};

pub async fn run(ctx: DbContext, args: &Args) -> Result<(), String> {
    // clap's `requires_all` guarantees these.
    let (Some(org), Some(login), Some(model)) = (&args.org, &args.username, &args.model) else {
        return Err("--export needs --org, --username and --model".into());
    };
    let Some((plugin, model)) = model.split_once('.') else {
        return Err(format!("`{model}` is not <plugin>.<model>"));
    };
    let mut request = json!({ "model": model, "include_id": args.include_id });
    if let Some(format) = args.format.clone().or_else(|| args.out.as_deref().and_then(format_of)) {
        request["format"] = format.into();
    }
    if let Some(filter) = &args.filter {
        request["filter"] = serde_json::from_str(filter).map_err(|e| format!("--filter is not JSON: {e}"))?;
    }
    if let Some(fields) = &args.fields {
        request["fields"] = fields.split(',').map(str::trim).filter(|f| !f.is_empty()).collect::<Vec<_>>().into();
    }
    if let Some(locale) = &args.locale {
        request["locale"] = locale.as_str().into();
    }

    let state = super::commands::state_for(ctx).await?;
    let user = member(&state, org, login).await?;
    let call = |function: &'static str, payload: Value| {
        let (state, user) = (&state, &user);
        async move {
            run_user_call(state, org, user, plugin, function, payload, "cli-export")
                .await
                .map_err(|error| error.message)
        }
    };
    let mut answer = call("kernel.export_run", request).await?;
    let job = answer["job"].as_str().ok_or("the export answered no job")?.to_string();
    while matches!(answer["status"].as_str(), Some("queued" | "running")) {
        run_due(&state, org, "export").await?;
        answer = call("kernel.export_status", json!({ "job": job })).await?;
    }
    if answer["status"].as_str() == Some("failed") {
        return Err(answer["error"].as_str().unwrap_or("the export failed").to_string());
    }

    let stored = answer["storage_key"].as_str().ok_or("the export wrote no file")?;
    let media = state.media.org(org).map_err(|e| format!("storage is unavailable ({e})"))?;
    let key = aether_storage::MediaKey::parse(&format!("plugins/{plugin}/{stored}")).map_err(|e| e.to_string())?;
    let bytes = media.get(&key).await.map_err(|e| format!("storage is unavailable ({e})"))?;
    let format = answer["format"].as_str().unwrap_or("csv");
    let out = args.out.clone().unwrap_or_else(|| PathBuf::from(format!("{model}.{format}")));
    save(&out, &bytes, args.force)?;
    if format_of(&out).is_some_and(|named| named != format) {
        eprintln!("Note: too many rows for the file's type; it holds {format}.");
    }
    println!("Wrote {} rows to {}", answer["rows"], out.display());
    Ok(())
}

/// The format a file name asks for.
fn format_of(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    ["csv.gz", "csv", "xlsx", "json", "pdf"]
        .into_iter()
        .find(|format| name.ends_with(&format!(".{format}")))
        .map(str::to_string)
}

/// Never writes over a file unless asked to.
fn save(path: &Path, bytes: &[u8], force: bool) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    options
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{} exists; add --force to replace it", path.display()),
            _ => format!("{}: {error}", path.display()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_name_picks_the_format_and_is_not_overwritten() {
        assert_eq!(format_of(Path::new("a/Leads.CSV.gz")).as_deref(), Some("csv.gz"));
        assert_eq!(format_of(Path::new("leads.xlsx")).as_deref(), Some("xlsx"));
        assert_eq!(format_of(Path::new("leads")), None);

        let dir = std::env::temp_dir().join(format!("aether-export-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary folder");
        let file = dir.join("out.csv");
        save(&file, b"one", false).expect("a new file");
        assert!(save(&file, b"two", false).is_err());
        assert_eq!(std::fs::read(&file).expect("readable"), b"one");
        save(&file, b"two", true).expect("forced");
        assert_eq!(std::fs::read(&file).expect("readable"), b"two");
        let _ = std::fs::remove_dir_all(dir);
    }
}
