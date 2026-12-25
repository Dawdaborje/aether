-- The organization an account was made for (`organizations:...`), when an organization made it: only that one may set its
-- password or let its own sign-in provider claim it (`org_admin::governs_account`). People who sign up have none.
-- Accounts from before 0.6.0 were all made by an administrator: one that was only ever in one organization is that one's.
FOR $user IN (SELECT VALUE id FROM users WHERE made_for = NONE) {
    LET $orgs = array::distinct((SELECT VALUE organization_id FROM organization_users WHERE user_id = string::concat('users:', record::id($user))));
    IF array::len($orgs) = 1 { UPDATE $user SET made_for = $orgs[0] };
};
