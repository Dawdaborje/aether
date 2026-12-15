-- The run log of automations: one row per automation per triggering write, from dispatch to the
-- end (see docs/architecture/automation.md). Written only by the kernel.
DEFINE TABLE IF NOT EXISTS automation_runs;
DEFINE FIELD IF NOT EXISTS plugin ON TABLE automation_runs TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE automation_runs TYPE string;
DEFINE FIELD IF NOT EXISTS version ON TABLE automation_runs TYPE string;
DEFINE FIELD IF NOT EXISTS outcome ON TABLE automation_runs TYPE string;
DEFINE FIELD IF NOT EXISTS record ON TABLE automation_runs TYPE string;
DEFINE FIELD IF NOT EXISTS depth ON TABLE automation_runs TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS queued_at ON TABLE automation_runs TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS automation_runs_date ON TABLE automation_runs COLUMNS queued_at;
DEFINE INDEX IF NOT EXISTS automation_runs_of ON TABLE automation_runs COLUMNS plugin, name, queued_at;
