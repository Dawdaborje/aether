-- A plugin version's checked automations (`automations/*.json`) and the functions it lets automations
-- call (`[[automation_action]]`, with their input schemas).
DEFINE FIELD IF NOT EXISTS automations ON TABLE plugins TYPE option<array<object>>;
DEFINE FIELD IF NOT EXISTS automation_actions ON TABLE plugins TYPE option<array<object>>;
