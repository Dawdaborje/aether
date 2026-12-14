-- How far the server has read each organization mailbox (see docs/architecture/inbound_mail.md), and why
-- the last look failed. Written only by the kernel.

DEFINE TABLE IF NOT EXISTS inbound_cursors;
DEFINE FIELD IF NOT EXISTS mailbox ON TABLE inbound_cursors TYPE string;
DEFINE FIELD IF NOT EXISTS position ON TABLE inbound_cursors TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS error ON TABLE inbound_cursors TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS checked_at ON TABLE inbound_cursors TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS inbound_cursors_mailbox ON TABLE inbound_cursors COLUMNS mailbox UNIQUE;
