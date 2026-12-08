"""The native app's API (`/api/nexus/v1`), end to end over HTTP: sign in with a code and PKCE, the catalog, a compiled
page, its data, devices and refreshing. See README.md in this folder for the one-time setup.

Run: python3 nexus_e2e.py. Needs the throwaway instance with the plugin `tokplug` at 0.7.0 or later: its pages
(`lead_list`, `lead_new` for members with the role `staff`, `lead_admin` for `boss`) are derived into native pages when
the plugin is loaded. `owner` holds `staff` and `boss`; `bob` holds only `staff`. The refresh checks need the Python
package `cryptography` (they are skipped without it). Exits 1 when a check fails.

The token endpoint allows 30 attempts a minute per address; a run uses about 25, so wait a minute between runs. The second-factor checks change the organization's `auth.mfa.policy` and put it back to `optional`."""
import base64, hashlib, hmac, json, os, secrets, struct, time, urllib.error, urllib.request
from urllib.parse import parse_qs, quote, urlparse

from e2e_lib import *

USER2 = os.environ.get("AETHER_USER2", "bob")
PASSWORD2 = os.environ.get("AETHER_PASSWORD2", "Test-pass-123")
API = "/api/nexus/v1"
REDIRECT = "http://127.0.0.1:47123/cb"

try:
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    from cryptography.hazmat.primitives import serialization
except ImportError:
    Ed25519PrivateKey = None


def nx(method, path, token=None, body=None, headers=None):
    """A call as the app makes it: no cookies, only a bearer. Returns (status, response headers, parsed body)."""
    h = {"Content-Type": "application/json"}
    if token:
        h["Authorization"] = "Bearer " + token
    h.update(headers or {})
    req = urllib.request.Request(BASE + API + path, data=json.dumps(body).encode() if body is not None else None, method=method, headers=h)
    try:
        with urllib.request.urlopen(req) as r:
            raw, status, hdrs = r.read(), r.status, r.headers
    except urllib.error.HTTPError as e:
        raw, status, hdrs = e.read(), e.code, e.headers
    try:
        return status, hdrs, json.loads(raw) if raw else None
    except ValueError:
        return status, hdrs, raw.decode(errors="replace")


def sign_in(user, password):
    b = Browser()
    b.call("GET", "/api/auth/methods")
    code, body = b.call("POST", "/api/auth/login", {"username": user, "password": password})
    check(f"{user} signs in on the web", code == 200, (code, body))
    return b


def challenge_of(verifier):
    return base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).rstrip(b"=").decode()


def public_key():
    """(base64 public key, private key or None). Without `cryptography`, the ed25519 base point: a valid, strong key."""
    if Ed25519PrivateKey is None:
        return base64.b64encode(bytes.fromhex("58" + "66" * 31)).decode(), None
    key = Ed25519PrivateKey.generate()
    raw = key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    return base64.b64encode(raw).decode(), key


def get_code(browser, verifier, state):
    code, body = browser.call("POST", f"{API}/auth/authorize", {"code_challenge": challenge_of(verifier), "redirect_uri": REDIRECT, "state": state})
    if code != 200:
        return None, (code, body)
    query = parse_qs(urlparse(body["redirect"]).query)
    return query, body


def connect(browser, name):
    """The whole sign-in of an app. Returns (tokens, private key)."""
    verifier = secrets.token_urlsafe(48)
    query, detail = get_code(browser, verifier, "s-" + RUN)
    check(f"{name}: the web page gets a login code", query is not None and "code" in query, detail)
    pub, key = public_key()
    device = {"name": f"{name} {RUN}", "platform": "linux", "app_version": "0.1.0", "public_key": pub}
    code, _, body = nx("POST", "/auth/token", body={"grant_type": "authorization_code", "code": query["code"][0], "code_verifier": verifier, "redirect_uri": REDIRECT, "device": device})
    check(f"{name}: the code is traded for tokens", code == 200 and body.get("access_token", "").startswith("aen_") and body.get("refresh_token", "").startswith("aer_"), (code, body))
    return body, key


# --- no sign-in needed
code, h, body = nx("GET", "/discovery")
check("discovery answers without signing in", code == 200 and body["protocol_min"] <= 1 <= body["protocol_max"] and body["server_id"], (code, body))
server_id = body["server_id"]
code, _, again = nx("GET", "/discovery")
check("the server's id is stable", again["server_id"] == server_id)

# --- what is refused before anyone is signed in
for path in ["/catalog", "/devices", "/pages/tokplug.lead_list", "/pages/tokplug.lead_list/data/rows"]:
    code, _, body = nx("GET", path)
    check(f"{path}: no bearer is refused", code == 401 and body["error"]["code"] == "unauthenticated" and body["error"]["request_id"], (code, body))
code, _, body = nx("GET", "/catalog", "aen_" + "0" * 64)
check("an unknown access token is refused", code == 401, (code, body))
code, _, body = nx("GET", "/catalog", "aet_" + "0" * 64)
check("an API token of the other API is not an app token", code == 401, (code, body))

