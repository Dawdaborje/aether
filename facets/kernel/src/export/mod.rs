//! Exporting records to a file (see `docs/architecture/import_export.md`).
//!
//! * [`job`]: an export as a job: the row that says who may download the file and until when, and the
//!   background run for exports too large to write while the caller waits.

pub mod job;
