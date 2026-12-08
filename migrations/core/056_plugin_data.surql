-- The plugin's `[data]` declaration (who its data belongs to, and which models), kept with the catalog entry so installing
-- a plugin and making a company's database know which models live in a company's database. NONE: the whole organization.
DEFINE FIELD IF NOT EXISTS data ON TABLE plugins TYPE option<object>;
