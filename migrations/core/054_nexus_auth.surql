-- ================================================
-- Native client (Nexus) sign-in: devices, login codes, refresh families, access tokens.
-- See nexus/docs/design/security.md section 5. Only hashes of secrets are stored (NXS-SEC-09).
-- Written only by the kernel.
-- ================================================

-- This server's identity as the app sees it: one row, `nexus_server:main`, made on first use.
DEFINE TABLE IF NOT EXISTS nexus_server;
DEFINE FIELD IF NOT EXISTS server_id ON TABLE nexus_server TYPE option<string>;

-- One row per installed app. `public_key` is the device's ed25519 key (base64), kept for proof of possession.
DEFINE TABLE IF NOT EXISTS nexus_devices;
DEFINE FIELD IF NOT EXISTS user ON TABLE nexus_devices TYPE string;
DEFINE FIELD IF NOT EXISTS org_db ON TABLE nexus_devices TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE nexus_devices TYPE string;
DEFINE FIELD IF NOT EXISTS platform ON TABLE nexus_devices TYPE string;
DEFINE FIELD IF NOT EXISTS app_version ON TABLE nexus_devices TYPE string;
DEFINE FIELD IF NOT EXISTS public_key ON TABLE nexus_devices TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE nexus_devices TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE nexus_devices TYPE option<datetime | NONE>;
DEFINE FIELD IF NOT EXISTS last_ip ON TABLE nexus_devices TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS revoked_at ON TABLE nexus_devices TYPE option<datetime | NONE>;
DEFINE INDEX IF NOT EXISTS nexus_devices_owner ON TABLE nexus_devices COLUMNS org_db, user;

-- A login code: single use, 60 seconds, bound to the PKCE challenge and the redirect address.
-- Times are Unix seconds, so the rules in `nexus_auth.rs` run on the same numbers.
DEFINE TABLE IF NOT EXISTS nexus_codes;
DEFINE FIELD IF NOT EXISTS code_hash ON TABLE nexus_codes TYPE string;
DEFINE FIELD IF NOT EXISTS user ON TABLE nexus_codes TYPE string;
DEFINE FIELD IF NOT EXISTS org_db ON TABLE nexus_codes TYPE string;
DEFINE FIELD IF NOT EXISTS challenge ON TABLE nexus_codes TYPE string;
DEFINE FIELD IF NOT EXISTS redirect_uri ON TABLE nexus_codes TYPE string;
DEFINE FIELD IF NOT EXISTS issued_at ON TABLE nexus_codes TYPE int;
DEFINE FIELD IF NOT EXISTS used ON TABLE nexus_codes TYPE bool DEFAULT false;
DEFINE INDEX IF NOT EXISTS nexus_codes_hash ON TABLE nexus_codes COLUMNS code_hash UNIQUE;

-- A refresh family: all refresh tokens of one device registration. `previous_*` is the token before the last
-- rotation, kept for the grace window and for reuse detection.
DEFINE TABLE IF NOT EXISTS nexus_families;
DEFINE FIELD IF NOT EXISTS device ON TABLE nexus_families TYPE string;
DEFINE FIELD IF NOT EXISTS user ON TABLE nexus_families TYPE string;
DEFINE FIELD IF NOT EXISTS org_db ON TABLE nexus_families TYPE string;
DEFINE FIELD IF NOT EXISTS current_hash ON TABLE nexus_families TYPE string;
DEFINE FIELD IF NOT EXISTS previous_hash ON TABLE nexus_families TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS previous_at ON TABLE nexus_families TYPE option<int | NONE>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE nexus_families TYPE int;
DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE nexus_families TYPE int;
DEFINE FIELD IF NOT EXISTS revoked ON TABLE nexus_families TYPE bool DEFAULT false;
DEFINE INDEX IF NOT EXISTS nexus_families_current ON TABLE nexus_families COLUMNS current_hash UNIQUE;
DEFINE INDEX IF NOT EXISTS nexus_families_previous ON TABLE nexus_families COLUMNS previous_hash;
DEFINE INDEX IF NOT EXISTS nexus_families_device ON TABLE nexus_families COLUMNS device;

-- Access tokens (10 minutes).
DEFINE TABLE IF NOT EXISTS nexus_access;
DEFINE FIELD IF NOT EXISTS token_hash ON TABLE nexus_access TYPE string;
DEFINE FIELD IF NOT EXISTS device ON TABLE nexus_access TYPE string;
DEFINE FIELD IF NOT EXISTS user ON TABLE nexus_access TYPE string;
DEFINE FIELD IF NOT EXISTS org_db ON TABLE nexus_access TYPE string;
DEFINE FIELD IF NOT EXISTS expires_at ON TABLE nexus_access TYPE int;
DEFINE INDEX IF NOT EXISTS nexus_access_hash ON TABLE nexus_access COLUMNS token_hash UNIQUE;
DEFINE INDEX IF NOT EXISTS nexus_access_device ON TABLE nexus_access COLUMNS device;
