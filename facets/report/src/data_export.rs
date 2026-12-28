//! Streaming data exports: rows written one batch at a time to xlsx, csv, csv.gz or json.
//!
//! [`choose_format`] picks the file format from the row count, so a large export
//! moves from Excel to csv to compressed csv instead of failing.

use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;
use rust_xlsxwriter::{Workbook, Worksheet, XlsxError};
use serde_json::{Map, Value};

use crate::spec::ReportError;

/// Data rows one Excel sheet holds (row 0 is the header).
pub const XLSX_SHEET_MAX_ROWS: u64 = 1_048_575;

// Defaults for the `export.*` settings, measured by `examples/export_bench.sh`
// (docs/architecture/import_export.md, "Export size tiers").
/// Largest row count written as xlsx within 30 s and 256 MB peak memory.
pub const DEFAULT_XLSX_MAX_ROWS: u64 = 250_000;
/// Largest row count whose csv stays within 256 MB.
pub const DEFAULT_CSV_MAX_ROWS: u64 = 1_570_000;
/// Largest row count exported end to end (database reads included) within 5 s, so it can run while
/// the caller waits.
pub const DEFAULT_SYNC_MAX_ROWS: u64 = 10_000;
/// Most rows one export may hold, whatever the format.
pub const DEFAULT_MAX_ROWS: u64 = 10_000_000;
/// Most megabytes one export file may reach while it is written (`export.max_mb`).
pub const DEFAULT_MAX_MB: u64 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataFormat {
    Xlsx,
    Csv,
    CsvGz,
    Json,
    /// For reading and printing. Written by `aether_document::Parts`, not by [`RowWriter`].
    Pdf,
}

impl DataFormat {
    /// `"auto"` is `None`: [`choose_format`] decides.
    pub fn parse(text: &str) -> Result<Option<DataFormat>, ReportError> {
        match text {
            "auto" => Ok(None),
            "xlsx" | "excel" => Ok(Some(DataFormat::Xlsx)),
            "csv" => Ok(Some(DataFormat::Csv)),
            "csv.gz" => Ok(Some(DataFormat::CsvGz)),
            "json" => Ok(Some(DataFormat::Json)),
            "pdf" => Ok(Some(DataFormat::Pdf)),
            _ => Err(ReportError::Invalid("format is auto, xlsx, csv, csv.gz, json or pdf".into())),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            DataFormat::Xlsx => "xlsx",
            DataFormat::Csv => "csv",
            DataFormat::CsvGz => "csv.gz",
            DataFormat::Json => "json",
            DataFormat::Pdf => "pdf",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            DataFormat::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            DataFormat::Csv => "text/csv; charset=utf-8",
            DataFormat::CsvGz => "application/gzip",
            DataFormat::Json => "application/json",
            DataFormat::Pdf => "application/pdf",
        }
    }
}

/// Row-count cutoffs: up to `xlsx_max_rows` Excel, up to `csv_max_rows` csv, beyond that csv.gz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tiers {
    pub xlsx_max_rows: u64,
    pub csv_max_rows: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub format: DataFormat,
    /// The requested format, when it could not hold `rows`.
    pub switched_from: Option<DataFormat>,
}

pub fn choose_format(requested: Option<DataFormat>, rows: u64, tiers: &Tiers) -> Choice {
    let xlsx_cap = tiers.xlsx_max_rows.min(XLSX_SHEET_MAX_ROWS);
    let auto = if rows <= xlsx_cap {
        DataFormat::Xlsx
    } else if rows <= tiers.csv_max_rows {
        DataFormat::Csv
    } else {
        DataFormat::CsvGz
    };
    match requested {
        Some(DataFormat::Xlsx) if rows > xlsx_cap => Choice { format: auto, switched_from: requested },
        Some(DataFormat::Csv) if rows > tiers.csv_max_rows => Choice { format: DataFormat::CsvGz, switched_from: requested },
        Some(format) => Choice { format, switched_from: None },
        None => Choice { format: auto, switched_from: None },
    }
}

