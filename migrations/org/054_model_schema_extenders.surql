-- A model that `extends` another adds columns to the owner's table, so one table can have the
-- owner's snapshot and one snapshot per extending plugin. `model_id` alone is no longer unique;
-- (model_id, plugin) is.
REMOVE INDEX IF EXISTS model_schema_model_id ON TABLE model_schema;
DEFINE INDEX IF NOT EXISTS model_schema_model_plugin ON TABLE model_schema COLUMNS model_id, plugin UNIQUE;
