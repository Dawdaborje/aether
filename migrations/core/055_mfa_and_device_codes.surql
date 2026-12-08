-- ================================================
-- A second factor (TOTP and recovery codes) and the device-code sign-in of the native app.
-- See docs/architecture/auth_hardening.md and nexus/docs/design/security.md section 5.2. Written only by the kernel.
-- ================================================

-- One factor per person. `secret_enc` is encrypted with the installation's secret key; `last_step` is the last
-- time step a code was accepted for (a code works once); `locked_until` is Unix seconds.
DEFINE TABLE IF NOT EXISTS user_factors;
DEFINE FIELD IF NOT EXISTS user ON TABLE user_factors TYPE string;
DEFINE FIELD IF NOT EXISTS kind ON TABLE user_factors TYPE string;
DEFINE FIELD IF NOT EXISTS secret_enc ON TABLE user_factors TYPE string;
DEFINE FIELD IF NOT EXISTS confirmed ON TABLE user_factors TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS last_step ON TABLE user_factors TYPE int DEFAULT -1;
DEFINE FIELD IF NOT EXISTS failures ON TABLE user_factors TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS locked_until ON TABLE user_factors TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE user_factors TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS user_factors_user ON TABLE user_factors COLUMNS user UNIQUE;

-- Recovery codes: only a hash is kept.
DEFINE TABLE IF NOT EXISTS mfa_recovery;
DEFINE FIELD IF NOT EXISTS user ON TABLE mfa_recovery TYPE string;
DEFINE FIELD IF NOT EXISTS hash ON TABLE mfa_recovery TYPE string;
DEFINE FIELD IF NOT EXISTS used ON TABLE mfa_recovery TYPE bool DEFAULT false;
DEFINE INDEX IF NOT EXISTS mfa_recovery_user ON TABLE mfa_recovery COLUMNS user;

-- A device-code sign-in (for an app with no usable browser): the app holds `device_hash`, the person types `user_code`
-- on a page of the server. `state` is pending, approved, denied or used. Times are Unix seconds.
DEFINE TABLE IF NOT EXISTS nexus_device_codes;
DEFINE FIELD IF NOT EXISTS device_hash ON TABLE nexus_device_codes TYPE string;
DEFINE FIELD IF NOT EXISTS user_code_hash ON TABLE nexus_device_codes TYPE string;
DEFINE FIELD IF NOT EXISTS client_name ON TABLE nexus_device_codes TYPE string;
DEFINE FIELD IF NOT EXISTS client_platform ON TABLE nexus_device_codes TYPE string;
DEFINE FIELD IF NOT EXISTS client_ip ON TABLE nexus_device_codes TYPE string;
DEFINE FIELD IF NOT EXISTS issued_at ON TABLE nexus_device_codes TYPE int;
DEFINE FIELD IF NOT EXISTS last_poll ON TABLE nexus_device_codes TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS state ON TABLE nexus_device_codes TYPE string DEFAULT 'pending';
DEFINE FIELD IF NOT EXISTS user ON TABLE nexus_device_codes TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS org_db ON TABLE nexus_device_codes TYPE option<string | NONE>;
DEFINE INDEX IF NOT EXISTS nexus_device_codes_device ON TABLE nexus_device_codes COLUMNS device_hash UNIQUE;
DEFINE INDEX IF NOT EXISTS nexus_device_codes_user_code ON TABLE nexus_device_codes COLUMNS user_code_hash;
