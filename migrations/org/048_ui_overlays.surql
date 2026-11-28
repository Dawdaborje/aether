-- ================================================
-- An organization's overlays on plugin pages (see docs/architecture/customization.md, "Overlays").
--
-- One row per overlay: the page route it changes, the roles it is for (empty: everyone), its
-- place among the page's overlays, the draft being edited and the published document that
-- `GET /api/ui/pages/{route}` applies. Every publish and revert adds a row to
-- `ui_overlay_versions`, which is also the audit trail.
-- ================================================
DEFINE TABLE IF NOT EXISTS ui_overlays SCHEMAFULL;

DEFINE FIELD IF NOT EXISTS page ON TABLE ui_overlays TYPE string;
DEFINE FIELD IF NOT EXISTS model ON TABLE ui_overlays TYPE option<string>;
DEFINE FIELD IF NOT EXISTS label ON TABLE ui_overlays TYPE string;
DEFINE FIELD IF NOT EXISTS roles ON TABLE ui_overlays TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS sort ON TABLE ui_overlays TYPE int DEFAULT 0;
-- `active` or `archived`.
DEFINE FIELD IF NOT EXISTS state ON TABLE ui_overlays TYPE string DEFAULT 'active';
DEFINE FIELD IF NOT EXISTS schema_version ON TABLE ui_overlays TYPE int DEFAULT 1;
DEFINE FIELD IF NOT EXISTS draft ON TABLE ui_overlays TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS published ON TABLE ui_overlays TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS version ON TABLE ui_overlays TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS created_by ON TABLE ui_overlays TYPE string;
DEFINE FIELD IF NOT EXISTS draft_by ON TABLE ui_overlays TYPE option<string>;
DEFINE FIELD IF NOT EXISTS published_by ON TABLE ui_overlays TYPE option<string>;
DEFINE FIELD IF NOT EXISTS published_at ON TABLE ui_overlays TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE ui_overlays TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD IF NOT EXISTS date_updated ON TABLE ui_overlays TYPE datetime VALUE time::now();

DEFINE INDEX IF NOT EXISTS ui_overlays_page ON TABLE ui_overlays COLUMNS page, state;

DEFINE TABLE IF NOT EXISTS ui_overlay_versions SCHEMAFULL;

DEFINE FIELD IF NOT EXISTS overlay ON TABLE ui_overlay_versions TYPE record<ui_overlays>;
DEFINE FIELD IF NOT EXISTS version ON TABLE ui_overlay_versions TYPE int;
DEFINE FIELD IF NOT EXISTS document ON TABLE ui_overlay_versions TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS roles ON TABLE ui_overlay_versions TYPE array<string> DEFAULT [];
-- `publish`, `revert`, `import` or `archive`.
DEFINE FIELD IF NOT EXISTS action ON TABLE ui_overlay_versions TYPE string;
DEFINE FIELD IF NOT EXISTS author ON TABLE ui_overlay_versions TYPE string;
DEFINE FIELD IF NOT EXISTS reason ON TABLE ui_overlay_versions TYPE option<string>;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE ui_overlay_versions TYPE datetime DEFAULT time::now() READONLY;

DEFINE INDEX IF NOT EXISTS ui_overlay_versions_overlay ON TABLE ui_overlay_versions COLUMNS overlay, version UNIQUE;