owner_b = sign_in(USER, PASSWORD)
code, body = owner_b.call("GET", f"{API}/catalog")
check("a web session cookie alone opens nothing here (NXS-SEC-05)", code == 401, (code, body))
code, body = Browser().call("POST", f"{API}/auth/authorize", {"code_challenge": challenge_of("x" * 50), "redirect_uri": REDIRECT})
check("authorize needs a signed-in person", code in (401, 403), (code, body))
code, body = owner_b.call("POST", f"{API}/auth/authorize", {"code_challenge": challenge_of("x" * 50), "redirect_uri": REDIRECT}, csrf=False)
check("authorize keeps the web's CSRF check", code == 403, (code, body))
code, body = owner_b.call("POST", f"{API}/auth/authorize", {"code_challenge": challenge_of("x" * 50), "redirect_uri": "https://evil.example/cb"})
check("a return address that is not the app's is refused", code == 400, (code, body))
code, body = owner_b.call("POST", f"{API}/auth/authorize", {"code_challenge": challenge_of("x" * 50), "redirect_uri": REDIRECT, "extra": 1})
check("unknown fields are refused", code in (400, 422), (code, body))

# --- the code exchange
verifier = secrets.token_urlsafe(48)
query, detail = get_code(owner_b, verifier, "st")
check("the redirect carries the code and the app's state", query is not None and query.get("state") == ["st"], detail)
pub, _ = public_key()
device = {"name": "x", "platform": "linux", "app_version": "0.1", "public_key": pub}
exchange = lambda code_, verifier_, redirect_=REDIRECT: nx("POST", "/auth/token", body={"grant_type": "authorization_code", "code": code_, "code_verifier": verifier_, "redirect_uri": redirect_, "device": device})
code, _, body = exchange(query["code"][0], secrets.token_urlsafe(48))
check("a wrong PKCE verifier is refused, with no hint why", code == 400 and body["error"]["message"] == "the sign-in could not be completed", (code, body))
query, _ = get_code(owner_b, verifier, "st")
code, _, body = exchange(query["code"][0], verifier, "http://127.0.0.1:47123/other")
check("a different return address is refused", code == 400, (code, body))
query, _ = get_code(owner_b, verifier, "st")
code, _, body = exchange(query["code"][0], verifier)
check("the right code and verifier give tokens", code == 200 and body["server_id"] == server_id and body["expires_in"] > 0, (code, body))
code, _, body = exchange(query["code"][0], verifier)
check("a code works once", code == 400, (code, body))
code, _, body = nx("POST", "/auth/token", body={"grant_type": "password", "username": "owner"})
check("another grant type is refused", code in (400, 422), (code, body))
query, _ = get_code(owner_b, verifier, "st")
code, _, body = nx("POST", "/auth/token", body={"grant_type": "authorization_code", "code": query["code"][0], "code_verifier": verifier, "redirect_uri": REDIRECT, "device": {**device, "public_key": base64.b64encode(bytes(32)).decode()}})
check("a weak device key is refused", code == 400, (code, body))

# --- two people, two apps
bob_b = sign_in(USER2, PASSWORD2)
bob, bob_key = connect(bob_b, "bob's app")
owner, owner_key = connect(owner_b, "owner's app")
BT, OT = bob["access_token"], owner["access_token"]

# --- the catalog
code, h, cat = nx("GET", "/catalog", BT)
ids = [p["id"] for p in cat["pages"]] if code == 200 else []
check("bob's catalog lists the pages of his role", code == 200 and "tokplug.lead_list" in ids and "tokplug.lead_new" in ids, (code, cat))
check("it does not list the page of a role he lacks, nor mention it", "tokplug.lead_admin" not in ids and "lead_admin" not in json.dumps(cat), cat)
check("the catalog is private to the caller", "private" in (h.get("Cache-Control") or "") and h.get("ETag"), dict(h))
code, h2, _ = nx("GET", "/catalog", BT, headers={"If-None-Match": h["ETag"]})
check("an unchanged catalog is a 304", code == 304, code)
code, h3, _ = nx("GET", "/catalog", OT, headers={"If-None-Match": h["ETag"]})
check("another person's ETag does not match (it depends on who asks)", code == 200 and h3["ETag"] != h["ETag"], (code, dict(h3)))

