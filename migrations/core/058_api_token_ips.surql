-- Addresses an API token may be used from (single addresses or `address/bits`); none or empty: any.
DEFINE FIELD IF NOT EXISTS allowed_ips ON TABLE api_tokens TYPE option<array<string>>;
