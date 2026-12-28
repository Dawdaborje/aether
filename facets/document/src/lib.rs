//! Documents from a template and data: Typst (`.typ`) to PDF.
//!
//! A template is a program and could loop or use all memory, so [`render`] runs it in a child process of
//! the same binary, with a time and a memory limit, no environment, no network and no files but the ones
//! it is given. The binary's `main` calls [`worker::run_if_asked`] first, which also makes [`render`] use
//! the child; without that call (tests, tools) rendering runs in this process.
//!
//! [`Parts`] prints a table of any length: a few rows at a time, joined into one file.

mod engine;
mod parts;
pub mod worker;

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use parts::Parts;
pub use worker::render;

/// The built-in template of a plain table. Its data is `{ title, columns: [{ field, label }], rows }`.
pub const TABLE_TEMPLATE: &str = include_str!("../templates/table.typ");

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum DocumentError {
    /// The template or its data is wrong; the message says where.
    #[error("{0}")]
    Template(String),
    #[error("rendering took longer than {0} s")]
    TooSlow(u64),
    #[error("the document is larger than {0} MB")]
    TooLarge(u64),
    /// The renderer could not run or stopped, most likely for want of memory.
    #[error("the document could not be rendered: {0}")]
    Failed(String),
}

/// One document to render.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Job {
    /// The template's own path among `files`, for relative imports and error messages (`invoices/standard.typ`).
    pub name: String,
    pub source: String,
    /// What the template reads as `sys.inputs.data`.
    pub data: Value,
    /// Every file the template may load, by path. A `.ttf`, `.otf` or `.ttc` is also a font it may use.
    #[serde(with = "files_base64")]
    pub files: BTreeMap<String, Vec<u8>>,
    /// More of the same table follows: when the last page holds rows marked `<row>`, it is left out and
    /// those rows are counted in [`Rendered::rows_left`], so the next part starts with them.
    pub more_follows: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rendered {
    pub pdf: Vec<u8>,
    pub pages: usize,
    pub rows_left: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub time: Duration,
    pub memory_mb: u64,
    pub output_mb: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { time: Duration::from_secs(20), memory_mb: 1024, output_mb: 25 }
    }
}

mod files_base64 {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::de::Error;

    pub fn serialize<S: serde::Serializer>(files: &BTreeMap<String, Vec<u8>>, to: S) -> Result<S::Ok, S::Error> {
        to.collect_map(files.iter().map(|(name, bytes)| (name, STANDARD.encode(bytes))))
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(from: D) -> Result<BTreeMap<String, Vec<u8>>, D::Error> {
        BTreeMap::<String, String>::deserialize(from)?
            .into_iter()
            .map(|(name, text)| Ok((name, STANDARD.decode(text).map_err(D::Error::custom)?)))
            .collect()
    }
}
