//! Typst itself: the small world a template sees, and compiling it to PDF.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value as Json;
use typst::diag::{FileError, FileResult, PackageError, SourceDiagnostic};
use typst::foundations::{Array, Bytes, Datetime, Dict, Duration, Label, Selector, Str, Value};
use typst::introspection::Introspector;
use typst::layout::PageRanges;
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::{LazyHash, PicoStr};
use typst::{Library, LibraryExt, World, WorldExt};
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;

use crate::{DocumentError, Job, Rendered};

struct TemplateWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    main: Source,
    files: HashMap<FileId, Bytes>,
}

/// The fonts in the binary. System fonts are never used: a document looks the same on every server.
fn built_in_fonts() -> &'static [Font] {
    static FONTS: OnceLock<Vec<Font>> = OnceLock::new();
    FONTS.get_or_init(|| typst_assets::fonts().flat_map(|data| Font::iter(Bytes::new(data))).collect())
}

fn file_id(path: &str) -> Result<FileId, DocumentError> {
    let path = VirtualPath::new(path).map_err(|_| DocumentError::Template(format!("`{path}` is not a usable file path")))?;
    Ok(FileId::new(RootedPath::new(VirtualRoot::Project, path)))
}

/// Written out rather than deserialized: another crate's `serde_json/arbitrary_precision` would turn numbers into maps.
fn value_of(json: &Json) -> Value {
    match json {
        Json::Null => Value::None,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n.as_i64().map(Value::Int).unwrap_or_else(|| Value::Float(n.as_f64().unwrap_or_default())),
        Json::String(s) => Value::Str(s.as_str().into()),
        Json::Array(items) => Value::Array(items.iter().map(value_of).collect::<Array>()),
        Json::Object(map) => Value::Dict(map.iter().map(|(k, v)| (Str::from(k.as_str()), value_of(v))).collect::<Dict>()),
    }
}

impl TemplateWorld {
    fn new(job: &Job) -> Result<Self, DocumentError> {
        let mut fonts: Vec<Font> = Vec::new();
        let mut files = HashMap::new();
        for (name, content) in &job.files {
            let bytes = Bytes::new(content.clone());
            let lower = name.to_ascii_lowercase();
            if [".ttf", ".otf", ".ttc"].iter().any(|end| lower.ends_with(end)) {
                fonts.extend(Font::iter(bytes.clone()));
            }
            files.insert(file_id(name)?, bytes);
        }
        fonts.extend(built_in_fonts().iter().cloned());
        let mut inputs = Dict::new();
        inputs.insert("data".into(), value_of(&job.data));
        Ok(TemplateWorld {
            library: LazyHash::new(Library::builder().with_inputs(inputs).build()),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            main: Source::new(file_id(&job.name)?, job.source.clone()),
            files,
        })
    }

    /// Typst's message with the file, line and column it is about, and its hints.
    fn explain(&self, errors: &[SourceDiagnostic]) -> DocumentError {
        let lines: Vec<String> = errors
            .iter()
            .take(5)
            .map(|error| {
                let place = error.span.id().and_then(|id| {
                    let (line, column) = self.source(id).ok()?.lines().byte_to_line_column(self.range(error.span)?.start)?;
                    Some(format!("{}:{}:{}: ", id.get().vpath().get_without_slash(), line + 1, column + 1))
                });
                let hints: String = error.hints.iter().map(|hint| format!(" ({})", hint.v)).collect();
                format!("{}{}{hints}", place.unwrap_or_default(), error.message)
            })
            .collect();
        DocumentError::Template(lines.join("; "))
    }
}

