-- Records an automation's `repeat` makes copies of (see docs/architecture/automation.md). Written only by
-- the kernel. `source` is the first record, `last` the newest copy, which the next one is made from.
DEFINE TABLE IF NOT EXISTS repeat_series;
DEFINE FIELD IF NOT EXISTS plugin ON TABLE repeat_series TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE repeat_series TYPE string;
DEFINE FIELD IF NOT EXISTS model_table ON TABLE repeat_series TYPE string;
DEFINE FIELD IF NOT EXISTS source ON TABLE repeat_series TYPE string;
DEFINE FIELD IF NOT EXISTS last ON TABLE repeat_series TYPE string;
-- `{ spec, key }` of the company the records are in; none for a model not kept per company.
DEFINE FIELD IF NOT EXISTS scope ON TABLE repeat_series TYPE option<object>;
DEFINE FIELD IF NOT EXISTS scope.* ON TABLE repeat_series TYPE any;
-- Dates (YYYY-MM-DD) in the organization's time zone.
DEFINE FIELD IF NOT EXISTS start ON TABLE repeat_series TYPE string;
DEFINE FIELD IF NOT EXISTS next ON TABLE repeat_series TYPE string;
DEFINE FIELD IF NOT EXISTS active ON TABLE repeat_series TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS made ON TABLE repeat_series TYPE int DEFAULT 0;
DEFINE INDEX IF NOT EXISTS repeat_series_due ON TABLE repeat_series COLUMNS active, next;

-- Which series a record belongs to, so that a copy never starts a series of its own.
DEFINE TABLE IF NOT EXISTS repeat_records;
DEFINE FIELD IF NOT EXISTS series ON TABLE repeat_records TYPE string;
