//! `AETHER_EMBED_WEB=1` compiles `web/build` into the binary, as release builds do.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-env-changed=AETHER_EMBED_WEB");
    let embed = std::env::var("AETHER_EMBED_WEB").is_ok_and(|value| value == "1");
    let dir = if embed {
        let build = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?).join("../../web/build");
        if !build.join("200.html").is_file() {
            return Err("AETHER_EMBED_WEB=1 but web/build is missing: run `pnpm build` in web/".into());
        }
        println!("cargo:rerun-if-changed={}", build.display());
        build
    } else {
        let empty = std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("no-web");
        std::fs::create_dir_all(&empty)?;
        empty
    };
    println!("cargo:rustc-env=AETHER_WEB_EMBED_DIR={}", dir.display());
    Ok(())
}
