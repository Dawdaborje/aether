-- ================================================
-- Saved views of lists and per-person interface preferences (see docs/architecture/customization.md).
--
-- `ui_views`: a search (filter, free text, grouping), an order and the columns, for one person
-- (`visibility = 'private'`) or shared with a role (`role:<role>`) or the organization (`org`). Only
-- the query is stored; the list runs it as the viewer. `legacy_id` is the core `search_favorites`
-- row a view was copied from.
--
-- `user_ui_prefs`: small per-person choices of the web app (folded sidebar, pinned pages, open tabs,
-- list columns), one value per key, so they follow the person to another device.
-- ================================================
-- Schemaless with typed fields, so the objects inside `columns` and `value` keep their keys.
DEFINE TABLE IF NOT EXISTS ui_views;

DEFINE FIELD IF NOT EXISTS owner ON TABLE ui_views TYPE string;
DEFINE FIELD IF NOT EXISTS model ON TABLE ui_views TYPE string;
DEFINE FIELD IF NOT EXISTS label ON TABLE ui_views TYPE string;
DEFINE FIELD IF NOT EXISTS filter ON TABLE ui_views TYPE object DEFAULT {};
DEFINE FIELD IF NOT EXISTS q ON TABLE ui_views TYPE option<string>;
DEFINE FIELD IF NOT EXISTS group_by ON TABLE ui_views TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS sort_order ON TABLE ui_views TYPE option<string>;
DEFINE FIELD IF NOT EXISTS columns ON TABLE ui_views TYPE option<array<object>>;
DEFINE FIELD IF NOT EXISTS visibility ON TABLE ui_views TYPE string DEFAULT 'private';
DEFINE FIELD IF NOT EXISTS is_default ON TABLE ui_views TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS legacy_id ON TABLE ui_views TYPE option<string>;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE ui_views TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD IF NOT EXISTS date_updated ON TABLE ui_views TYPE datetime DEFAULT time::now();

DEFINE INDEX IF NOT EXISTS ui_views_owner_model ON TABLE ui_views COLUMNS owner, model;
DEFINE INDEX IF NOT EXISTS ui_views_model_visibility ON TABLE ui_views COLUMNS model, visibility;

DEFINE TABLE IF NOT EXISTS user_ui_prefs;

DEFINE FIELD IF NOT EXISTS user_id ON TABLE user_ui_prefs TYPE string;
DEFINE FIELD IF NOT EXISTS key ON TABLE user_ui_prefs TYPE string;
DEFINE FIELD IF NOT EXISTS value ON TABLE user_ui_prefs TYPE any;
DEFINE FIELD IF NOT EXISTS date_updated ON TABLE user_ui_prefs TYPE datetime VALUE time::now();

DEFINE INDEX IF NOT EXISTS user_ui_prefs_user_key ON TABLE user_ui_prefs COLUMNS user_id, key UNIQUE;
