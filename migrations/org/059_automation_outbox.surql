-- One row per written record of a model with automations, made in the same transaction as the write
-- (see docs/architecture/automation.md). The scheduler turns each into jobs and removes it. Written
-- only by the kernel.
DEFINE TABLE IF NOT EXISTS automation_outbox;
DEFINE FIELD IF NOT EXISTS model ON TABLE automation_outbox TYPE string;
DEFINE FIELD IF NOT EXISTS record ON TABLE automation_outbox TYPE string;
DEFINE FIELD IF NOT EXISTS op ON TABLE automation_outbox TYPE string;
DEFINE FIELD IF NOT EXISTS record_before ON TABLE automation_outbox TYPE option<object>;
DEFINE FIELD IF NOT EXISTS record_after ON TABLE automation_outbox TYPE option<object>;
DEFINE FIELD IF NOT EXISTS changed ON TABLE automation_outbox TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS actor ON TABLE automation_outbox TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS on_behalf_of ON TABLE automation_outbox TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS depth ON TABLE automation_outbox TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS chain ON TABLE automation_outbox TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS request_id ON TABLE automation_outbox TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE automation_outbox TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS automation_outbox_date ON TABLE automation_outbox COLUMNS created_at;
