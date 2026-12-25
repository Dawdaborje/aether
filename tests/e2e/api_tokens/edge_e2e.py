"""Aether Edge's side of Aether, end to end over HTTP: see README.md in this folder for the one-time setup.

Run: python3 edge_e2e.py. It plays the edge: it fetches what the plugin `tokplug` wants from it and hands over a login and
a result. Needs an organization administrator (AETHER_USER) and an ordinary member (AETHER_USER2). Exits 1 when a check fails."""
import hashlib

from e2e_lib import *
from inbound_lib import ORG, post, sign_in, USER2, PASSWORD2

admin, member = sign_in(USER, PASSWORD), sign_in(USER2, PASSWORD2)
SECRET = "/api/ui/inbound/@edge"
EDGE = lambda path, body=None, secret=None, org=ORG: post(f"/api/edge/{org}/{path}", json.dumps(body or {}).encode(), {"x-aether-edge": secret} if secret else {})
admin.call("DELETE", f"{SECRET}/edge")

# --- the administrator
code, body = admin.call("GET", "/api/ui/edge")
mine = {p["plugin"]: p for p in body.get("plugins", [])}.get("tokplug", {})
check("the plugin and what it wants are listed", code == 200 and mine.get("login") and mine["devices"] and mine["script"] and mine["signed"] and mine["ports"] == ["tcp:8728"], (code, body))
code, body = member.call("GET", "/api/ui/edge")
check("an ordinary member may not see it", code == 403, (code, body))
code, body = member.call("POST", f"{SECRET}/edge/secret")
check("nor make the secret", code == 403, (code, body))
code, body = EDGE("sync", secret="anything")
check("without a secret the address answers 404", code == 404 and body == {"error": "not found"}, (code, body))
code, made = admin.call("POST", f"{SECRET}/edge/secret")
check("the secret is made and shown once", code == 201 and made["secret"].startswith("whsec_") and made["address"] == f"/api/edge/{ORG}", (code, made))
secret = made["secret"]
code, body = admin.call("GET", SECRET)
check("and not shown again", code == 200 and body["hooks"][0]["has_secret"] and secret not in json.dumps(body), (code, body))

# --- sync
code, body = EDGE("sync", secret="wrong")
check("a wrong secret is refused", code == 401, (code, body))
code, body = EDGE("sync")
check("so is none", code == 401, (code, body))
code, body = EDGE("sync", secret=secret)
plugins = {p["plugin"]: p for p in body.get("plugins", [])}
tok = plugins.get("tokplug", {})
check("sync gives the script with its signature and ports", code == 200 and "device.connect(8728)" in tok.get("script", "") and tok["signature"].startswith("a test signature") and tok["ports"] == ["tcp:8728"], (code, body))
check("the hash covers the signature and the script", tok.get("hash") == hashlib.sha256((tok["signature"] + "\0" + tok["script"]).encode()).hexdigest(), tok)
check("and the plugin's own devices and tasks", tok["state"]["tasks"][0]["run"] == "read" and tok["state"]["devices"][0]["address"] == "10.88.0.2", tok)
check("a plugin may use its own script", tok["uses"] == ["tokplug"] and tok["login"] is True and "error" not in tok, tok)
code, body = EDGE("sync", {"have": [tok["hash"]]}, secret)
again = {p["plugin"]: p for p in body.get("plugins", [])}["tokplug"]
check("a script it has is not sent again", "script" not in again and again["hash"] == tok["hash"] and "state" in again, again)

# --- calls
code, body = EDGE("call/tokplug/login", {"user_name": "GOOD"}, secret)
check("a login reaches the plugin", code == 200 and body == {"accept": True, "hook": "edge.login"}, (code, body))
code, body = EDGE("call/tokplug/done", {"results": [1, 2]}, secret)
check("so does a result", code == 200 and body == {"got": [1, 2]}, (code, body))
for path in ["call/tokplug/state", "call/tokplug/ping", "call/tokplug/edge_state", "call/nosuch/login"]:
    code, body = EDGE(path, secret=secret)
    check(f"{path}: nothing else can be called", code == 410, (code, body))
code, body = EDGE("call/tokplug/login", {"user_name": "GOOD"}, "wrong")
check("a wrong secret calls nothing", code == 401, (code, body))
code, body = EDGE("sync", secret=secret, org="other_org")
check("the secret is worth nothing at another organization", code == 404, (code, body))
code, body = EDGE("sync", secret=secret, org="no_such_org")
check("which answers like one that does not exist", code == 404, (code, body))

# --- changing the secret, switching off
code, newer = admin.call("POST", f"{SECRET}/edge/secret")
check("a new secret", code == 200 and newer["rotated"], (code, newer))
check("both work for a while", EDGE("sync", secret=secret)[0] == 200 and EDGE("sync", secret=newer["secret"])[0] == 200)
admin.call("PATCH", f"{SECRET}/edge", {"enabled": False})
check("switched off, the edge gets nothing", EDGE("sync", secret=newer["secret"])[0] == 404)
admin.call("PATCH", f"{SECRET}/edge", {"enabled": True})

codes = {EDGE("call/tokplug/login", {"user_name": "GOOD"}, newer["secret"])[0] for _ in range(350)}
check("350 logins in a row all pass", codes == {200}, codes)

finish()