impl World for TemplateWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.main.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            return Ok(self.main.clone());
        }
        let bytes = self.file(id)?;
        let text = bytes.as_str().map_err(|_| FileError::InvalidUtf8)?;
        Ok(Source::new(id, text.to_string()))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if !matches!(id.get().root(), VirtualRoot::Project) {
            return Err(FileError::Package(PackageError::Other(Some("Typst packages are not available; put the file in the plugin's documents folder".into()))));
        }
        self.files.get(&id).cloned().ok_or_else(|| FileError::NotFound(id.get().vpath().get_without_slash().into()))
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        use chrono::Datelike;
        let now = chrono::Utc::now();
        Datetime::from_ymd(now.year(), now.month() as u8, now.day() as u8)
    }
}

/// How many `<row>` marks are on the last page.
fn rows_on_last_page(document: &PagedDocument) -> usize {
    let Some(label) = Label::new(PicoStr::intern("row")) else { return 0 };
    let introspector = document.introspector();
    let last = document.pages().len();
    introspector
        .query(&Selector::Label(label))
        .iter()
        .filter(|mark| mark.location().and_then(|at| introspector.page(at)).is_some_and(|page| page.get() == last))
        .count()
}

/// Compile in this process. Only the worker and tests should reach this without a time limit.
pub fn compile(job: &Job) -> Result<Rendered, DocumentError> {
    let world = TemplateWorld::new(job)?;
    let document: PagedDocument = typst::compile(&world).output.map_err(|errors| world.explain(&errors))?;
    let mut pages = document.pages().len();
    let rows_left = if job.more_follows && pages > 1 { rows_on_last_page(&document) } else { 0 };
    if rows_left > 0 {
        pages -= 1;
    }
    let options = PdfOptions {
        page_ranges: (rows_left > 0).then(|| PageRanges::new(vec![None..=std::num::NonZeroUsize::new(pages)])),
        // The parts of a long table are joined, which would leave their accessibility tags dangling.
        tagged: job.data.get("first_page").is_none(),
        ..PdfOptions::default()
    };
    let pdf = typst_pdf::pdf(&document, &options).map_err(|errors| world.explain(&errors))?;
    // Typst keeps what it computed for the next run; here there is none.
    typst::comemo::evict(0);
    Ok(Rendered { pdf, pages, rows_left })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn job(source: &str, data: Json) -> Job {
        Job { name: "invoices/standard.typ".into(), source: source.into(), data, ..Job::default() }
    }

    fn text(pdf: &[u8]) -> String {
        let document = lopdf::Document::load_mem(pdf).unwrap();
        document.extract_text(&document.get_pages().into_keys().collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn a_template_prints_its_data_with_its_own_files() {
        let mut job = job(
            "#import \"parts/head.typ\": head\n#head(sys.inputs.data.number)\n#image(\"/logo.svg\", width: 1cm)\n#sys.inputs.data.customer #sys.inputs.data.total",
            json!({ "number": "INV-0042", "customer": "Müller ₦", "total": 12.5 }),
        );
        job.files.insert("invoices/parts/head.typ".into(), b"#let head(n) = [= Invoice #n]".to_vec());
        job.files.insert("logo.svg".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9"/></svg>"#.to_vec());
        let done = compile(&job).unwrap();
        assert!(done.pdf.starts_with(b"%PDF"));
        assert_eq!(done.pages, 1);
        let text = text(&done.pdf);
        for part in ["INV-0042", "Müller", "₦", "12.5"] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }

    #[test]
    fn a_mistake_says_where_it_is() {
        let error = compile(&job("Hello\n#sys.inputs.data.nubmer", json!({ "number": 1 }))).unwrap_err().to_string();
        assert!(error.starts_with("invoices/standard.typ:2:") && error.contains("nubmer"), "{error}");
    }

    #[test]
    fn a_template_reaches_no_package_and_no_file_it_was_not_given() {
        for source in ["#import \"@preview/cetz:0.3.0\": *", "#read(\"/etc/passwd\")", "#read(\"../../secret\")"] {
            assert!(matches!(compile(&job(source, json!({}))), Err(DocumentError::Template(_))), "{source}");
        }
    }
}