# --- a page
code, h, page = nx("GET", "/pages/tokplug.lead_list", BT)
check("bob opens the list page", code == 200 and page["schema"] == 1 and page["derived"] is True and page["id"] == "tokplug.lead_list", (code, page))
check("it is derived with no offline reading", page.get("offline", {"policy": "none"})["policy"] == "none" and page["requires_widgets"] == ["list"], page)
check("its data source is the lead model, listed by the page's own fields", page["data"][0]["model"] == "lead" and page["data"][0]["fields"] == ["title", "status", "amount", "secret"], page["data"])
code, _, again = nx("GET", "/pages/tokplug.lead_list", BT, headers={"If-None-Match": h["ETag"]})
check("an unchanged page is a 304", code == 304, code)
code, _, form = nx("GET", "/pages/tokplug.lead_new", BT)
check("the form page is a create form", code == 200 and form["actions"][0]["operation"] == "create", (code, form))
code, _, ocat = nx("GET", "/catalog", OT)
check("the owner, who holds `boss`, is offered the page bob is not", code == 200 and "tokplug.lead_admin" in [p["id"] for p in ocat["pages"]], (code, ocat))
code, _, opened = nx("GET", "/pages/tokplug.lead_admin", OT)
check("and can open it", code == 200 and opened["roles"] == ["tokplug.boss"], (code, opened))
code, _, hidden = nx("GET", "/pages/tokplug.lead_admin", BT)
code2, _, missing = nx("GET", "/pages/tokplug.nothing", BT)
code3, _, other = nx("GET", "/pages/nosuchplugin.page", BT)
check("a page he may not see looks exactly like one that does not exist (NXS-SEC-83)",
      code == code2 == code3 == 404 and hidden["error"]["code"] == missing["error"]["code"] == other["error"]["code"] and hidden["error"]["message"] == missing["error"]["message"] == other["error"]["message"], (hidden, missing, other))
code, _, body = nx("GET", "/pages/" + quote("../../etc/passwd", safe=""), BT)
check("a path-like page id finds nothing", code == 404, (code, body))

# --- its data
me = lambda b: (lambda m: m.get("id") or m.get("user", {}).get("id"))(b.call("GET", "/api/auth/me")[1] or {})
code, body = bob_b.call("POST", "/api/ui/tokens", {"name": f"nexus bob {RUN}", "scopes": {"models": ["tokplug.lead:read,create"]}})
check("(bob makes an API token to create his records)", code == 201, (code, body))
api_tok = body.get("token")
bob_id, owner_id = me(bob_b), me(owner_b)
mine = []
for n in range(3):
    code, rec = machine("POST", "/api/v1/tokplug/lead", api_tok, {"title": f"Mine {n} {RUN}", "owner": bob_id, "amount": "1.50"})
    check(f"(bob's record {n} is made)", code == 201, (code, rec))
    mine.append(rec["data"]["id"])
code, otok = owner_b.call("POST", "/api/ui/tokens", {"name": f"nexus owner {RUN}", "scopes": {"models": ["tokplug.lead:read,create"]}})
code, rec = machine("POST", "/api/v1/tokplug/lead", otok["token"], {"title": f"Not bob's {RUN}", "owner": owner_id})
check("(a record of the owner is made)", code == 201, (code, rec))
# A record of the owner's with a value in the field only `boss` may read. (The record rule "own" stops anyone making a
# record that is another person's, so there is no record of bob's with a value in it: see the check below.)
code, rec = machine("POST", "/api/v1/tokplug/lead", otok["token"], {"title": f"Owner's {RUN}", "owner": owner_id, "secret": "s3cret"})
check("(a record of the owner's with the field is made)", code == 201, (code, rec))

def rows(path, token, **params):
    q = "&".join(f"{k}={quote(str(v))}" for k, v in params.items())
    return nx("GET", f"/pages/tokplug.lead_list/data/rows{path}" + ("?" + q if q else ""), token)

def every_row(token, **params):
    """All the rows, page by page, as the app would read them."""
    out, after = [], None
    for _ in range(200):
        code, _, page_ = rows("", token, **params, **({"after": after} if after else {}))
        if code != 200:
            return code, page_
        out += page_["data"]
        after = page_["next"]
        if not after:
            return 200, {"data": out}
    return 0, "more than 200 pages"

