-- A plugin's rendered end-user manuals and glossary (its `manuals/` folder): { plugin, version, manuals, glossary, locales }.
-- Written when the plugin is loaded; read by `/api/ui/manuals`. A version without `manuals/` stores NONE.
DEFINE FIELD IF NOT EXISTS manuals ON TABLE plugins TYPE option<object>;
