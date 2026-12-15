-- Passkeys (WebAuthn): public keys only. Challenges are single use and stored hashed.
DEFINE TABLE IF NOT EXISTS passkeys;
DEFINE FIELD IF NOT EXISTS user ON TABLE passkeys TYPE string;
DEFINE FIELD IF NOT EXISTS credential_id ON TABLE passkeys TYPE string;
DEFINE FIELD IF NOT EXISTS public_key ON TABLE passkeys TYPE string;
DEFINE FIELD IF NOT EXISTS alg ON TABLE passkeys TYPE int;
DEFINE FIELD IF NOT EXISTS rp_id ON TABLE passkeys TYPE string;
DEFINE FIELD IF NOT EXISTS sign_count ON TABLE passkeys TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS label ON TABLE passkeys TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE passkeys TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE passkeys TYPE option<datetime | NONE>;
DEFINE INDEX IF NOT EXISTS passkeys_credential ON TABLE passkeys COLUMNS credential_id UNIQUE;
DEFINE INDEX IF NOT EXISTS passkeys_user ON TABLE passkeys COLUMNS user;

DEFINE TABLE IF NOT EXISTS passkey_challenges;
DEFINE FIELD IF NOT EXISTS hash ON TABLE passkey_challenges TYPE string;
DEFINE FIELD IF NOT EXISTS purpose ON TABLE passkey_challenges TYPE string;
DEFINE FIELD IF NOT EXISTS user ON TABLE passkey_challenges TYPE string;
DEFINE FIELD IF NOT EXISTS expires_at ON TABLE passkey_challenges TYPE datetime;
