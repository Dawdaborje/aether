DEFINE FIELD IF NOT EXISTS mfa_at ON TABLE sessions TYPE option<datetime | NONE>;

DEFINE TABLE IF NOT EXISTS sign_in_challenges;
DEFINE FIELD IF NOT EXISTS token_hash ON TABLE sign_in_challenges TYPE string;
DEFINE FIELD IF NOT EXISTS user ON TABLE sign_in_challenges TYPE record<users>;
DEFINE FIELD IF NOT EXISTS org_database_id ON TABLE sign_in_challenges TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS provider ON TABLE sign_in_challenges TYPE string;
DEFINE FIELD IF NOT EXISTS need ON TABLE sign_in_challenges TYPE string ASSERT $value IN ['code', 'enroll'];
DEFINE FIELD IF NOT EXISTS attempts ON TABLE sign_in_challenges TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE sign_in_challenges TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS expires_at ON TABLE sign_in_challenges TYPE datetime;
DEFINE INDEX IF NOT EXISTS sign_in_challenges_token_hash ON TABLE sign_in_challenges COLUMNS token_hash UNIQUE;
