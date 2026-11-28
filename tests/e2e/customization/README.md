# Overlays, end to end

`customization_e2e.py` (about 45 checks) drives a running server over HTTP as an administrator who customizes a
plugin's pages and as an ordinary member (`bob`) who is served them. It checks what unit tests cannot: that only
`ui.customize` may use the API; that a draft is checked (with JSON paths) but not served; that a published overlay
reorders, relabels and hides list columns, sets the default order and adds a filter on the page `GET /api/ui/pages/…`
serves; that a role overlay regroups a form only for that role; that a required field cannot be hidden; history,
revert to version 0 and back; export, an all-or-nothing import; and archiving.

`hooks_e2e.py` (about 25 checks) does the same for save hooks: only `ui.customize` plus `hook.manage` may use
`/api/ui/customize/hooks`; a script without its event's function, or on an unknown model, is refused; trying a script
saves nothing; a switched-off hook does nothing; a switched-on one refuses a create and an update over the record API
with its own message and fills in a field on a save it allows; and runs and switching are logged.

It uses the shared helpers in `../api_tokens/e2e_lib.py`.

## One-time setup

A tiny plugin (`custplug`: a model `deal`, a list page `/cust/deals`, a form page `/cust/deals/{id}`, and a role
`seller`) in a throwaway instance, with an administrator `owner` and an ordinary member `bob`. Build the binary
(`cargo build -p aether`), have SurrealDB running (user root, password root), then, from this folder:

```sh
DB_PORT=8000 ./setup.sh     # configuration, core database, organization, users, plugin
./serve.sh                  # the server on 127.0.0.1:17891; leave it running
python3 customization_e2e.py
python3 hooks_e2e.py
```

`setup.sh` is for an empty database; with `surreal start memory` run it again after each restart of SurrealDB. Each run
archives the overlays it made, so it can be repeated.
