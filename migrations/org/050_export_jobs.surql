-- ================================================
-- Exports: records written to a file (see docs/architecture/import_export.md)
--
-- export_jobs  one row per written or queued export: who asked, what for (`plan`), how far it got, the
--              file it came to and until when that person may download it. Expired rows and their
--              files are deleted. Written only by the kernel.
-- ================================================

DEFINE TABLE IF NOT EXISTS export_jobs;
DEFINE FIELD IF NOT EXISTS ulid ON TABLE export_jobs TYPE string;
DEFINE FIELD IF NOT EXISTS plugin ON TABLE export_jobs TYPE string;
DEFINE FIELD IF NOT EXISTS model ON TABLE export_jobs TYPE string;
-- users:… of the person who asked; only they may download the file, and a background export reads as them.
DEFINE FIELD IF NOT EXISTS user ON TABLE export_jobs TYPE string;
-- { model, filter, columns, format, switched_from }
DEFINE FIELD IF NOT EXISTS plan ON TABLE export_jobs TYPE object;
-- "queued" | "running" | "done" | "failed"
DEFINE FIELD IF NOT EXISTS status ON TABLE export_jobs TYPE string;
DEFINE FIELD IF NOT EXISTS format ON TABLE export_jobs TYPE string;
DEFINE FIELD IF NOT EXISTS rows ON TABLE export_jobs TYPE option<int | NONE>;
DEFINE FIELD IF NOT EXISTS bytes ON TABLE export_jobs TYPE option<int | NONE>;
-- The file in the plugin's own storage (plugins/<plugin>/<storage_key>).
DEFINE FIELD IF NOT EXISTS storage_key ON TABLE export_jobs TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS error ON TABLE export_jobs TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS callback ON TABLE export_jobs TYPE option<object | NONE>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE export_jobs TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS finished_at ON TABLE export_jobs TYPE option<datetime | NONE>;
-- 24 h after it was asked for, then again 24 h after the file was written.
DEFINE FIELD IF NOT EXISTS expires_at ON TABLE export_jobs TYPE datetime;
DEFINE INDEX IF NOT EXISTS export_jobs_ulid ON TABLE export_jobs COLUMNS ulid UNIQUE;
DEFINE INDEX IF NOT EXISTS export_jobs_expires_at ON TABLE export_jobs COLUMNS expires_at;