code, data = every_row(BT)
titles = [r["title"] for r in data["data"]] if code == 200 else []
check("the data is the record API's data for the caller: only the rows his rules allow", code == 200 and not any("Not bob's" in t for t in titles), (code, data))
check("it holds his three records", sum(RUN in t for t in titles) == 3, titles)
# shortcut: none of bob's records holds a value in `secret` (he may not set it, and the "own" rule stops anyone else making
# his records), so this only shows nothing is added; the kernel's hiding of a stored value is covered by record_api_e2e.py.
check("the field his role hides is not sent, though the page asks for it", all("secret" not in r for r in data["data"]) and "s3cret" not in json.dumps(data), data)
code, odata = every_row(OT)
mine_owner = [r for r in odata["data"] if r["title"] == f"Owner's {RUN}"] if code == 200 else []
check("(control) the same field is sent to someone who may read it", len(mine_owner) == 1 and mine_owner[0].get("secret") == "s3cret", (code, mine_owner))
check("and the owner does not get bob's records", not any(r["title"].startswith("Mine") and RUN in r["title"] for r in odata["data"]), odata)
check("only the page's fields and the id are sent", all(set(r) <= {"id", "title", "status", "amount", "secret"} for r in data["data"]), data)
code, _, first = rows("", BT, limit=2)
check("a limit pages the rows", code == 200 and len(first["data"]) == 2 and first["next"], (code, first))
code, _, second = rows("", BT, limit=2, after=first["next"])
check("the next page continues where the first stopped, without repeating", code == 200 and not {r["id"] for r in first["data"]} & {r["id"] for r in second["data"]}, (first, second))
ids_all = [r["id"] for r in data["data"]]
check("paging through everything repeats and skips nothing", len(ids_all) == len(set(ids_all)) and all(m in ids_all for m in mine), (len(ids_all), mine))
code, _, body = rows("", BT, limit=51)
check("a limit above the page's own size is refused", code == 422, (code, body))
code, _, body = rows("", BT, limit=0)
check("and zero", code == 422, (code, body))
code, _, body = rows("", BT, filter='{"secret":"x"}')
check("the request cannot add a filter of its own", code in (400, 422), (code, body))
code, _, body = rows("", BT, fields="secret")
check("nor choose the fields", code in (400, 422), (code, body))
code, _, body = nx("GET", "/pages/tokplug.lead_list/data/nosuch", BT)
check("a source the page does not have is a 404", code == 404, (code, body))
code, _, body = nx("GET", "/pages/tokplug.lead_admin/data/rows", BT)
check("the data of a page he may not see is a 404 too", code == 404, (code, body))
code, _, body = nx("POST", "/pages/tokplug.lead_list/data/rows", BT, {})
check("data only answers GET", code in (404, 405), (code, body))

# --- actions: the writes a page declares
def act(token, page, action, body, key=None):
    return nx("POST", f"/pages/tokplug.{page}/actions/{action}", token, body, {"Idempotency-Key": key} if key else None)

code, _, body = nx("POST", "/pages/tokplug.lead_new/actions/submit", None, {"input": {"title": "x"}})
check("an action needs a signed-in app", code == 401, (code, body))
code, _, ecat = nx("GET", "/catalog", BT)
check("(the hand-made edit page is in the catalog, loaded from the plugin's nexus_pages/)", "tokplug.lead_edit" in [p["id"] for p in ecat["pages"]], ecat)
title = f"App {RUN}"
code, _, made = act(BT, "lead_new", "submit", {"input": {"title": title, "owner": bob_id, "amount": "2.50"}})
check("the form page's action creates a record (201)", code == 201 and made["data"]["title"] == title, (code, made))
created = made["data"]["id"] if code == 201 else None
check("it is shown back with the page's fields only", code == 201 and set(made["data"]) <= {"id", "title", "owner", "status", "amount"}, made)
code, data = every_row(BT)
check("the new record is in the page's data", code == 200 and any(r["id"] == created for r in data["data"]), (code, created))
code, _, body = act(BT, "lead_new", "submit", {"input": {"title": f"For the owner {RUN}", "owner": owner_id}})
check("the record rules apply to the app as to the API: bob may not make a record that is the owner's", code == 403, (code, body))
code, _, body = act(BT, "lead_new", "submit", {"input": {"title": "x", "owner": bob_id, "secret": "y"}})
check("a field the page does not show cannot be written", code == 422 and "not a field of this page" in body["error"]["message"], (code, body))
code, _, body = act(BT, "lead_new", "submit", {"input": {}})
check("an empty create is refused", code == 422, (code, body))
code, _, body = act(BT, "lead_new", "submit", {"input": {"title": "x"}, "model": "memo"})
check("the request cannot name a model", code in (400, 422), (code, body))
code, _, body = act(BT, "lead_new", "nothing", {"input": {"title": "x"}})
check("an action the page does not declare is a 404", code == 404, (code, body))
code, _, body = act(BT, "lead_admin", "submit", {"input": {"title": "x"}})
code2, _, missing = act(BT, "nosuch", "submit", {"input": {"title": "x"}})
check("an action of a page he may not see looks like one of a page that does not exist", code == code2 == 404 and body["error"]["message"] == missing["error"]["message"], (body, missing))

# retrying a create with the same key gives the first answer, once
key, body_ = f"k-{RUN}", {"input": {"title": f"Once {RUN}", "owner": bob_id}}
code, h1, first = act(BT, "lead_new", "submit", body_, key)
code2, h2, again = act(BT, "lead_new", "submit", body_, key)
check("a retry with the same Idempotency-Key gives the same answer", code == code2 == 201 and first["data"]["id"] == again["data"]["id"] and h2.get("Idempotent-Replayed") == "true", (code, code2, first, again))
code, data = every_row(BT)
check("and the record exists once", sum(r["title"] == f"Once {RUN}" for r in data["data"]) == 1, code)
code, _, body = act(BT, "lead_new", "submit", {"input": {"title": f"Other {RUN}", "owner": bob_id}}, key)
check("the same key for another request is refused", code == 422, (code, body))
code, _, body = act(BT, "lead_new", "submit", body_, "k" * 201)
check("a key that is too long is refused", code == 422, (code, body))
code, _, body = act(OT, "lead_new", "submit", {"input": {"title": f"Owner once {RUN}", "owner": owner_id}}, key)
check("another person's use of the same key is independent", code == 201, (code, body))

