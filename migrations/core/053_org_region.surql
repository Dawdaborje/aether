-- The organization's country (ISO 3166-1 alpha-2) and currency (ISO 4217): asked at setup, and used
-- to make its default company. Older organizations have neither until an administrator sets them.

DEFINE FIELD IF NOT EXISTS country ON TABLE organizations TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS currency ON TABLE organizations TYPE option<string | NONE>;
