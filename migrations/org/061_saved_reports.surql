-- ================================================
-- Saved reports and their snapshots (see docs/architecture/views_reports.md).
--
-- `saved_reports`: only the query is stored; running it reads as the viewer. `plugin` is the plugin
-- whose model names the query uses. `visibility` is `private`, `org` or `role:<role>`.
-- `report_snapshots`: the figures one run saw, kept for whoever took it.
-- ================================================
-- Schemaless with typed fields, so the objects inside `query`, `rows` and `total` keep their keys.
DEFINE TABLE IF NOT EXISTS saved_reports;

DEFINE FIELD IF NOT EXISTS plugin ON TABLE saved_reports TYPE string;
DEFINE FIELD IF NOT EXISTS owner ON TABLE saved_reports TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE saved_reports TYPE string;
DEFINE FIELD IF NOT EXISTS query ON TABLE saved_reports TYPE object;
DEFINE FIELD IF NOT EXISTS view ON TABLE saved_reports TYPE string DEFAULT 'table';
DEFINE FIELD IF NOT EXISTS visibility ON TABLE saved_reports TYPE string DEFAULT 'private';
DEFINE FIELD IF NOT EXISTS date_updated ON TABLE saved_reports TYPE datetime VALUE time::now();

DEFINE INDEX IF NOT EXISTS saved_reports_plugin_owner ON TABLE saved_reports COLUMNS plugin, owner;

DEFINE TABLE IF NOT EXISTS report_snapshots;

DEFINE FIELD IF NOT EXISTS report ON TABLE report_snapshots TYPE string;
DEFINE FIELD IF NOT EXISTS taken_by ON TABLE report_snapshots TYPE string;
DEFINE FIELD IF NOT EXISTS system ON TABLE report_snapshots TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS taken_at ON TABLE report_snapshots TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD IF NOT EXISTS rows ON TABLE report_snapshots TYPE array<object>;
DEFINE FIELD IF NOT EXISTS total ON TABLE report_snapshots TYPE object;

DEFINE INDEX IF NOT EXISTS report_snapshots_report ON TABLE report_snapshots COLUMNS report, taken_at;