/// One csv value: quoted when it holds a comma, quote or line break, or starts or ends with a space.
pub fn csv_cell(value: &Value) -> String {
    delimited_cell(value, ',')
}

fn delimited_cell(value: &Value, delimiter: char) -> String {
    let text = match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    };
    if text.contains([delimiter, '"', '\n', '\r']) || text.starts_with(' ') || text.ends_with(' ') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

enum Sink {
    Csv(Vec<u8>),
    CsvGz(GzEncoder<Vec<u8>>),
    Json(Vec<u8>),
    Xlsx { workbook: Workbook, sheet: Worksheet },
}

/// Writes rows as they arrive; [`RowWriter::finish`] returns the file.
pub struct RowWriter {
    sink: Sink,
    columns: Vec<String>,
    delimiter: char,
    rows: u64,
}

fn io_err(e: std::io::Error) -> ReportError {
    ReportError::Invalid(format!("export: {e}"))
}

fn xlsx_err(e: XlsxError) -> ReportError {
    ReportError::Invalid(format!("export: {e}"))
}

fn csv_line(out: &mut impl Write, delimiter: char, cells: impl Iterator<Item = String>) -> Result<(), ReportError> {
    let line = cells.collect::<Vec<_>>().join(delimiter.encode_utf8(&mut [0; 4]));
    out.write_all(line.as_bytes()).and_then(|()| out.write_all(b"\n")).map_err(io_err)
}

impl RowWriter {
    pub fn new(format: DataFormat, columns: Vec<String>) -> Result<RowWriter, ReportError> {
        RowWriter::delimited(format, columns, ',')
    }

    /// [`RowWriter::new`] with the separator of csv and csv.gz files (`;` where the comma is the decimal mark).
    pub fn delimited(format: DataFormat, columns: Vec<String>, delimiter: char) -> Result<RowWriter, ReportError> {
        let sink = match format {
            DataFormat::Csv | DataFormat::CsvGz => {
                let mut out = Vec::new();
                out.extend_from_slice("\u{feff}".as_bytes());
                csv_line(&mut out, delimiter, columns.iter().cloned())?;
                if format == DataFormat::Csv {
                    Sink::Csv(out)
                } else {
                    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
                    gz.write_all(&out).map_err(io_err)?;
                    Sink::CsvGz(gz)
                }
            }
            DataFormat::Json => Sink::Json(b"[".to_vec()),
            DataFormat::Pdf => return Err(ReportError::Invalid("a pdf is not written row by row".into())),
            DataFormat::Xlsx => {
                let mut workbook = Workbook::new();
                let mut sheet = workbook.new_worksheet_with_constant_memory();
                for (col, name) in columns.iter().enumerate() {
                    sheet.write_string(0, xlsx_col(col)?, name).map_err(xlsx_err)?;
                }
                Sink::Xlsx { workbook, sheet }
            }
        };
        Ok(RowWriter { sink, columns, delimiter, rows: 0 })
    }

    /// Each row is an object; a missing field is an empty cell.
    pub fn write(&mut self, rows: &[Value]) -> Result<(), ReportError> {
        for row in rows {
            let cell = |name: &String| row.get(name).unwrap_or(&Value::Null);
            match &mut self.sink {
                Sink::Csv(out) => csv_line(out, self.delimiter, self.columns.iter().map(|c| delimited_cell(cell(c), self.delimiter)))?,
                Sink::CsvGz(out) => csv_line(out, self.delimiter, self.columns.iter().map(|c| delimited_cell(cell(c), self.delimiter)))?,
                Sink::Json(out) => {
                    if self.rows > 0 {
                        out.push(b',');
                    }
                    let object: Map<String, Value> =
                        self.columns.iter().map(|c| (c.clone(), cell(c).clone())).collect();
                    serde_json::to_writer(&mut *out, &object).map_err(|e| ReportError::Invalid(e.to_string()))?;
                }
                Sink::Xlsx { sheet, .. } => {
                    let r = u32::try_from(self.rows + 1).map_err(|_| ReportError::Invalid("too many rows for xlsx".into()))?;
                    for (col, name) in self.columns.iter().enumerate() {
                        let c = xlsx_col(col)?;
                        match cell(name) {
                            Value::Null => continue,
                            Value::Number(n) => sheet.write_number(r, c, n.as_f64().unwrap_or_default()),
                            Value::Bool(b) => sheet.write_boolean(r, c, *b),
                            Value::String(s) => sheet.write_string(r, c, s),
                            other => sheet.write_string(r, c, other.to_string()),
                        }
                        .map_err(xlsx_err)?;
                    }
                }
            }
            self.rows += 1;
        }
        Ok(())
    }

