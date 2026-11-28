#!/usr/bin/env bash
# Makes the throwaway instance the end-to-end scripts in this folder talk to: a configuration, the
# core database, an organization "cust_org" with an administrator (owner) and an ordinary member (bob),
# and the test plugin `custplug` (a list page and a form page of a model `deal`). Then start the server: ./serve.sh
#
#   DB_PORT=8000 ./setup.sh        # SurrealDB must be running there (user root, password root)
#
# It is meant for an empty database; run it again after `surreal` was restarted in memory.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
bin="${AETHER_BIN:-$here/../../../target/debug/aether}"
port="${DB_PORT:-8000}"
cat > "$here/aether.toml" <<TOML
app_dir = "$here/app_dir"
[core]
instance_name = "Customization e2e"
[server]
host = "127.0.0.1"
port = 17891
[configuration]
is_development_mode = true
is_development_with_assets = false
[tenancy]
mode = "single"
single_org_name = "Cust Org"
single_org_db_name = "cust_org"
[database]
host = "127.0.0.1"
port = $port
user = "root"
password = "root"
namespace = "cust_e2e"
[cache]
backend = "moka"
default_ttl_secs = 300
max_entries = 10000
max_value_bytes = 1048576
[media]
backend = "local"
TOML
cd "$here"
a() { "$bin" -c "$here/aether.toml" "$@"; }
a --init --admin-username admin --admin-email admin@test.local --admin-password Test-pass-123 >/dev/null
a --create-user --username owner --email owner@test.local --password Test-pass-123 >/dev/null
a --sync-models "$here/custplug" >/dev/null
a --load-plugins "$here/custplug" >/dev/null
a --install-plugin custplug --org cust_org >/dev/null
a --create-user --username bob --email bob@test.local --password Test-pass-123 --org-db-name cust_org >/dev/null
a --seed >/dev/null
# `owner` administers cust_org (the org_admin role, with ui.customize and hook.manage); `bob` may open the
# plugin's pages (its `member` role) but is not a seller.
curl -sf -u root:root -H "Accept: application/json" -X POST "http://127.0.0.1:$port/sql" --data-binary @- <<'SQL' |
USE NS cust_e2e DB core;
LET $user = <string> (SELECT VALUE id FROM users WHERE username = 'owner')[0];
USE NS cust_e2e DB cust_org;
LET $member = (SELECT VALUE id FROM org_users WHERE core_user_id = $user)[0];
LET $role = (SELECT VALUE id FROM roles WHERE name = 'org_admin')[0];
IF $member = NONE OR $role = NONE { THROW "owner or org_admin not found" };
CREATE org_user_roles SET org_user = $member, role = $role;
USE NS cust_e2e DB core;
LET $bob = <string> (SELECT VALUE id FROM users WHERE username = 'bob')[0];
USE NS cust_e2e DB cust_org;
LET $bob_member = (SELECT VALUE id FROM org_users WHERE core_user_id = $bob)[0];
LET $member_role = (SELECT VALUE id FROM roles WHERE name = 'custplug.member')[0];
IF $bob_member = NONE OR $member_role = NONE { THROW "bob or custplug.member not found" };
CREATE org_user_roles SET org_user = $bob_member, role = $member_role;
SQL
  python3 -c "import sys, json; r = json.load(sys.stdin); bad = [x for x in r if x.get('status') != 'OK']; sys.exit('granting the test roles failed: %s' % bad if bad else 0)"
echo "Ready. Start the server with ./serve.sh, then run the *_e2e.py scripts."
