-- ================================================
-- Pinned and emailed saved reports (see docs/architecture/views_reports.md).
--
-- `saved_reports.pinned`: shown by `report::board`. `report_mail`: one person's wish to get a report
-- by email; `token` ties the chain of jobs to the current wish, so a changed or removed one ends it.
-- ================================================
DEFINE FIELD IF NOT EXISTS pinned ON TABLE saved_reports TYPE bool DEFAULT false;

DEFINE TABLE IF NOT EXISTS report_mail;

DEFINE FIELD IF NOT EXISTS report ON TABLE report_mail TYPE string;
DEFINE FIELD IF NOT EXISTS user ON TABLE report_mail TYPE string;
DEFINE FIELD IF NOT EXISTS every ON TABLE report_mail TYPE string;
DEFINE FIELD IF NOT EXISTS token ON TABLE report_mail TYPE string;

DEFINE INDEX IF NOT EXISTS report_mail_once ON TABLE report_mail COLUMNS report, user UNIQUE;
