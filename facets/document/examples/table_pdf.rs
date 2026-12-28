//! `cargo run -p aether_document --example table_pdf -- <rows> <out.pdf>`: a long table through the render
//! process, with its time, to measure `Parts`.

use aether_document::{Job, Limits, Parts, TABLE_TEMPLATE, worker};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if worker::run_if_asked() {
        return Ok(());
    }
    let args: Vec<String> = std::env::args().collect();
    let (rows, out) = (args[1].parse::<usize>()?, &args[2]);
    let columns = ["code", "plan", "price", "customer", "expires"].map(|f| json!({ "field": f, "label": f.to_uppercase() }));
    let job = Job { name: "table.typ".into(), source: TABLE_TEMPLATE.into(), data: json!({ "title": "Vouchers", "columns": columns }), ..Job::default() };
    let start = std::time::Instant::now();
    let mut parts = Parts::new(job, Limits::default())?;
    for page in 0..rows.div_ceil(500) {
        let batch = (page * 500..rows.min((page + 1) * 500))
            .map(|n| json!({ "code": format!("VC-{n:07}"), "plan": "1 day, 2 GB", "price": 50 + n % 7, "customer": "Müller ₦ ŋ عربي", "expires": "2027-01-31" }))
            .collect();
        parts.write(batch).await?;
    }
    let pdf = parts.finish().await?;
    println!("{rows} rows, {} bytes, {:.1} s", pdf.len(), start.elapsed().as_secs_f32());
    std::fs::write(out, pdf)?;
    Ok(())
}