# update and delete, through a page that declares them
code, _, body = act(BT, "lead_edit", "save", {"id": created, "input": {"title": f"Changed {RUN}"}})
check("an update through the edit page (200)", code == 200 and body["data"]["title"] == f"Changed {RUN}", (code, body))
code, _, body = act(BT, "lead_edit", "save", {"id": created, "input": {"owner": owner_id}})
check("it cannot change a field the edit page does not show (the record's owner)", code == 422, (code, body))
foreign = mine_owner[0]["id"] if mine_owner else "lead:none"
code, _, body = act(BT, "lead_edit", "save", {"id": foreign, "input": {"title": "mine now"}})
code2, _, absent = act(BT, "lead_edit", "save", {"id": "lead:nosuchrecord", "input": {"title": "x"}})
check("a record he may not read looks like one that does not exist, for a change too", code == code2 == 404 and body["error"]["message"] == absent["error"]["message"], (body, absent))
code, _, body = act(BT, "lead_edit", "remove", {"id": created, "input": {"title": "x"}})
check("a delete takes no values", code == 422, (code, body))
code, _, body = act(BT, "lead_edit", "remove", {"id": foreign})
check("he cannot delete a record he may not read", code == 404, (code, body))
code, _, body = act(BT, "lead_edit", "remove", {"id": created})
check("a delete through the edit page (200)", code == 200 and body["deleted"] == created, (code, body))
code, _, body = act(BT, "lead_edit", "remove", {"id": created})
check("deleting again is a 404", code == 404, (code, body))
code, odata = every_row(OT)
check("the owner's record is untouched by all that", any(r["id"] == foreign and r["title"] == f"Owner's {RUN}" for r in odata["data"]), code)

# --- operations: plugin functions the plugin lists in [[nexus.operations]], run as the caller
code, _, made = act(BT, "lead_new", "submit", {"input": {"title": f"Op {RUN}", "owner": bob_id}})
op_lead = made["data"]["id"] if code == 201 else None
code, _, listing = nx("GET", "/catalog", BT)
check("the hand-made operations page is loaded from the plugin's nexus_pages/", "tokplug.lead_ops" in [p["id"] for p in listing["pages"]], listing)
code, _, body = nx("GET", "/pages/tokplug.lead_ops/data/mine", BT)
mine_ops = body["data"] if code == 200 else []
check("a read operation answers the caller's rows, as the function returns them", code == 200 and any(r.get("id") == op_lead for r in mine_ops), (code, body))
check("only the declared result fields are sent", all(set(r) <= {"id", "title"} for r in mine_ops), mine_ops)
check("and only the caller's own, by the record rules the function runs under", not any("Owner's" in r.get("title", "") for r in mine_ops), mine_ops)
code, _, one = nx("GET", "/pages/tokplug.lead_ops/data/mine?limit=1", BT)
check("a read operation is paged by the id of its rows", code == 200 and len(one["data"]) == 1 and one["next"] == one["data"][0]["id"], (code, one))
seen_ops, after = [], None
for _ in range(50):
    code, _, pg = nx("GET", "/pages/tokplug.lead_ops/data/mine?limit=1" + (f"&after={after}" if after else ""), BT)
    seen_ops += [r["id"] for r in pg["data"]] if code == 200 else []
    after = pg.get("next") if code == 200 else None
    if not after:
        break
