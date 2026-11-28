"""Save hooks end to end over HTTP: the owner writes a hook on `custplug`'s deals, tries it, switches it
on, and records saved over the record API are refused or filled in by it; see README.md for the setup.

Run: python3 hooks_e2e.py. Each run reuses its hook and switches it off at the end, so it can be repeated.
Exits 1 when a check fails."""
import os, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "api_tokens"))
os.environ.setdefault("AETHER_URL", "http://127.0.0.1:17891")
from e2e_lib import *  # noqa: E402

MODEL = "mdl_3ximsw4gbhucyz3yqotq"  # custplug's `deal`
LABEL = "E2E forbidden titles"
RECORDS = "/api/v1/custplug/deal"
RUN = str(int(time.time()))
SOURCE = """fn before_save(input) {
    if input.record.title.contains("forbidden") && !("seller" in input.actor.roles) {
        fail("Forbidden titles need a seller");
    }
    #{ notes: "checked by hook v1" }
}"""

admin = Browser()
admin.call("GET", "/api/auth/methods")
code, body = admin.call("POST", "/api/auth/login", {"username": USER, "password": PASSWORD})
check("the owner signs in", code == 200, (code, body))
bob = Browser()
bob.call("GET", "/api/auth/methods")
code, body = bob.call("POST", "/api/auth/login", {"username": "bob", "password": PASSWORD})
check("bob signs in", code == 200, (code, body))

# --- who may keep hooks
code, _ = bob.call("GET", "/api/ui/customize/hooks")
check("an ordinary member may not list hooks", code == 403, code)
code, _ = bob.call("POST", "/api/ui/customize/hooks/preview", {"event": "before_save", "language": "rhai", "source": SOURCE, "record": {}})
check("an ordinary member may not try a hook", code == 403, code)

code, listed = admin.call("GET", "/api/ui/customize/hooks")
check("the owner lists hooks", code == 200 and listed.get("error_limit") == 5, (code, listed))

# --- a script is checked before it is kept
code, body = admin.call("POST", "/api/ui/customize/hooks", {"label": "Broken " + RUN, "model": MODEL, "event": "before_save", "language": "rhai", "source": "fn other(input) { () }"})
check("a hook without its event's function is refused", code == 422 and body["errors"][0]["path"] == "/source", (code, body))
code, body = admin.call("POST", "/api/ui/customize/hooks", {"label": "Elsewhere " + RUN, "model": "mdl_nosuchmodel0000000", "event": "before_save", "language": "rhai", "source": SOURCE})
check("a hook on an unknown model is refused", code == 422 and body["errors"][0]["path"] == "/model", (code, body))

# --- the hook (made once, then saved again on later runs)
existing = [h for h in (listed or {}).get("hooks", []) if h["label"] == LABEL]
if existing:
    hook = existing[0]["id"]
    code, body = admin.call("PUT", f"/api/ui/customize/hooks/{hook}", {"source": SOURCE + "\n// run " + RUN, "reason": "e2e " + RUN})
    check("the hook is saved as a new version", code == 200 and body["version"] > existing[0]["version"], (code, body))
else:
    code, body = admin.call("POST", "/api/ui/customize/hooks", {"label": LABEL, "model": MODEL, "event": "before_save", "language": "rhai", "source": SOURCE})
    check("the hook is made, switched off", code == 201 and body["enabled"] is False, (code, body))
    hook = (body or {}).get("id")

# --- trying it saves nothing
code, tried = admin.call("POST", "/api/ui/customize/hooks/preview", {"event": "before_save", "language": "rhai", "source": SOURCE, "record": {"title": "a forbidden deal"}, "is_new": True})
check("trying it on a forbidden title refuses", code == 200 and tried["outcome"] == "refused" and tried["message"] == "Forbidden titles need a seller", (code, tried))
code, tried = admin.call("POST", "/api/ui/customize/hooks/preview", {"event": "before_save", "language": "rhai", "source": SOURCE, "record": {"title": "a forbidden deal"}, "roles": ["seller"]})
check("trying it as a seller fills in the notes", code == 200 and tried["outcome"] == "ok" and tried["result"] == {"notes": "checked by hook v1"}, (code, tried))

# --- switched off, it does nothing
code, body = admin.call("POST", f"/api/ui/customize/hooks/{hook}/disable", {"reason": "e2e start"})
check("the hook is switched off", code == 200, (code, body))
code, body = admin.call("POST", RECORDS, {"title": "forbidden while off " + RUN})
check("a switched-off hook refuses nothing", code in (200, 201), (code, body))

# --- switched on, it runs on every save
code, body = admin.call("POST", f"/api/ui/customize/hooks/{hook}/enable", {"reason": "e2e " + RUN})
check("the hook is switched on", code == 200 and body["enabled"] is True, (code, body))
code, body = admin.call("POST", RECORDS, {"title": "forbidden " + RUN})
message = ((body or {}).get("error") or {}).get("message", "")
check("a save the hook refuses is refused with its message", code in (400, 403, 409, 422) and "Forbidden titles need a seller" in message, (code, body))
code, listed_deals = admin.call("GET", RECORDS + "?limit=200")
titles = [d.get("title") for d in (listed_deals or {}).get("data", [])]
check("the refused deal was not saved", "forbidden " + RUN not in titles, titles[-5:])
code, made = admin.call("POST", RECORDS, {"title": "fine " + RUN})
deal = (made or {}).get("data", made) or {}
check("a save the hook allows gets its values", code in (200, 201) and deal.get("notes") == "checked by hook v1", (code, made))
code, body = admin.call("PATCH", f"{RECORDS}/{deal.get('id', 'x')}", {"title": "now forbidden " + RUN})
check("an update the hook refuses is refused", code in (400, 403, 409, 422), (code, body))

# --- the run log and history
code, full = admin.call("GET", f"/api/ui/customize/hooks/{hook}")
outcomes = [r["outcome"] for r in (full or {}).get("runs", [])]
check("the runs are logged", code == 200 and "refused" in outcomes and "ok" in outcomes, outcomes[:5])
actions = [v["action"] for v in (full or {}).get("versions", [])]
check("switching is kept in the history", "enable" in actions and "disable" in actions, actions[:5])
check("the source is only in the single read", "source" in full["hook"] and all("source" not in h for h in listed.get("hooks", [])), list(full["hook"]))

code, body = admin.call("POST", f"/api/ui/customize/hooks/{hook}/disable", {"reason": "e2e done"})
check("the hook is switched off again", code == 200, (code, body))
code, body = admin.call("POST", RECORDS, {"title": "forbidden after " + RUN})
check("switched off, the save goes through", code in (200, 201), (code, body))

finish()
