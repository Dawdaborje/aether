//! Rendering in the child process, as the `aether` binary does it. Not the usual test harness: this program
//! must be able to start itself as the render process.

use std::time::{Duration, Instant};

use aether_document::{DocumentError, Job, Limits, render, worker};

fn job(source: &str) -> Job {
    Job { name: "a.typ".into(), source: source.into(), data: serde_json::json!({ "name": "Müller" }), ..Job::default() }
}

#[tokio::main]
async fn main() {
    if worker::run_if_asked() {
        return;
    }
    let done = render(job("= Hello #sys.inputs.data.name"), Limits::default()).await.expect("a document");
    assert!(done.pdf.starts_with(b"%PDF") && done.pages == 1);

    let mistake = render(job("#nothing"), Limits::default()).await;
    assert!(matches!(&mistake, Err(DocumentError::Template(text)) if text.starts_with("a.typ:1:")), "{mistake:?}");

    let start = Instant::now();
    let endless = "#let n = 0\n#for i in range(100000) { for j in range(100000) { n += 1 } }";
    let slow = render(job(endless), Limits { time: Duration::from_secs(1), ..Limits::default() }).await;
    assert_eq!(slow, Err(DocumentError::TooSlow(1)));
    assert!(start.elapsed() < Duration::from_secs(5), "it was stopped");

    #[cfg(target_os = "linux")]
    {
        // All at once: a debug build fills memory too slowly to reach the limit before the time is up.
        let greedy = "#let a = \"x\" * 600000000";
        let stopped = render(job(greedy), Limits { memory_mb: 512, ..Limits::default() }).await;
        assert!(matches!(&stopped, Err(DocumentError::Failed(text)) if text.contains("512 MB")), "{stopped:?}");
    }

    let large = render(job("Hello"), Limits { output_mb: 0, ..Limits::default() }).await;
    assert_eq!(large, Err(DocumentError::TooLarge(0)));
    println!("the render process: ok");
}