check("and paging through it repeats and skips nothing", len(seen_ops) == len(set(seen_ops)) == len(mine_ops), (seen_ops, len(mine_ops)))
code, _, body = nx("GET", "/pages/tokplug.lead_ops/data/mine?owner=x", BT)
check("a read operation takes only the inputs the plugin declared", code == 422, (code, body))
code, _, body = nx("GET", "/pages/tokplug.lead_ops/data/mine?limit=0", BT)
check("and a limit between 1 and 200", code == 422, (code, body))
code, _, body = nx("GET", "/pages/tokplug.lead_ops/data/rename", BT)
check("a write operation is not a data source", code == 404, (code, body))
code, _, body = nx("POST", "/pages/tokplug.lead_ops/actions/rename", BT, {"input": {"id": op_lead, "title": "x"}})
check("a write needs an Idempotency-Key", code == 422, (code, body))
key = "op-" + RUN
code, h, body = nx("POST", "/pages/tokplug.lead_ops/actions/rename", BT, {"input": {"id": op_lead, "title": f"Renamed {RUN}"}}, {"Idempotency-Key": key})
check("a write operation runs the function as the caller (200)", code == 200 and body["data"] == {"id": op_lead, "title": f"Renamed {RUN}"}, (code, body))
code, h2, again = nx("POST", "/pages/tokplug.lead_ops/actions/rename", BT, {"input": {"id": op_lead, "title": f"Renamed {RUN}"}}, {"Idempotency-Key": key})
check("a retry with the same key is answered, not run again", code == 200 and again == body and h2.get("Idempotent-Replayed") == "true", (code, again))
code, _, body = nx("POST", "/pages/tokplug.lead_ops/actions/rename", BT, {"id": op_lead, "input": {"title": f"Row {RUN}"}}, {"Idempotency-Key": key + "r"})
check("the record a row action was pressed on is the operation's `id` input", code == 200 and body["data"] == {"id": op_lead, "title": f"Row {RUN}"}, (code, body))
code, _, body = nx("POST", "/pages/tokplug.lead_ops/actions/rename", BT, {"id": op_lead, "input": {"id": foreign, "title": "z"}}, {"Idempotency-Key": key + "s"})
check("but not twice: it cannot also be sent in `input`", code == 422, (code, body))
code, _, body = nx("POST", "/pages/tokplug.lead_ops/actions/rename", BT, {"input": {"id": op_lead, "title": "y", "amount": "9"}}, {"Idempotency-Key": key + "b"})
check("an input the plugin did not declare is refused", code == 422, (code, body))
code, _, body = nx("POST", "/pages/tokplug.lead_ops/actions/rename", BT, {"input": {"id": op_lead, "title": 5}}, {"Idempotency-Key": key + "c"})
check("and one of the wrong type", code == 422, (code, body))
code, _, body = nx("POST", "/pages/tokplug.lead_ops/actions/rename", BT, {"input": {"id": foreign, "title": "mine now"}}, {"Idempotency-Key": key + "d"})
check("the record rules still apply inside the function: another person's record is not changed", code in (403, 404, 422) and code != 200, (code, body))
code, odata = every_row(OT)
check("(and it is still the owner's, untouched)", any(r["id"] == foreign and r["title"] == f"Owner's {RUN}" for r in odata["data"]), code)
code, _, body = nx("POST", "/pages/tokplug.lead_ops/actions/not_declared", BT, {"input": {}}, {"Idempotency-Key": key + "e"})
check("an action the page does not declare is a 404", code == 404, (code, body))

# --- devices
code, _, listing = nx("GET", "/devices", BT)
active = [d for d in listing["devices"] if d["name"].endswith(RUN) and not d["revoked_at"]] if code == 200 else []
check("bob lists his devices, this run's app among them and marked as the current one", len(active) == 1 and active[0]["id"] == bob["device_id"] == listing["current"], (code, listing))
check("a device's key is never shown", "public_key" not in json.dumps(listing) and "hash" not in json.dumps(listing), listing)
code, _, body = nx("DELETE", f"/devices/{owner['device_id']}", BT)
check("he cannot remove someone else's device", code in (403, 404), (code, body))
code, _, body = nx("GET", "/catalog", OT)
check("(the owner's app still works)", code == 200, (code, body))

# --- refreshing
if bob_key is None:
    print("skip refresh checks: the Python package `cryptography` is not installed")
else:
    def refresh(token, key, when=None, tamper=False):
        when = int(time.time()) if when is None else when
        message = f"nexus-refresh:{hashlib.sha256(token.encode()).hexdigest()}:{when}".encode()
        signature = bytearray(key.sign(message))
        if tamper:
            signature[0] ^= 1
        return nx("POST", "/auth/token", body={"grant_type": "refresh_token", "refresh_token": token, "proof": {"timestamp": when, "signature": base64.b64encode(bytes(signature)).decode()}})
    code, _, body = refresh(bob["refresh_token"], bob_key, tamper=True)
    check("a refresh with a bad signature is refused", code == 401, (code, body))
    code, _, body = refresh(bob["refresh_token"], owner_key)
    check("a stolen refresh token is no use without the device's key", code == 401, (code, body))
    code, _, body = refresh(bob["refresh_token"], bob_key, when=int(time.time()) - 3600)
    check("an old proof is refused (no replay)", code == 401, (code, body))
    code, _, new = refresh(bob["refresh_token"], bob_key)
    check("a good refresh gives new tokens", code == 200 and new["access_token"] != BT and new["refresh_token"] != bob["refresh_token"] and new["device_id"] == bob["device_id"], (code, new))
    code, _, body = nx("GET", "/catalog", new["access_token"])
    check("the new access token works", code == 200, (code, body))
    bob["access_token"], bob["refresh_token"] = new["access_token"], new["refresh_token"]
    BT = new["access_token"]

# --- signing out
code, _, body = nx("DELETE", f"/devices/{bob['device_id']}", BT)
check("he removes his own device", code in (200, 204), (code, body))
code, _, body = nx("GET", "/catalog", BT)
check("its access token stops at once", code == 401, (code, body))
code, _, body = nx("POST", "/auth/revoke", OT, {})
check("the owner signs out with /auth/revoke", code in (200, 204), (code, body))
code, _, body = nx("GET", "/catalog", OT)
check("and that token stops at once", code == 401, (code, body))
if bob_key is not None:
    code, _, body = refresh(bob["refresh_token"], bob_key)
    check("a removed device cannot refresh either", code == 401, (code, body))

