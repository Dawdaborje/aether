-- ================================================
-- What a workspace's plugins are for (`categories` in workspace.toml).
-- Numbered after Enterprise's own migrations, so both editions share this file.
-- ================================================

DEFINE FIELD IF NOT EXISTS categories ON TABLE plugin_workspaces TYPE option<array<string> | NONE>;
