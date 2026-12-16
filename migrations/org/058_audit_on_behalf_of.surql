-- Whose change or button started an automation's access (see docs/architecture/automation.md). Sealed
-- into the audit chain with the row when present.
DEFINE FIELD IF NOT EXISTS on_behalf_of ON TABLE data_access TYPE option<string | NONE>;