# --- a second factor, and the device-code sign-in
def totp(secret, step):
    key = base64.b32decode(secret + "=" * (-len(secret) % 8))
    h = hmac.new(key, struct.pack(">Q", step), "sha1").digest()
    o = h[19] & 15
    return "%06d" % ((struct.unpack(">I", h[o:o + 4])[0] & 0x7FFFFFFF) % 10**6)

def authorize_with(browser, mfa_code=None):
    body = {"code_challenge": challenge_of("m" * 50), "redirect_uri": REDIRECT, "state": "s"}
    if mfa_code is not None:
        body["mfa_code"] = mfa_code
    return browser.call("POST", f"{API}/auth/authorize", body)

def set_policy(value):
    code, body = owner_b.call("PUT", "/api/settings/auth.mfa.policy", {"value": value})
    check(f"the organization's second-factor policy is {value}", code in (200, 204), (code, body))

code, status = owner_b.call("GET", "/api/auth/mfa/status")
check("no second factor to begin with, and none asked for", code == 200 and not status["enrolled"] and status["needs"] == "nothing", (code, status))
code, body = authorize_with(owner_b)
check("so the app connects without a code", code == 200, (code, body))
code, body = Browser().call("GET", "/api/auth/mfa/status")
check("the factor's endpoints need a signed-in person", code in (401, 403), (code, body))

set_policy("required")
code, status = owner_b.call("GET", "/api/auth/mfa/status")
check("a required policy asks them to set one up", status["needs"] == "enroll", status)
code, body = authorize_with(owner_b)
check("the app is no way around it: no login code without a factor", code == 403 and body["error"]["mfa"] == "enroll", (code, body))

