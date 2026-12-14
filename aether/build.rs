//! The seed files are embedded with `include_dir!`, which Cargo does not track:
//! adding or editing one would otherwise leave a stale build.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=../seeds");

    // The plugins this build carries: the zip `scripts/pack_plugins.py` made, or none (slim).
    println!("cargo:rerun-if-env-changed=AETHER_BUNDLE");
    let carried = std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("plugins.zip");
    match std::env::var("AETHER_BUNDLE") {
        Ok(zip) if !zip.is_empty() => {
            println!("cargo:rerun-if-changed={zip}");
            std::fs::copy(&zip, carried)?;
        }
        _ => std::fs::write(carried, [])?,
    }
    Ok(())
}
