//! Rendering in a child process: `<this binary> __render`, the job as JSON on stdin; on stdout one JSON
//! line (`{ pages, rows_left }` or `{ error }`), then the PDF.

use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::OnceLock;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{DocumentError, Job, Limits, Rendered, engine};

const COMMAND: &str = "__render";
const MEMORY: &str = "AETHER_RENDER_MEMORY_MB";
static HAS_WORKER: OnceLock<()> = OnceLock::new();
/// Documents rendered at once; others wait. Each may use up to [`Limits::memory_mb`].
static PLACES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Call first in `main`: renders and answers `true` when this process was started to render. Otherwise
/// [`render`] starts this same binary from now on.
pub fn run_if_asked() -> bool {
    if std::env::args().nth(1).as_deref() != Some(COMMAND) {
        let _ = HAS_WORKER.set(());
        return false;
    }
    limit_memory();
    let mut input = Vec::new();
    let answer = std::io::stdin()
        .read_to_end(&mut input)
        .map_err(|e| DocumentError::Failed(e.to_string()))
        .and_then(|_| serde_json::from_slice::<Job>(&input).map_err(|e| DocumentError::Failed(e.to_string())))
        .and_then(|job| engine::compile(&job));
    let (head, pdf) = match answer {
        Ok(done) => (json!({ "pages": done.pages, "rows_left": done.rows_left }), done.pdf),
        Err(error) => (json!({ "error": error.to_string() }), Vec::new()),
    };
    let mut out = std::io::stdout().lock();
    // A parent that stopped reading has given up on this document.
    let _ = writeln!(out, "{head}").and_then(|()| out.write_all(&pdf)).and_then(|()| out.flush());
    true
}

#[cfg(unix)]
fn limit_memory() {
    let Some(mb) = std::env::var(MEMORY).ok().and_then(|v| v.parse::<libc::rlim_t>().ok()) else { return };
    let limit = libc::rlimit { rlim_cur: mb * 1024 * 1024, rlim_max: mb * 1024 * 1024 };
    // SAFETY: `limit` is a valid rlimit that outlives the call.
    if unsafe { libc::setrlimit(libc::RLIMIT_AS, &limit) } != 0 {
        eprintln!("the render process has no memory limit: {}", std::io::Error::last_os_error());
    }
    // One that runs out of memory aborts; its document must not stay on disk in a core dump.
    let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: as above.
    unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
}

// shortcut: no memory limit outside Unix; add a job object if Aether is hosted on Windows.
#[cfg(not(unix))]
fn limit_memory() {}

/// Render `job` within `limits`, in a child process when this binary can be one (see [`run_if_asked`]).
pub async fn render(job: Job, limits: Limits) -> Result<Rendered, DocumentError> {
    let _place = PLACES.acquire().await.map_err(failed)?;
    let done = if HAS_WORKER.get().is_some() {
        in_child(&job, limits).await?
    } else {
        tokio::task::spawn_blocking(move || engine::compile(&job)).await.map_err(|e| DocumentError::Failed(e.to_string()))??
    };
    if done.pdf.len() as u64 > limits.output_mb * 1024 * 1024 {
        return Err(DocumentError::TooLarge(limits.output_mb));
    }
    Ok(done)
}

fn failed(error: impl std::fmt::Display) -> DocumentError {
    DocumentError::Failed(error.to_string())
}

async fn in_child(job: &Job, limits: Limits) -> Result<Rendered, DocumentError> {
    let input = serde_json::to_vec(job).map_err(failed)?;
    // On Linux this is the running binary even after an update replaced the file.
    let program = if cfg!(target_os = "linux") { "/proc/self/exe".into() } else { std::env::current_exe().map_err(failed)? };
    let mut child = tokio::process::Command::new(program)
        .arg(COMMAND)
        // The server's environment holds secrets; the template's process gets none of it.
        .env_clear()
        .env(MEMORY, limits.memory_mb.to_string())
        // Each thread and allocator arena reserves address space, which the memory limit counts.
        .env("RAYON_NUM_THREADS", "2")
        .env("MALLOC_ARENA_MAX", "2")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(failed)?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(failed("no pipe to the render process"));
    };
    let most = limits.output_mb * 1024 * 1024 + 4096;
    let talk = async {
        // The child reads everything before it writes. One that died early says why on stdout, or by its status.
        let _ = stdin.write_all(&input).await;
        drop(stdin);
        let mut output = Vec::new();
        stdout.take(most + 1).read_to_end(&mut output).await.map_err(failed)?;
        if output.len() as u64 > most {
            return Err(DocumentError::TooLarge(limits.output_mb));
        }
        let status = child.wait().await.map_err(failed)?;
        Ok((output, status))
    };
    let (mut output, status) = tokio::time::timeout(limits.time, talk).await.map_err(|_| DocumentError::TooSlow(limits.time.as_secs()))??;
    let end = output.iter().position(|b| *b == b'\n').filter(|_| status.success());
    let Some(end) = end else {
        return Err(failed(format!("the render process stopped ({status}); the document may need more than {} MB of memory", limits.memory_mb)));
    };
    let head: Value = serde_json::from_slice(&output[..end]).map_err(failed)?;
    if let Some(error) = head["error"].as_str() {
        return Err(DocumentError::Template(error.to_string()));
    }
    output.drain(..=end);
    let count = |key: &str| head[key].as_u64().unwrap_or(0) as usize;
    Ok(Rendered { pages: count("pages"), rows_left: count("rows_left"), pdf: output })
}
