-- ================================================
-- An organization's edits to its active theme (see docs/architecture/customization.md).
--
-- One row per theme (`theme` is the theme name, or `_builtin` for the built-in default): the draft
-- being edited and the published override `GET /api/ui/theme` merges over the theme's tokens.
-- Every publish and revert adds a row to `ui_theme_override_versions`, which is also the audit trail.
-- ================================================
DEFINE TABLE IF NOT EXISTS ui_theme_overrides SCHEMAFULL;

DEFINE FIELD IF NOT EXISTS theme ON TABLE ui_theme_overrides TYPE string;
DEFINE FIELD IF NOT EXISTS draft ON TABLE ui_theme_overrides TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS published ON TABLE ui_theme_overrides TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS version ON TABLE ui_theme_overrides TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS draft_by ON TABLE ui_theme_overrides TYPE option<string>;
DEFINE FIELD IF NOT EXISTS published_by ON TABLE ui_theme_overrides TYPE option<string>;
DEFINE FIELD IF NOT EXISTS published_at ON TABLE ui_theme_overrides TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE ui_theme_overrides TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD IF NOT EXISTS date_updated ON TABLE ui_theme_overrides TYPE datetime VALUE time::now();

DEFINE INDEX IF NOT EXISTS ui_theme_overrides_theme ON TABLE ui_theme_overrides COLUMNS theme UNIQUE;

DEFINE TABLE IF NOT EXISTS ui_theme_override_versions SCHEMAFULL;

DEFINE FIELD IF NOT EXISTS theme ON TABLE ui_theme_override_versions TYPE string;
DEFINE FIELD IF NOT EXISTS version ON TABLE ui_theme_override_versions TYPE int;
DEFINE FIELD IF NOT EXISTS document ON TABLE ui_theme_override_versions TYPE object FLEXIBLE;
-- `publish`, `revert` or `reset`.
DEFINE FIELD IF NOT EXISTS action ON TABLE ui_theme_override_versions TYPE string;
DEFINE FIELD IF NOT EXISTS author ON TABLE ui_theme_override_versions TYPE string;
DEFINE FIELD IF NOT EXISTS reason ON TABLE ui_theme_override_versions TYPE option<string>;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE ui_theme_override_versions TYPE datetime DEFAULT time::now() READONLY;

DEFINE INDEX IF NOT EXISTS ui_theme_override_versions_theme ON TABLE ui_theme_override_versions COLUMNS theme, version UNIQUE;
