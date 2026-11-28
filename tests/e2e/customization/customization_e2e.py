"""Overlays end to end over HTTP: an administrator customizes the pages of `custplug` and the pages
served to people change; see README.md in this folder for the one-time setup.

Run: python3 customization_e2e.py. Each run archives the overlays it made, so it can be repeated.
Exits 1 when a check fails."""
import os, sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "api_tokens"))
os.environ.setdefault("AETHER_URL", "http://127.0.0.1:17891")
from e2e_lib import *  # noqa: E402

LIST, FORM = "/cust/deals", "/cust/deals/{id}"
F_TITLE, F_STAGE, F_AMOUNT, F_CLOSE, F_NOTES = (
    "fld_rflmdhbqgu4eax7eob37",
    "fld_dfwh4b6yx5v6ar3pdsxl",
    "fld_qob7hblbkkkaph7722hi",
    "fld_lm35gpfoe6aap7ad5yo4",
    "fld_o5o2qg2nryp232hmu7ab",
)


def first_view(node, kind):
    if node.get("type") == "view" and node.get("viewType") == kind:
        return node
    for child in node.get("children") or []:
        found = first_view(child, kind)
        if found:
            return found


def columns(page):
    view = first_view(page, "list")
    cols = next(c for c in view["children"] if c["type"] == "columns")
    return [(c.get("field"), c.get("label")) for c in cols["children"]]


def form_groups(page):
    view = first_view(page, "form")
    return [
        (g.get("title"), [f.get("name") for f in g.get("children") or []])
        for g in view["children"]
        if g["type"] == "group"
    ]


admin = Browser()
admin.call("GET", "/api/auth/methods")
code, body = admin.call("POST", "/api/auth/login", {"username": USER, "password": PASSWORD})
check("the owner signs in", code == 200, (code, body))

bob = Browser()
bob.call("GET", "/api/auth/methods")
code, body = bob.call("POST", "/api/auth/login", {"username": "bob", "password": PASSWORD})
check("bob signs in", code == 200, (code, body))

# --- who may customize
code, _ = bob.call("GET", "/api/ui/customize/pages")
check("an ordinary member may not list customizable pages", code == 403, code)
code, _ = bob.call("POST", "/api/ui/customize/overlays", {"page": LIST, "label": "x"})
check("an ordinary member may not make an overlay", code == 403, code)

# --- tidy what an earlier run left
code, pages = admin.call("GET", "/api/ui/customize/pages")
check("the administrator lists customizable pages", code == 200, (code, pages))
routes = [p["route"] for p in (pages or {}).get("pages", [])]
check("both pages of the plugin are offered", LIST in routes and FORM in routes, routes)
for route in (LIST, FORM):
    code, meta = admin.call("GET", "/api/ui/customize/pages/" + route.lstrip("/"))
    for overlay in (meta or {}).get("overlays", []):
        if overlay["state"] == "active":
            admin.call("POST", f"/api/ui/customize/overlays/{overlay['id']}/archive", {"reason": "e2e cleanup"})

code, plain = bob.call("GET", "/api/ui/pages" + LIST)
check("bob is served the list as the plugin made it", code == 200 and columns(plain["page"]) == [("title", None), ("stage", None), ("amount", None)], (code, plain))

# --- editor metadata
code, meta = admin.call("GET", "/api/ui/customize/pages/cust/deals")
check("the list page's metadata names its model and columns", code == 200 and meta["model"]["name"] == "deal" and meta["columns"] == ["title", "stage", "amount"], (code, meta))
check("the list page supports list operations", "list_columns" in meta.get("operations", []) and "form_sections" not in meta.get("operations", []), meta.get("operations"))
check("fields carry their ids", any(f["id"] == F_TITLE for f in meta["model"]["fields"]), meta["model"])
roles = meta.get("roles", [])
seller = next((r for r in roles if r.endswith("seller")), None)
check("the plugin's role is offered as an audience", seller is not None, roles)
code, _ = admin.call("GET", "/api/ui/customize/pages/nowhere/at/all")
check("an unknown page answers 404", code == 404, code)

# --- an overlay for everyone on the list
code, made = admin.call("POST", "/api/ui/customize/overlays", {"page": LIST, "label": "Org list " + RUN})
check("an overlay is made", code == 201 and made.get("id", "").startswith("ui_overlays:"), (code, made))
org_list = made["id"]

bad = {"ops": [{"set_label": {"field": "fld_nope", "label": "x"}}, {"list_sort": {"field": F_NOTES}}, {"eval": "1"}]}
code, body = admin.call("PUT", f"/api/ui/customize/overlays/{org_list}", {"document": bad})
paths = [e["path"] for e in (body or {}).get("errors", [])] if isinstance(body, dict) else []
check("a bad draft is refused with JSON paths", code == 422 and "/document/ops/0/set_label/field" in paths and any(p.startswith("/document/ops/2") for p in paths), (code, body))

doc = {"schema_version": 1, "ops": [
    {"list_columns": [{"field": F_AMOUNT, "label": "Value"}, {"field": "title"}, {"field": F_STAGE, "visible": False}, {"field": F_CLOSE}]},
    {"list_sort": {"field": F_CLOSE, "direction": "desc"}},
    {"add_filter": {"field": F_STAGE, "label": "Stage", "options": "new,won"}},
]}
code, body = admin.call("PUT", f"/api/ui/customize/overlays/{org_list}", {"document": doc})
check("a good draft is saved", code == 200, (code, body))

code, served = bob.call("GET", "/api/ui/pages" + LIST)
check("a draft is not served", columns(served["page"]) == [("title", None), ("stage", None), ("amount", None)], columns(served["page"]))

