//! Exporting records to a file (see `docs/architecture/import_export.md`).
//!
//! * [`job`]: an export too large to write while the caller waits, as a scheduler job. The job row
//!   and the download check are in `aether_kernel::export::job`.

pub mod job;