    pub fn rows(&self) -> u64 {
        self.rows
    }

    /// Bytes of the file held so far (compressed for csv.gz). Always 0 for xlsx, whose rows go to a
    /// temporary file until [`RowWriter::finish`]; its row cutoff bounds it instead.
    pub fn bytes(&self) -> u64 {
        match &self.sink {
            Sink::Csv(out) | Sink::Json(out) => out.len() as u64,
            Sink::CsvGz(gz) => gz.get_ref().len() as u64,
            Sink::Xlsx { .. } => 0,
        }
    }

    pub fn finish(self) -> Result<Vec<u8>, ReportError> {
        match self.sink {
            Sink::Csv(out) => Ok(out),
            Sink::CsvGz(gz) => gz.finish().map_err(io_err),
            Sink::Json(mut out) => {
                out.push(b']');
                Ok(out)
            }
            Sink::Xlsx { mut workbook, sheet } => {
                workbook.push_worksheet(sheet);
                workbook.save_to_buffer().map_err(xlsx_err)
            }
        }
    }
}

fn xlsx_col(index: usize) -> Result<u16, ReportError> {
    u16::try_from(index).map_err(|_| ReportError::Invalid("too many columns for xlsx".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Read;

    fn tiers() -> Tiers {
        Tiers { xlsx_max_rows: 100, csv_max_rows: 1_000 }
    }

    fn written(format: DataFormat, columns: &[&str], rows: &[Value]) -> Vec<u8> {
        let mut writer = RowWriter::new(format, columns.iter().map(|c| c.to_string()).collect()).unwrap();
        writer.write(rows).unwrap();
        assert_eq!(writer.rows(), rows.len() as u64);
        writer.finish().unwrap()
    }

    #[test]
    fn auto_climbs_the_tiers() {
        assert_eq!(choose_format(None, 0, &tiers()).format, DataFormat::Xlsx);
        assert_eq!(choose_format(None, 100, &tiers()).format, DataFormat::Xlsx);
        assert_eq!(choose_format(None, 101, &tiers()).format, DataFormat::Csv);
        assert_eq!(choose_format(None, 1_001, &tiers()).format, DataFormat::CsvGz);
    }

    #[test]
    fn an_explicit_format_over_its_cutoff_is_switched_and_says_so() {
        let c = choose_format(Some(DataFormat::Xlsx), 500, &tiers());
        assert_eq!((c.format, c.switched_from), (DataFormat::Csv, Some(DataFormat::Xlsx)));
        let c = choose_format(Some(DataFormat::Csv), 5_000, &tiers());
        assert_eq!((c.format, c.switched_from), (DataFormat::CsvGz, Some(DataFormat::Csv)));
        let big = Tiers { xlsx_max_rows: 5_000_000, csv_max_rows: 9_000_000 };
        assert_eq!(choose_format(Some(DataFormat::Xlsx), 2_000_000, &big).format, DataFormat::Csv);
        assert_eq!(choose_format(Some(DataFormat::Json), 5_000, &tiers()).switched_from, None);
    }

    #[test]
    fn parse_knows_auto_and_rejects_unknown() {
        assert_eq!(DataFormat::parse("auto").unwrap(), None);
        assert_eq!(DataFormat::parse("excel").unwrap(), Some(DataFormat::Xlsx));
        assert_eq!(DataFormat::parse("csv.gz").unwrap(), Some(DataFormat::CsvGz));
        assert_eq!(DataFormat::parse("pdf").unwrap(), Some(DataFormat::Pdf));
        assert!(DataFormat::parse("docx").is_err());
    }

    #[test]
    fn an_empty_export_is_a_header_only_file() {
        assert_eq!(written(DataFormat::Csv, &["a", "b"], &[]), "\u{feff}a,b\n".as_bytes());
        assert_eq!(written(DataFormat::Json, &["a", "b"], &[]), b"[]");
        assert!(written(DataFormat::Xlsx, &["a", "b"], &[]).starts_with(b"PK"));
    }

    #[test]
    fn csv_gz_is_the_csv_bytes_compressed() {
        let rows = [
            json!({ "a": "a,b", "b": "say \"x\"" }),
            json!({ "a": "line\nbreak", "b": "😀" }),
            json!({ "a": "مرحبا", "b": 3.5 }),
            json!({ "b": null }),
        ];
        let csv = written(DataFormat::Csv, &["a", "b"], &rows);
        assert_eq!(
            String::from_utf8(csv.clone()).unwrap(),
            "\u{feff}a,b\n\"a,b\",\"say \"\"x\"\"\"\n\"line\nbreak\",😀\nمرحبا,3.5\n,\n"
        );
        let mut unzipped = Vec::new();
        flate2::read::GzDecoder::new(&written(DataFormat::CsvGz, &["a", "b"], &rows)[..])
            .read_to_end(&mut unzipped)
            .unwrap();
        assert_eq!(unzipped, csv);
    }

    #[test]
    fn json_round_trips_unicode_and_keeps_only_the_columns() {
        let rows = [json!({ "a": "😀 مرحبا", "b": 1, "secret": "x" }), json!({ "a": null, "b": true })];
        let back: Value = serde_json::from_slice(&written(DataFormat::Json, &["a", "b"], &rows)).unwrap();
        assert_eq!(back, json!([{ "a": "😀 مرحبا", "b": 1 }, { "a": null, "b": true }]));
    }

    #[test]
    fn xlsx_writes_formula_looking_text_as_text() {
        let bytes = written(DataFormat::Xlsx, &["a", "n"], &[json!({ "a": "=1+1", "n": 2 })]);
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut sheet = String::new();
        zip.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut sheet).unwrap();
        assert!(!sheet.contains("<f>"), "{sheet}");
        assert!(sheet.contains("=1+1"), "{sheet}");
        assert!(sheet.contains("<v>2</v>"), "{sheet}");
    }

    #[test]
    fn bytes_counts_the_file_written_so_far() {
        let rows = [json!({ "a": "x", "b": 1 }), json!({ "a": "y", "b": 2 })];
        for format in [DataFormat::Csv, DataFormat::CsvGz, DataFormat::Json] {
            let mut writer = RowWriter::new(format, vec!["a".into(), "b".into()]).unwrap();
            let header = writer.bytes();
            writer.write(&rows).unwrap();
            let so_far = writer.bytes();
            let file = writer.finish().unwrap().len() as u64;
            assert!(so_far <= file, "{format:?}: {so_far} > {file}");
            if format != DataFormat::CsvGz {
                assert!(so_far > header, "{format:?}");
                assert!(file - so_far <= 1, "{format:?}: only the closing bracket is left");
            }
        }
    }

    #[test]
    fn cells_are_quoted_when_they_need_it() {
        assert_eq!(csv_cell(&json!("plain")), "plain");
        assert_eq!(csv_cell(&json!("a,b")), "\"a,b\"");
        assert_eq!(csv_cell(&json!("say \"x\"")), "\"say \"\"x\"\"\"");
        assert_eq!(csv_cell(&json!(null)), "");
        assert_eq!(csv_cell(&json!(true)), "true");
        assert_eq!(csv_cell(&json!(3.5)), "3.5");
        assert_eq!(csv_cell(&json!({ "a": 1 })), "\"{\"\"a\"\":1}\"");
    }
}
