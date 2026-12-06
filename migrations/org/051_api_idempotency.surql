-- ================================================
-- Record API: `Idempotency-Key` on a create (see docs/architecture/api_and_webhooks.md)
--
-- api_idempotency  one row per key a caller sent: who, the key, the request it was first used with and, once
--                  the create ended, the answer, so a retry gets that answer instead of a second record.
--                  A row is made before the create runs and removed if the create is refused, so a retry
--                  can run. Expired rows are deleted. Written only by the kernel.
-- ================================================

DEFINE TABLE IF NOT EXISTS api_idempotency;
-- users:… of the caller; keys are never shared between people.
DEFINE FIELD IF NOT EXISTS user ON TABLE api_idempotency TYPE string;
DEFINE FIELD IF NOT EXISTS key ON TABLE api_idempotency TYPE string;
-- The plugin, model and body the key was first used with, as one string; a key used again with another is refused.
DEFINE FIELD IF NOT EXISTS request ON TABLE api_idempotency TYPE string;
-- Set when the create succeeded: the HTTP status and the JSON body that was sent back.
DEFINE FIELD IF NOT EXISTS status ON TABLE api_idempotency TYPE option<int | NONE>;
DEFINE FIELD IF NOT EXISTS response ON TABLE api_idempotency TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE api_idempotency TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS expires_at ON TABLE api_idempotency TYPE datetime;
DEFINE INDEX IF NOT EXISTS api_idempotency_key ON TABLE api_idempotency COLUMNS user, key UNIQUE;
DEFINE INDEX IF NOT EXISTS api_idempotency_expires ON TABLE api_idempotency COLUMNS expires_at;
