-- People creating their own account (`aether_core::sign_up`). Off until an administrator turns it on.

-- One attempt each, kept a day: also what the hourly limits count. `waiting` ones stay until an administrator decides.
DEFINE TABLE IF NOT EXISTS sign_ups;
DEFINE FIELD IF NOT EXISTS token_hash ON TABLE sign_ups TYPE string;
-- Of the browser's token and the emailed code together, so this row alone does not give the code away.
DEFINE FIELD IF NOT EXISTS code_hash ON TABLE sign_ups TYPE option<string | NONE>;
-- `code` (waits for the emailed code), `waiting` (for an administrator), `done` (only counts towards the limits).
DEFINE FIELD IF NOT EXISTS state ON TABLE sign_ups TYPE string ASSERT $value IN ['code', 'waiting', 'done'];
DEFINE FIELD IF NOT EXISTS attempts ON TABLE sign_ups TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS email ON TABLE sign_ups TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE sign_ups TYPE string;
DEFINE FIELD IF NOT EXISTS hashed_password ON TABLE sign_ups TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS confirmed ON TABLE sign_ups TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS invitation_hash ON TABLE sign_ups TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS address ON TABLE sign_ups TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS network ON TABLE sign_ups TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS expires_at ON TABLE sign_ups TYPE datetime;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE sign_ups TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS sign_ups_token ON TABLE sign_ups COLUMNS token_hash UNIQUE;
DEFINE INDEX IF NOT EXISTS sign_ups_email ON TABLE sign_ups COLUMNS email;
DEFINE INDEX IF NOT EXISTS sign_ups_network ON TABLE sign_ups COLUMNS network;

-- An invitation into one organization: works once, for one email address when given, and gives at most one role.
DEFINE TABLE IF NOT EXISTS org_invitations;
DEFINE FIELD IF NOT EXISTS org_db ON TABLE org_invitations TYPE string;
DEFINE FIELD IF NOT EXISTS code_hash ON TABLE org_invitations TYPE string;
DEFINE FIELD IF NOT EXISTS email ON TABLE org_invitations TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS role ON TABLE org_invitations TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS invited_by ON TABLE org_invitations TYPE string;
DEFINE FIELD IF NOT EXISTS expires_at ON TABLE org_invitations TYPE datetime;
DEFINE FIELD IF NOT EXISTS accepted_at ON TABLE org_invitations TYPE option<datetime | NONE>;
DEFINE FIELD IF NOT EXISTS accepted_by ON TABLE org_invitations TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS revoked_at ON TABLE org_invitations TYPE option<datetime | NONE>;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE org_invitations TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS org_invitations_code ON TABLE org_invitations COLUMNS code_hash UNIQUE;
DEFINE INDEX IF NOT EXISTS org_invitations_org ON TABLE org_invitations COLUMNS org_db;
DEFINE INDEX IF NOT EXISTS org_invitations_email ON TABLE org_invitations COLUMNS email;

-- `auth.allow_registration` never did anything; `auth.sign_up.mode` replaces it. A server that had it on stays closed.
DELETE gl_settings_group_items WHERE item.s_key = 'auth.allow_registration';
DELETE gl_settings_items WHERE s_key = 'auth.allow_registration';