code, preview = admin.call("POST", f"/api/ui/customize/overlays/{org_list}/preview", {})
check("the preview shows the draft", code == 200 and [c[0] for c in columns(preview["page"])] == ["amount", "title", "expected_close"], (code, preview))

code, body = admin.call("POST", f"/api/ui/customize/overlays/{org_list}/publish", {"reason": "e2e"})
check("the draft is published as version 1", code == 200 and body.get("version") == 1, (code, body))

code, served = bob.call("GET", "/api/ui/pages" + LIST)
cols = columns(served["page"])
view = first_view(served["page"], "list")
check("bob is served the reordered, relabelled columns", [c[0] for c in cols] == ["amount", "title", "expected_close"] and cols[0][1] == "Value", cols)
check("the default order is the overlay's", view.get("default_order") == "-expected_close", view.get("default_order"))
check("the added filter is served", any(c["type"] == "filter" and c.get("field") == "stage" for c in view["children"]), view["children"])
check("an added column gets the model's hints", any(c.get("field") == "expected_close" and c.get("modelType") == "date" for c in next(c for c in view["children"] if c["type"] == "columns")["children"]), view)

# --- an overlay for one role, on the form
code, made = admin.call("POST", "/api/ui/customize/overlays", {"page": FORM, "label": "Seller form " + RUN, "roles": [seller]})
check("a role overlay is made", code == 201, (code, made))
seller_form = made["id"]
code, body = admin.call("POST", "/api/ui/customize/overlays", {"page": FORM, "label": "x", "roles": ["no.such.role"]})
check("an unknown role is refused", code == 422, (code, body))

code, body = admin.call("PUT", f"/api/ui/customize/overlays/{seller_form}", {"document": {"ops": [{"hide": {"field": F_TITLE}}]}})
check("hiding a required field with no default is refused", code == 422, (code, body))
code, body = admin.call("PUT", f"/api/ui/customize/overlays/{seller_form}", {"document": {"ops": [
    {"form_sections": [{"label": "Deal", "fields": [F_TITLE, F_STAGE]}, {"label": "Forecast", "fields": [F_AMOUNT, F_CLOSE]}]},
    {"hide": {"field": F_NOTES}},
    {"set_label": {"field": F_STAGE, "label": "Phase"}},
]}})
check("the form draft is saved", code == 200, (code, body))
code, body = admin.call("POST", f"/api/ui/customize/overlays/{seller_form}/publish", {})
check("the form overlay is published", code == 200, (code, body))

code, served = bob.call("GET", "/api/ui/pages/cust/deals/7")
check("bob, who is not a seller, gets the plugin's form", form_groups(served["page"]) == [("Main", ["title", "stage", "amount"]), ("More", ["expected_close", "notes"])], form_groups(served["page"]))
code, preview = admin.call("POST", f"/api/ui/customize/overlays/{seller_form}/preview", {"role": seller})
check("a seller gets the sections, without notes", code == 200 and form_groups(preview["page"]) == [("Deal", ["title", "stage"]), ("Forecast", ["amount", "expected_close"])], (code, preview))

# --- history, revert, archive
code, full = admin.call("GET", f"/api/ui/customize/overlays/{org_list}")
check("the overlay keeps its history", code == 200 and [v["version"] for v in full["versions"]] == [1], (code, full))
code, body = admin.call("POST", f"/api/ui/customize/overlays/{org_list}/revert", {"version": 0})
check("reverting to version 0 publishes no changes", code == 200 and body.get("version") == 2, (code, body))
code, served = bob.call("GET", "/api/ui/pages" + LIST)
check("the list is back as the plugin made it", columns(served["page"]) == [("title", None), ("stage", None), ("amount", None)], columns(served["page"]))
code, body = admin.call("POST", f"/api/ui/customize/overlays/{org_list}/revert", {"version": 1})
code, served = bob.call("GET", "/api/ui/pages" + LIST)
check("restoring version 1 serves it again", code == 200 and [c[0] for c in columns(served["page"])] == ["amount", "title", "expected_close"], columns(served["page"]))

# --- export and import
code, exported = admin.call("GET", "/api/ui/customize/export")
labels = [o["label"] for o in (exported or {}).get("overlays", [])]
check("the export holds both overlays", code == 200 and exported.get("kind") == "aether.overlays" and "Org list " + RUN in labels and "Seller form " + RUN in labels, (code, exported))
broken = {"kind": "aether.overlays", "overlays": [{"page": LIST, "label": "Broken " + RUN, "document": {"ops": [{"hide": {"field": "fld_gone"}}]}}]}
code, body = admin.call("POST", "/api/ui/customize/import", broken)
check("an import with a bad overlay imports nothing", code == 422, (code, body))
code, body = admin.call("POST", "/api/ui/customize/import", exported)
check("the export imports again as new versions", code == 200 and body.get("imported") == len(exported["overlays"]), (code, body))
code, full = admin.call("GET", f"/api/ui/customize/overlays/{org_list}")
check("an import adds a version of the matching overlay", full["versions"][0]["action"] == "import", full["versions"][:2])

for overlay in (org_list, seller_form):
    code, _ = admin.call("POST", f"/api/ui/customize/overlays/{overlay}/archive", {"reason": "e2e done"})
    check("an overlay is archived", code == 200, code)
code, served = bob.call("GET", "/api/ui/pages" + LIST)
check("an archived overlay is no longer served", columns(served["page"]) == [("title", None), ("stage", None), ("amount", None)], columns(served["page"]))

finish()
