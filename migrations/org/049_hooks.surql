-- ================================================
-- Save hooks (see docs/architecture/customization.md, "Hooks").
--
-- `hooks`: one row per hook, a Rhai or Lua script bound to a model (its table id, `mdl_…`) and an
-- event (`before_save` or `after_save`), with the capabilities an administrator approved for it.
-- A hook runs as the person saving and never with more than they have. `errors` counts failures
-- in a row; at the limit the kernel disables the hook and says why in `disabled_reason`.
-- `hook_versions` keeps every saved version (the audit trail); `hook_runs` logs each run.
-- ================================================
DEFINE TABLE IF NOT EXISTS hooks SCHEMAFULL;

DEFINE FIELD IF NOT EXISTS label ON TABLE hooks TYPE string;
DEFINE FIELD IF NOT EXISTS model ON TABLE hooks TYPE string;
-- `before_save` or `after_save`.
DEFINE FIELD IF NOT EXISTS event ON TABLE hooks TYPE string;
-- `rhai` or `lua`.
DEFINE FIELD IF NOT EXISTS language ON TABLE hooks TYPE string;
DEFINE FIELD IF NOT EXISTS source ON TABLE hooks TYPE string;
DEFINE FIELD IF NOT EXISTS capabilities ON TABLE hooks TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS enabled ON TABLE hooks TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS sort ON TABLE hooks TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS version ON TABLE hooks TYPE int DEFAULT 1;
DEFINE FIELD IF NOT EXISTS errors ON TABLE hooks TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS disabled_reason ON TABLE hooks TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_by ON TABLE hooks TYPE string;
DEFINE FIELD IF NOT EXISTS updated_by ON TABLE hooks TYPE string;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE hooks TYPE datetime DEFAULT time::now() READONLY;
DEFINE FIELD IF NOT EXISTS date_updated ON TABLE hooks TYPE datetime VALUE time::now();

DEFINE INDEX IF NOT EXISTS hooks_model ON TABLE hooks COLUMNS model, event, enabled;

DEFINE TABLE IF NOT EXISTS hook_versions SCHEMAFULL;

DEFINE FIELD IF NOT EXISTS hook ON TABLE hook_versions TYPE record<hooks>;
DEFINE FIELD IF NOT EXISTS version ON TABLE hook_versions TYPE int;
DEFINE FIELD IF NOT EXISTS source ON TABLE hook_versions TYPE string;
DEFINE FIELD IF NOT EXISTS capabilities ON TABLE hook_versions TYPE array<string> DEFAULT [];
-- `save`, `enable`, `disable` or `auto_disable`.
DEFINE FIELD IF NOT EXISTS action ON TABLE hook_versions TYPE string;
DEFINE FIELD IF NOT EXISTS author ON TABLE hook_versions TYPE string;
DEFINE FIELD IF NOT EXISTS reason ON TABLE hook_versions TYPE option<string>;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE hook_versions TYPE datetime DEFAULT time::now() READONLY;

DEFINE INDEX IF NOT EXISTS hook_versions_hook ON TABLE hook_versions COLUMNS hook, version;

DEFINE TABLE IF NOT EXISTS hook_runs SCHEMAFULL;

DEFINE FIELD IF NOT EXISTS hook ON TABLE hook_runs TYPE record<hooks>;
DEFINE FIELD IF NOT EXISTS version ON TABLE hook_runs TYPE int;
DEFINE FIELD IF NOT EXISTS event ON TABLE hook_runs TYPE string;
DEFINE FIELD IF NOT EXISTS record ON TABLE hook_runs TYPE option<string>;
DEFINE FIELD IF NOT EXISTS actor ON TABLE hook_runs TYPE string;
-- `ok`, `refused` (the hook called `fail`) or `error`.
DEFINE FIELD IF NOT EXISTS outcome ON TABLE hook_runs TYPE string;
DEFINE FIELD IF NOT EXISTS message ON TABLE hook_runs TYPE option<string>;
DEFINE FIELD IF NOT EXISTS ms ON TABLE hook_runs TYPE int;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE hook_runs TYPE datetime DEFAULT time::now() READONLY;

DEFINE INDEX IF NOT EXISTS hook_runs_hook ON TABLE hook_runs COLUMNS hook, date_created;
