use axum::Router;
use axum::extract::Path as UrlPath;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use include_dir::{Dir, include_dir};
use std::path::PathBuf;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

/// The web app compiled into this binary; empty unless it was built with `AETHER_EMBED_WEB=1`.
static EMBEDDED: Dir<'static> = include_dir!("$AETHER_WEB_EMBED_DIR");

/// The compiled-in app, unless there is none or `AETHER_WEB_BUILD` names a folder to serve instead.
fn embedded() -> Option<&'static Dir<'static>> {
    let overridden = std::env::var_os("AETHER_WEB_BUILD").is_some();
    (!overridden && EMBEDDED.get_file(ENTRY).is_some()).then_some(&EMBEDDED)
}

/// The single-page app's entry file inside the build directory.
const ENTRY: &str = "200.html";

/// Where the built web app is, and whether it has been built.
pub fn build_dir() -> PathBuf {
    resolve_web_build_dir()
}

/// `true` when there is an app to serve: compiled in, or in `web/build` (`pnpm build` in `web/`).
pub fn is_built() -> bool {
    embedded().is_some() || resolve_web_build_dir().join(ENTRY).is_file()
}

/// The built web app, mounted at `/web`.
///
/// Every path that is not a file in the build (including `/web`, `/web/` and
/// unknown routes) answers with the app's entry file, so the app's own router
/// decides what to show. Looking for an `index.html` in directories is turned
/// off: the build has none, and with it on a request for the directory itself
/// (`/web/`) is a 404 instead of falling back to the entry file.
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let router = match embedded() {
        Some(app) => Router::new()
            .route("/web", get(move || async move { answer(app, "") }))
            .route("/web/", get(move || async move { answer(app, "") }))
            .route(
                "/web/{*path}",
                get(move |UrlPath(path): UrlPath<String>| async move { answer(app, &path) }),
            ),
        None => {
            let build_dir = resolve_web_build_dir();
            let entry = build_dir.join(ENTRY);
            Router::new()
                .nest_service(
                    "/web",
                    ServeDir::new(&build_dir)
                        .append_index_html_on_directories(false)
                        .fallback(ServeFile::new(entry)),
                )
                // Without it a browser keeps an old page after a rebuild, and that page opens blank.
                .layer(SetResponseHeaderLayer::if_not_present(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("no-cache"),
                ))
        }
    };
    router.layer(CompressionLayer::new())
}

/// A file of the compiled-in app, or its entry page for any other path.
fn answer(app: &'static Dir<'static>, path: &str) -> Response {
    let (path, file) = match app.get_file(path) {
        Some(file) => (path, file),
        None => match app.get_file(ENTRY) {
            Some(file) => (ENTRY, file),
            None => return StatusCode::NOT_FOUND.into_response(),
        },
    };
    let (content_type, cache) = headers_for(path);
    (
        [(header::CONTENT_TYPE, content_type), (header::CACHE_CONTROL, cache)],
        file.contents(),
    )
        .into_response()
}

/// Files under `_app/immutable` are named after their contents, so a browser may keep them for good.
fn headers_for(path: &str) -> (&'static str, &'static str) {
    let content_type = match path.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
    let cache = if path.starts_with("_app/immutable/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (content_type, cache)
}

fn resolve_web_build_dir() -> PathBuf {
    if let Ok(path) = std::env::var("AETHER_WEB_BUILD") {
        return PathBuf::from(path);
    }

    let from_crate = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/build");
    if from_crate.exists() {
        return from_crate;
    }

    for candidate in ["web/build", "../web/build", "../../web/build"] {
        let path = PathBuf::from(candidate);
        if path.exists() {
            return path;
        }
    }

    from_crate
}

#[cfg(test)]
mod tests {
    use super::headers_for;

    #[test]
    fn hashed_files_are_kept_and_pages_are_checked_again() {
        assert_eq!(
            headers_for("_app/immutable/chunks/a1.js"),
            ("text/javascript; charset=utf-8", "public, max-age=31536000, immutable")
        );
        assert_eq!(headers_for("200.html"), ("text/html; charset=utf-8", "no-cache"));
    }
}
