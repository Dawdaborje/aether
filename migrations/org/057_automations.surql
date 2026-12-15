-- Automations installed in the organization (see docs/architecture/automation.md). Written only by the
-- kernel. Every definition version is kept; `active` marks the installed one.

DEFINE TABLE IF NOT EXISTS automation_definitions;
DEFINE FIELD IF NOT EXISTS plugin ON TABLE automation_definitions TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE automation_definitions TYPE string;
DEFINE FIELD IF NOT EXISTS model ON TABLE automation_definitions TYPE string;
DEFINE FIELD IF NOT EXISTS model_table ON TABLE automation_definitions TYPE string;
DEFINE FIELD IF NOT EXISTS version ON TABLE automation_definitions TYPE string;
DEFINE FIELD IF NOT EXISTS body ON TABLE automation_definitions TYPE object;
DEFINE FIELD IF NOT EXISTS active ON TABLE automation_definitions TYPE bool;
DEFINE FIELD IF NOT EXISTS loaded_at ON TABLE automation_definitions TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS automation_definitions_version ON TABLE automation_definitions COLUMNS plugin, name, version UNIQUE;

-- What the organization set for an automation; survives upgrades.
DEFINE TABLE IF NOT EXISTS automation_state;
DEFINE FIELD IF NOT EXISTS plugin ON TABLE automation_state TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE automation_state TYPE string;
DEFINE FIELD IF NOT EXISTS enabled ON TABLE automation_state TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS role_narrowing ON TABLE automation_state TYPE option<array<string>>;
DEFINE FIELD IF NOT EXISTS counters ON TABLE automation_state TYPE object DEFAULT {};
DEFINE INDEX IF NOT EXISTS automation_state_name ON TABLE automation_state COLUMNS plugin, name UNIQUE;
