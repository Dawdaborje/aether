-- Who made whom a super user, and who took it away. Append-only. An organization's audit log cannot hold this on its
-- own: a super user belongs to the whole server. See facets/core_base/src/super_users.rs.
DEFINE TABLE IF NOT EXISTS super_user_changes;
DEFINE FIELD IF NOT EXISTS user_id ON TABLE super_user_changes TYPE string;
DEFINE FIELD IF NOT EXISTS granted ON TABLE super_user_changes TYPE bool;
-- The super user who did it; NONE from the command line.
DEFINE FIELD IF NOT EXISTS by_user_id ON TABLE super_user_changes TYPE option<string | NONE>;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE super_user_changes TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS super_user_changes_date ON TABLE super_user_changes COLUMNS date_created;

-- Every change writes this one record, so two at the same time conflict instead of both removing "the other one".
DEFINE TABLE IF NOT EXISTS super_users_lock;
DEFINE FIELD IF NOT EXISTS at ON TABLE super_users_lock TYPE datetime;

-- Until now this table appeared with the first event, so reading it failed on a server that had none yet.
DEFINE TABLE IF NOT EXISTS plugin_activity SCHEMALESS;