code, enrolled = owner_b.call("POST", "/api/auth/mfa/enroll", {"account": "owner"})
check("setting up gives a secret and an authenticator link", code == 200 and enrolled["uri"].startswith("otpauth://totp/") and enrolled["secret"] in enrolled["uri"], (code, enrolled))
code, body = authorize_with(owner_b)
check("an unfinished setup protects nothing yet", code == 403 and body["error"]["mfa"] == "enroll", (code, body))
code, body = owner_b.call("POST", "/api/auth/mfa/confirm", {"code": "12345"})
check("a code that is not six digits does not finish the setup", code == 422, (code, body))
now_step = int(time.time() // 30)
code, done = owner_b.call("POST", "/api/auth/mfa/confirm", {"code": totp(enrolled["secret"], now_step)})
recovery = done.get("recovery_codes", []) if code == 200 else []
check("the first right code turns it on and shows ten recovery codes once", code == 200 and len(recovery) == 10 and len(set(recovery)) == 10, (code, done))
code, body = owner_b.call("POST", "/api/auth/mfa/enroll", {})
check("a second setup while one is on is refused", code == 422, (code, body))
code, status = owner_b.call("GET", "/api/auth/mfa/status")
check("the status says so", status["enrolled"] and status["needs"] == "code" and status["recovery_codes_left"] == 10 and "secret" not in json.dumps(status), status)

code, body = authorize_with(owner_b)
check("now the app's login asks for the code", code == 403 and body["error"]["mfa"] == "code", (code, body))
code, body = authorize_with(owner_b, "000000" if totp(enrolled["secret"], now_step) != "000000" else "000001")
check("a wrong code is refused", code == 403 and body["error"]["mfa"] == "code" and "not right" in body["error"]["message"], (code, body))
good = totp(enrolled["secret"], now_step + 1)
code, body = authorize_with(owner_b, good)
check("the right code gives the login code", code == 200 and "code=" in body["redirect"], (code, body))
code, body = authorize_with(owner_b, good)
check("a code works once, even inside its time", code == 403, (code, body))
code, body = authorize_with(owner_b, totp(enrolled["secret"], now_step - 5))
check("an old code is refused", code == 403, (code, body))
code, body = authorize_with(owner_b, recovery[0])
check("a recovery code works instead", code == 200, (code, body))
code, body = authorize_with(owner_b, recovery[0])
check("once", code == 403, (code, body))
code, body = authorize_with(owner_b, recovery[1].upper().replace("-", " "))
check("a recovery code is read without case or dash", code == 200, (code, body))
code, status = owner_b.call("GET", "/api/auth/mfa/status")
check("two are spent", status["recovery_codes_left"] == 8, status)

code, body = owner_b.call("POST", "/api/auth/mfa/remove", {"code": recovery[2]})
check("a required factor cannot be removed", code == 403, (code, body))
code, status = owner_b.call("GET", "/api/auth/mfa/status")
check("and the refused attempt spent nothing", status["enrolled"] and status["recovery_codes_left"] == 8, status)
set_policy("optional")

# the device code: an app with no browser shows a short code
code, _, started = nx("POST", "/auth/device", body={"name": f"kiosk {RUN}", "platform": "linux"})
check("an app asks for a device code, no sign-in needed", code == 200 and started["device_code"] and len(started["user_code"]) == 9 and started["interval"] >= 1 and started["verification_path"] == "/web/nexus/device", (code, started))
code, _, body = nx("POST", "/auth/device", body={"name": "", "platform": "linux"})
check("a nameless app is refused", code == 400, (code, body))
pub, _ = public_key()
poll = lambda dc: nx("POST", "/auth/token", body={"grant_type": "urn:ietf:params:oauth:grant-type:device_code", "device_code": dc, "device": {"name": "kiosk", "platform": "linux", "app_version": "0.1", "public_key": pub}})
code, _, body = poll(started["device_code"])
check("until the person decides, the answer is `authorization_pending`", code == 400 and body["error"]["reason"] == "authorization_pending", (code, body))
code, _, body = poll(started["device_code"])
check("polling faster than the interval is told to slow down", code == 400 and body["error"]["reason"] == "slow_down", (code, body))
code, _, body = poll("aec_" + "0" * 64)
check("an unknown device code has run out", code == 400 and body["error"]["reason"] == "expired_token", (code, body))

code, body = Browser().call("GET", f"{API}/auth/device/request?user_code={started['user_code']}")
check("looking at a request needs a signed-in person", code in (401, 403), (code, body))
code, seen = owner_b.call("GET", f"{API}/auth/device/request?user_code={started['user_code'].lower().replace('-', '')}")
check("the person sees which app asks and from where, typing the code any way", code == 200 and seen["name"] == f"kiosk {RUN}" and seen["platform"] == "linux" and seen["ip"], (code, seen))
code, body = owner_b.call("GET", f"{API}/auth/device/request?user_code=BBBB-BBBB")
check("a code nobody asked for is not found", code == 404, (code, body))
code, body = owner_b.call("POST", f"{API}/auth/device/decision", {"user_code": started["user_code"], "approve": True})
check("approving needs their second factor too", code == 403 and body["error"]["mfa"] == "code", (code, body))
code, body = owner_b.call("POST", f"{API}/auth/device/decision", {"user_code": started["user_code"], "approve": True, "mfa_code": recovery[3]})
check("with it they approve", code == 200, (code, body))
time.sleep(5.2)
code, _, tokens = poll(started["device_code"])
check("the app's next poll signs it in", code == 200 and tokens["access_token"].startswith("aen_"), (code, tokens))
code, _, body = nx("GET", "/catalog", tokens["access_token"])
check("and the tokens work", code == 200, (code, body))
time.sleep(5.2)
code, _, body = poll(started["device_code"])
check("a device code signs in once", code == 400 and body["error"]["reason"] == "expired_token", (code, body))
code, body = owner_b.call("POST", f"{API}/auth/device/decision", {"user_code": started["user_code"], "approve": True, "mfa_code": recovery[4]})
check("and cannot be approved again", code == 404, (code, body))

code, _, other = nx("POST", "/auth/device", body={"name": f"stranger {RUN}", "platform": "linux"})
code, body = owner_b.call("POST", f"{API}/auth/device/decision", {"user_code": other["user_code"], "approve": False})
check("a refusal needs no factor", code == 200, (code, body))
time.sleep(5.2)
code, _, body = poll(other["device_code"])
check("the refused app is told so", code == 403 and body["error"]["reason"] == "access_denied", (code, body))

bob_b = sign_in(USER2, PASSWORD2)
code, _, third = nx("POST", "/auth/device", body={"name": f"bob's {RUN}", "platform": "linux"})
code, body = bob_b.call("POST", f"{API}/auth/device/decision", {"user_code": third["user_code"], "approve": True})
check("a person without a factor, where none is required, approves with no code", code == 200, (code, body))
time.sleep(5.2)
code, _, bobs = poll(third["device_code"])
code2, _, body = nx("GET", "/devices", bobs.get("access_token"))
check("and the app is signed in as them, not as anyone else", code == 200 and code2 == 200 and body["current"] == bobs["device_id"] and all(d["id"] != tokens["device_id"] for d in body["devices"]), (code, code2, body))

# a factor is removed with a code, and the policy is put back
code, body = owner_b.call("POST", "/api/auth/mfa/remove", {"code": "000000" if totp(enrolled["secret"], now_step) != "000000" else "000001"})
check("removing it needs a right code", code == 403, (code, body))
code, body = owner_b.call("POST", "/api/auth/mfa/remove", {"code": recovery[5]})
check("a recovery code will do", code == 200, (code, body))
code, status = owner_b.call("GET", "/api/auth/mfa/status")
check("it is gone, with its recovery codes", not status["enrolled"] and status["recovery_codes_left"] == 0 and status["needs"] == "nothing", status)
code, body = authorize_with(owner_b)
check("and the app connects without a code again", code == 200, (code, body))


finish()
