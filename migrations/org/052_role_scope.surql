-- A role can be held in one scope only (`<plugin>.<scope>:<key>`, for example one company) instead of everywhere.
-- The empty string is the whole organization, so the unique index still allows one row per person, role and scope.
DEFINE FIELD IF NOT EXISTS scope ON TABLE org_user_roles TYPE string DEFAULT '';
REMOVE INDEX IF EXISTS org_user_roles_unique ON TABLE org_user_roles;
DEFINE INDEX IF NOT EXISTS org_user_roles_unique ON TABLE org_user_roles COLUMNS org_user, role, scope UNIQUE;
UPDATE org_user_roles SET scope = '' WHERE scope IS NONE;
