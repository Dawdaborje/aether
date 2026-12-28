//! A table of any length as one PDF: rendered [`PART_ROWS`] rows at a time and joined, so memory holds one
//! part and the finished pages, never the whole table.

use lopdf::{Document, Object, ObjectId, dictionary};
use serde_json::{Value, json};

use crate::{DocumentError, Job, Limits, render};

/// Rows rendered at once.
const PART_ROWS: usize = 2_000;

/// Takes rows as they arrive; [`Parts::finish`] gives the file. The template gets `data.rows` with the rows
/// of the part, `data.first_row` and `data.first_page` (from 1), beside the job's own data.
pub struct Parts {
    job: Job,
    limits: Limits,
    waiting: Vec<Value>,
    joined: Joined,
    pages: usize,
    rows_done: usize,
}

impl Parts {
    pub fn new(job: Job, limits: Limits) -> Result<Parts, DocumentError> {
        if !job.data.is_object() {
            return Err(DocumentError::Template("the data of a table must be an object".into()));
        }
        Ok(Parts { job, limits, waiting: Vec::new(), joined: Joined::default(), pages: 0, rows_done: 0 })
    }

    pub async fn write(&mut self, rows: Vec<Value>) -> Result<(), DocumentError> {
        self.waiting.extend(rows);
        // Strictly more, so the last part always has rows and `finish` never prints an empty one.
        while self.waiting.len() > PART_ROWS {
            let left = self.part(PART_ROWS, true).await?;
            self.waiting.drain(..PART_ROWS - left);
        }
        Ok(())
    }

    /// Rows taken so far.
    pub fn rows(&self) -> u64 {
        (self.rows_done + self.waiting.len()) as u64
    }

    /// Bytes of the finished parts.
    pub fn bytes(&self) -> u64 {
        self.joined.bytes
    }

    pub async fn finish(mut self) -> Result<Vec<u8>, DocumentError> {
        self.part(self.waiting.len(), false).await?;
        let joined = self.joined;
        tokio::task::spawn_blocking(move || joined.save()).await.map_err(|e| DocumentError::Failed(e.to_string()))?
    }

    async fn part(&mut self, count: usize, more_follows: bool) -> Result<usize, DocumentError> {
        let mut job = self.job.clone();
        job.more_follows = more_follows;
        job.data["rows"] = Value::Array(self.waiting[..count].to_vec());
        job.data["first_row"] = json!(self.rows_done + 1);
        job.data["first_page"] = json!(self.pages + 1);
        let done = render(job, self.limits).await?;
        // A template that marks a row more than once would otherwise never advance.
        let left = if done.rows_left < count { done.rows_left } else { 0 };
        if left != done.rows_left {
            return Err(DocumentError::Template("mark each row once with `#metadata(none)<row>`".into()));
        }
        self.pages += done.pages;
        self.rows_done += count - left;
        let mut joined = std::mem::take(&mut self.joined);
        self.joined = tokio::task::spawn_blocking(move || joined.add(&done.pdf).map(|()| joined))
            .await
            .map_err(|e| DocumentError::Failed(e.to_string()))??;
        Ok(left)
    }
}

struct Joined {
    document: Document,
    pages: Vec<Object>,
    bytes: u64,
}

impl Default for Joined {
    fn default() -> Self {
        Joined { document: Document::with_version("1.7"), pages: Vec::new(), bytes: 0 }
    }
}

impl Joined {
    fn add(&mut self, pdf: &[u8]) -> Result<(), DocumentError> {
        let failed = |e: lopdf::Error| DocumentError::Failed(format!("joining the pages: {e}"));
        let mut part = Document::load_mem(pdf).map_err(failed)?;
        // Object 1 is kept for the page tree every page points at.
        part.renumber_objects_with(self.document.max_id.max(1) + 1);
        let pages: Vec<ObjectId> = part.get_pages().into_values().collect();
        for id in &pages {
            part.get_dictionary_mut(*id).map_err(failed)?.set("Parent", Object::Reference((1, 0)));
        }
        self.document.max_id = part.max_id;
        self.document.objects.extend(part.objects.into_iter().filter(|(_, object)| {
            !matches!(object.type_name(), Ok(b"Catalog" | b"Pages" | b"Outlines" | b"ObjStm" | b"XRef"))
        }));
        self.pages.extend(pages.into_iter().map(Object::Reference));
        self.bytes += pdf.len() as u64;
        Ok(())
    }

    fn save(mut self) -> Result<Vec<u8>, DocumentError> {
        let count = self.pages.len() as i64;
        self.document.objects.insert((1, 0), Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => self.pages, "Count" => count }));
        let catalog = self.document.add_object(dictionary! { "Type" => "Catalog", "Pages" => Object::Reference((1, 0)) });
        self.document.trailer.set("Root", catalog);
        let mut out = Vec::new();
        self.document.save_to(&mut out).map_err(|e| DocumentError::Failed(e.to_string()))?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TABLE_TEMPLATE;

    fn table(source: &str) -> Parts {
        let columns = json!([{ "field": "n", "label": "No" }, { "field": "name", "label": "Name" }]);
        let job = Job { name: "t.typ".into(), source: source.into(), data: json!({ "title": "Members", "columns": columns }), ..Job::default() };
        Parts::new(job, Limits::default()).unwrap()
    }

    fn pages(pdf: &[u8]) -> Vec<String> {
        let document = Document::load_mem(pdf).unwrap();
        document.get_pages().into_keys().map(|page| document.extract_text(&[page]).unwrap()).collect()
    }

    #[tokio::test]
    async fn a_long_table_is_one_file_with_every_row_once_and_no_half_empty_page() {
        let mut parts = table(TABLE_TEMPLATE);
        for start in (0..4_500).step_by(500) {
            parts.write((start..start + 500).map(|n| json!({ "n": format!("row{n:05}"), "name": "Müller" })).collect()).await.unwrap();
        }
        assert_eq!(parts.rows(), 4_500);
        let pages = pages(&parts.finish().await.unwrap());
        let found: Vec<String> = pages.iter().flat_map(|page| page.split_whitespace().filter(|w| w.starts_with("row")).map(str::to_string).collect::<Vec<_>>()).collect();
        assert_eq!(found, (0..4_500).map(|n| format!("row{n:05}")).collect::<Vec<_>>());
        let per_page: Vec<usize> = pages.iter().map(|page| page.matches("row").count()).collect();
        let full = per_page[1];
        assert!(per_page[1..per_page.len() - 1].iter().all(|n| *n == full), "{per_page:?}");
        assert_eq!(pages.iter().filter(|page| page.contains("Members")).count(), 1, "the title is on the first page only");
        assert!(pages.iter().all(|page| page.contains("Name")), "the header is on every page");
        assert!(pages[per_page.len() - 1].trim_end().ends_with(&per_page.len().to_string()), "pages are numbered through");
    }

    #[tokio::test]
    async fn an_empty_table_is_still_a_page() {
        assert_eq!(pages(&table(TABLE_TEMPLATE).finish().await.unwrap()).len(), 1);
    }

    #[tokio::test]
    async fn a_template_without_marks_still_prints_every_row() {
        let mut parts = table("#for row in sys.inputs.data.rows [#row.n \\ ]");
        parts.write((0..2_100).map(|n| json!({ "n": format!("row{n:05}") })).collect()).await.unwrap();
        assert_eq!(pages(&parts.finish().await.unwrap()).concat().matches("row").count(), 2_100);
    }
}
