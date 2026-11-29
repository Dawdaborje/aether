//! Times one export: `cargo run --release -p aether_report --example export_bench -- <format> <rows>`.
//! Prints `format,rows,millis,bytes`. `export_bench.sh` runs the whole matrix.

use std::time::Instant;

use aether_report::data_export::{DataFormat, RowWriter};
use serde_json::{Map, Value};

const PAGE: u64 = 500;
const WORDS: [&str; 8] = ["north", "acme", "invoice", "paid, late", "Oslo", "widget", "net 30", "review"];

/// Deterministic pseudo-random numbers, so every run writes the same rows.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    /// 8–40 chars of words; some words hold a comma, so csv quoting is exercised.
    fn text(&mut self) -> String {
        let len = 8 + (self.next() % 33) as usize;
        let mut s = String::new();
        while s.len() < len {
            if !s.is_empty() {
                s.push(' ');
            }
            s.push_str(WORDS[(self.next() % WORDS.len() as u64) as usize]);
        }
        s.truncate(len);
        s
    }
}

fn row(rng: &mut Lcg, id: u64) -> Value {
    let mut m = Map::new();
    for i in 0..4 {
        m.insert(format!("text{i}"), Value::String(rng.text()));
    }
    m.insert("int0".into(), Value::from(id));
    m.insert("int1".into(), Value::from(rng.next() % 1_000));
    m.insert("int2".into(), Value::from(rng.next() % 1_000_000));
    for i in 0..3 {
        m.insert(format!("dec{i}"), Value::String(format!("{}.{:02}", rng.next() % 100_000, rng.next() % 100)));
    }
    for i in 0..2 {
        let d = rng.next();
        m.insert(format!("date{i}"), Value::String(format!("20{:02}-{:02}-{:02}", 10 + d % 16, 1 + d % 12, 1 + d % 28)));
    }
    Value::Object(m)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, format, rows] = &args[..] else {
        eprintln!("usage: export_bench <xlsx|csv|csv.gz|json> <rows>");
        std::process::exit(2);
    };
    let format = DataFormat::parse(format).ok().flatten().expect("format is xlsx, csv, csv.gz or json");
    let rows: u64 = rows.parse().expect("rows is a number");

    let columns = row(&mut Lcg(0), 0).as_object().unwrap().keys().cloned().collect();
    let mut rng = Lcg(42);
    // Building rows is timed too: the real export also builds a page of values per batch.
    let start = Instant::now();
    let mut writer = RowWriter::new(format, columns).unwrap();
    let mut done = 0;
    while done < rows {
        let page: Vec<Value> = (done..(done + PAGE).min(rows)).map(|id| row(&mut rng, id)).collect();
        writer.write(&page).unwrap();
        done += page.len() as u64;
    }
    let bytes = writer.finish().unwrap().len();
    println!("{},{rows},{},{bytes}", format.extension(), start.elapsed().as_millis());
}
