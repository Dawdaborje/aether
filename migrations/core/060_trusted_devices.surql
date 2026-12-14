-- Browsers a person chose not to be asked for a code on (`auth.mfa.remember_days`). Only hashes are stored.
DEFINE TABLE IF NOT EXISTS trusted_devices;
DEFINE FIELD IF NOT EXISTS user ON TABLE trusted_devices TYPE string;
DEFINE FIELD IF NOT EXISTS token_hash ON TABLE trusted_devices TYPE string;
DEFINE FIELD IF NOT EXISTS agent_hash ON TABLE trusted_devices TYPE string;
DEFINE FIELD IF NOT EXISTS fingerprint ON TABLE trusted_devices TYPE string;
DEFINE FIELD IF NOT EXISTS mfa_at ON TABLE trusted_devices TYPE datetime;
DEFINE INDEX IF NOT EXISTS trusted_devices_token ON TABLE trusted_devices COLUMNS token_hash UNIQUE;
DEFINE INDEX IF NOT EXISTS trusted_devices_user ON TABLE trusted_devices COLUMNS user;
