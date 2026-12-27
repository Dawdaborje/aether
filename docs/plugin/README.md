---
title: "Aether Plugin Documentation"
description: "A plugin or addon is a component meant to extend the features of aether."
section: plugin
status: stable
order: 10
---
# Aether Plugin Documentation

A plugin or addon is a component meant to extend the features of aether.

There are 2 ways to create a plugin:
- Workspace
- Plugin

# Workspace

A workspace packages related plugins for load/install. On the Apps launcher it is
normally a **folder**: each member that declares
`[app]` keeps its own icon inside that folder. Set `launcher = "flat"` (Base) to
list each member as its own home-grid tile instead. Plugins may also set
`[app] folder = "Time"` to create or join a named folder within the same
workspace category. Modules with only one sidebar menu fold into the host app
unless `[app] standalone = true`.
Set `[app] nav = true` to show a plugin as a link beside Users and Settings (home
menu and account menu) instead of a launcher tile.

Checked via `workspace.toml`:

```toml
[workspace]
name = "example"
label = "Example Workspace"
version = "0.0.1-beta"
description = "This is a description of an example"
long_description = """
This is the long description of an example
"""
# Folder on the Apps launcher. `group_icon` may be a Lucide id
# (`building-2`) or a path under the workspace (`./assets/example.svg`).
group_label = "Example"
group_icon = "./assets/example.svg"
# folder (default) | flat — flat lists each member on Apps home
# launcher = "folder"
# What the plugins are for; see Categories below.
categories = ["finance"]

[workspace.plugins]
company = { path = "./company" }
```

Member plugins are declared in `[workspace.plugins]`, as `name = { path = "..." }`
with the path relative to `workspace.toml`. This is the only supported form;
`[[addons]]` is rejected.

## Categories

A category says what a plugin is for (`finance`, `sales`), whatever workspace it
is in. Manage apps and each organization's app list filter by it. A plugin names its own in `plugin.toml`; the
`label` may be left out, then `finance` is shown as `Finance`:

```toml
[plugin]
categories = [{ name = "finance" }, { name = "hr", label = "People" }]
```

A plugin that names none has the `categories` of its `workspace.toml`. When that
names none either, it is under **Other**.

## Creating a plugin

```sh
aether --gen plugin --plugin-path company --plugin-language rust
```

Run `aether --gen` with no arguments for a wizard that asks whether you want a
plugin, a workspace or a config file, then the language, path, label,
description and author.

The last segment of `--plugin-path` is the plugin name (lowercase letters,
digits and `_`). Languages: `rhai` and `lua` (scripts, nothing to compile), `go`, `rust`, `typescript`,
`javascript`, `python`. No Extism CLI is needed. The command writes `plugin.toml`, a sample source file
(`main.rhai`, `main.lua`, or `src/main.go`, `src/lib.rs`, `src/main.ts`, `src/main.js`, `src/main.py`),
a `Makefile` (`make` builds `out/plugin.wasm`; scripts have none, as there is nothing to build), `README.md`, `.gitignore` and an
Apache License 2.0 `LICENSE` (only outside a workspace, whose own license covers its plugins) Generated compiled plugins depend on their language's SDK straight from its repository
(`github.com/Dawdaborje/aether_sdk_go`, `_rs`, `_ts` for TypeScript and JavaScript, `_py`); Rhai and Lua plugins have no
dependencies. The Rust SDK is in `sdks/rust`, with examples in `plugins/test`.

Pages are XML files under `pages/`; see [Visitors, public pages and the audit
trail](../architecture/access.md) and [Pages and data](pages.md) for showing a plugin's data.
Reusable UI fragments live under `components/`; see [UI components](components.md).
Plugins can add a viewer for their own file types; see [Document viewers](viewers.md).
Rules that act on records (on a write, on a schedule, by hand) go in `automations/<model>.json`; see
[Automations](automations.md). A workflow move can wait for people to agree; see [Approvals](approvals.md).
End-user help goes in a `manuals/` folder: manuals and glossary terms that open from the pages they are for; see
[Manuals and glossary](manuals.md).
Theme plugins may also ship `layouts/<name>.json` and `errors/<name>.json`; see
[Themes, layouts and navigation](../architecture/themes.md).

What a plugin may ask the kernel to do (database, cache, files, web APIs, other plugins) is
described in [Kernel commands](commands.md); small script plugins in [Rhai plugins](rhai.md) and [Lua plugins](lua.md).
Three `plugin.toml` keys control reach beyond the plugin's own data: `http_hosts` (outside hosts
`http::request` may call), `dependencies` (plugins it may call with `plugins::call` and whose events
it may listen to) and `bridges` (integrations it may call with `bridge::call`, see [Bridges](../bridges.md)).
`[[events]]` declares what a plugin announces and what it listens to (see
[Events between plugins](../architecture/events.md)).
`[[watch]]` entries tell a plugin when a file arrives in its folder (see
[File watches](../architecture/watch.md)). `[[command]]` entries are commands an administrator runs with `aether --command`
(see [Plugin commands](cli-commands.md)). `[[schedule]]` entries declare recurring background tasks; see
[the scheduler](../architecture/scheduler.md). Sending email and SMS is one command,
[`communication::send`](../architecture/communication.md). `[[ai_tool]]` entries offer functions to the AI assistant
(see [AI](../architecture/ai.md)); asking a model, and OCR, are the commands `ai::complete` and `ocr::parse`.
`[[api]]` entries offer models through a REST API for scripts and other systems, at `/api/v1/<plugin>/<model>`,
with API tokens and a generated OpenAPI description (see [API tokens, record API and webhooks](../architecture/api_and_webhooks.md)).
`[setup]` says how a plugin is offered to somebody starting a business, what it asks them and which function gets the
answers (see [Sign-up](../architecture/sign_up.md)).
`[[inbound]]` entries are addresses outside systems call, checked by signature or key before the plugin runs (see
[API tokens, record API and webhooks](../architecture/api_and_webhooks.md)).
`[edge]` says what Aether Edge does for the plugin near its devices: answer logins, run signed scripts on devices (see [Aether Edge](../architecture/edge.md)).
`[[nexus.operations]]` entries are the plugin functions the native app (MyAether, code name Nexus) may call, besides the models offered in `[[api]]`; without any, it may call none. Each has a `name` pages call it by, the `function` it runs, `writes = true` for one that changes data (default: a read), `input` (name -> `string`, `text`, `int`, `decimal`, `bool` or `date`; at most 32) and `result`, the only fields of the answer the app is shown (at most 64; a read must list them). The function runs as the person, with roles, capabilities, record rules and audit as for any call. A write needs an `Idempotency-Key`, so a retry does not run it twice; a read whose `result` has `id` is paged with `limit` and `after`. An administrator turns the app off for the organization with the setting `nexus.enabled = false`.

```toml
[[nexus.operations]]
name = "request_leave"
function = "request_leave"
writes = true
input = { leave_type = "string", start_date = "date", end_date = "date", reason = "text" }
result = ["id", "reference", "state"]
```

`[[realtime]]` entries are live topics browsers join over a WebSocket, authorized by a function of the plugin (see [Realtime](../architecture/realtime.md)).
`[[sfu]]` entries are video-meeting rooms, joined over a signaling socket and authorized the same way (see [Meetings](../architecture/meet_sfu.md)).
`[media_guard]` names the function that decides who may read the stored files the plugin guards (see [Media storage](../architecture/media.md)).
`[data]` declares how far the plugin's data is shared: `isolation = "platform" | "organization" | "user" | "<plugin>.<scope>"` (default `organization`) and `applies_to_models = "all"` or a list of model names. `<plugin>.<scope>` names a scope another plugin (one of this plugin's dependencies) provides with the functions `rule_scope_<scope>_allowed` and `rule_scope_<scope>_current`; the kernel then keeps the covered models in a database of their own for each key the provider announces (`org::scope_database`): the records of company `acme` are in the database `co_acme` of the organization's namespace, not in the organization's database. A read or write goes to the scope the person is working in (`rule_scope_<scope>_current`) and to no other; with none selected the call is refused. The provider's `rule_scope_<scope>_default` names where a caller with no scope is served; a job runs in the scope its request was in, and a recurring task once in each key the provider lists in `rule_scope_<scope>_keys` (see the scheduler). A visitor to one key's public pages is sent into it with `org::visit_scope`, which only the provider may call (see the access page). Cached reads are kept apart per key. One `db::transaction` cannot span two scopes, or a scope and the organization's own tables. The kernel knows nothing else about the scope. To move records made when scopes were a hidden `_scope` column, run `aether --migrate-scopes --org <org> --layout-backup <dir> --default-company <key>`: it exports the organization, copies each scope's records into its database and leaves the old rows until `aether --finish-scopes --org <org>`. Isolation decides where records live and whose they are; who may see which of them is still roles and record rules. Business data people share (customers, invoices, tickets) stays at `organization` or a company scope: `user` makes a record invisible to everyone but its maker, whatever their role, and is only for data that is private by nature (personal notes, drafts, saved searches). See the architecture page Data isolation. `organization` (the default) keeps the records in the organization's database. `user` keeps each record to the person who made it: only they read, change or delete it, a visitor has none, and the kernel's own jobs see all; organization administrators are held to it like anyone else. `see_all_roles = ["<role>"]` (bare names are this plugin's roles) lets holders read everyone's records, never change them. Records made before a model was `user` have no owner and only jobs see them. `platform` keeps the records once for every organization, in the platform's `shared` database: anyone the record rules let read them reads them, from any organization, and only the kernel's own calls (seeds, jobs) write them. A shared model may link only to this plugin's other shared models. Its tables follow the newest version installed anywhere, and an organization's added fields do not reach them.
`[[viewer]]` entries add document viewers (see [Document viewers](viewers.md)). `[[emoji_pack]]` entries add emoji and `[[gif_pack]]` entries add GIFs to every message box (see [Emoji packs](emoji.md), [GIF packs](gifs.md)).

A plugin becomes a tile on the Apps launcher by declaring `[app]`; see
[Organizations and the Apps launcher](../architecture/organizations.md).
Optional `[app] roles = ["hr_user"]` (and page `roles="…"`) hide the tile and
menus from members who do not hold one of those roles. `[[app.palette]]` entries add pages,
with optional keyboard shortcuts, to the search palette (Ctrl/⌘+K).
A page can name shell chrome with `layout="bare"` and a content wrapper with
`wrap="component_name"` on `<page>` (see [Pages](pages.md) and [Components](components.md)).
A plugin can also be a theme that decides the app's colours, layout and navigation; see
[Themes, layouts and navigation](../architecture/themes.md).

When an ancestor directory holds a `workspace.toml`, the plugin is also added to
its `[workspace.plugins]` table, like `cargo new` does for a Cargo workspace, and
`[plugin.meta] workspace` is set to the workspace name.

# Plugin

## Which Aether versions a plugin works with

A plugin can name the Aether versions it works with. It is optional: left out, any version loads it.

```toml
[plugin]
name = "crm"
version = "1.2.0"
aether = ">=0.5.1, <0.6"   # a version range: `>=`, `<=`, `<`, `^`, `~`, joined by commas
```

The kernel checks it whenever it reads the manifest (validating, loading, upgrading) and refuses a plugin outside the
range: "the plugin needs Aether >=0.5.1, <0.6, this is 0.5.0". Aether older than 0.5.1 ignores the key.

This is not `[plugin.api] version`, which records the kernel contract the plugin was written against and is not checked.

## `app_dir`

`app_dir` (`app_dir = "..."` in `aether.toml`, or `--app-dir`) is where Aether
keeps everything a plugin needs on disk:

```text
<app_dir>/
├── plugins/<name>/<stamp>/     one revision: only the files that changed, and files.json
├── views/<name>/<version>/     compiled page views (JSON)
├── logs/                       process log when `[logging] file = true` (see [logging.md](../architecture/logging.md))
├── uploads/plugins/<stamp>/    plugin/workspace zips uploaded from Desk Apps
└── conf/                       other per-plugin configuration
```

`aether --load-plugins <package-or-workspace>…` registers packages in the core catalog.
Each argument may be a package directory, a workspace directory (`workspace.toml`), or a
workspace name such as `base` (resolved as `./base` or `./plugins/base` relative to the
current directory and the config file). A workspace expands to every member under
`[workspace.plugins]`, loaded in `dependencies` order from each `plugin.toml`. With no
arguments (`aether -c aether.toml --load-plugins`), it uses top-level `plugin_paths` in the
config file (paths relative to that file; workspace names work the same way).
`aether --load-plugins --dry-run` runs the same checks for every package and prints every
error, without writing to the catalog or `app_dir`. Foreign links may resolve against other
packages in the same run (their on-disk model ids), so a dependency does not need to be
catalogued already for the check to pass.

While the server is running, Desk Apps (`/desk/apps`) can do the same catalog load without
the CLI: **Reload from disk** re-reads `plugin_paths` from `aether.toml`, and **Upload zip**
stages a package or workspace archive under `uploads/plugins/` then loads it. Neither
upgrades organizations; use **Install into org** (or `--install-plugin` / `--upgrade-plugin`)
for that.

Files are stored as **revisions**. Each file is compared by SHA-256 with the plugin's latest
revision; only the files that differ are written, into a new folder named after the date and
time (`plugins/<name>/20261003T210100Z/`). The folder's `files.json` lists every file of the
revision with its hash and the folder that holds its bytes, so nothing is ever copied twice.
Loading identical content again does nothing. Loading changed content under a version that is
already catalogued adds `<version>+<stamp>` (for example `0.1.0+20261003T210100Z`), so a rebuild
needs no manual version bump; the first load of a version keeps the version as written.
Compiled views are written under `views/` the first time a plugin is loaded.
Relative paths in `aether.toml` are resolved against the config file.

`aether --install-plugin <name[@version]> --org <org_db>` then enables a catalogued plugin for
one organization (without a version: the one loaded most recently). An organization keeps the
version it has until `aether --upgrade-plugin <name[@version]> --org <org_db>` (alias
`--upgrade`) moves it to the newest loaded one, or the one named, which is also how to go
back. `aether --upgrade all --org <org_db>` upgrades every installed plugin (dependencies
first). An upgrade needs the new version's dependencies installed and refuses page routes
another installed plugin serves.

`aether --uninstall-plugin <name...> --org <org_db>` removes a plugin from an organization but
keeps its tables and records (orphaned; installing it again picks them up). `--purge` drops them
too, after a confirmation and a backup. `--list-orphans` and `--purge-orphans <name>` handle data
left by plugins uninstalled earlier. A plugin another installed plugin needs cannot be removed on
its own.

## Documenting a plugin

A plugin can ship its own documentation. Put markdown files in a folder and add a `[docs]` table to
`plugin.toml`:

```toml
[docs]
dir = "docs"            # the folder with the .md files (default "docs")
visibility = "public"   # public | authenticated | org (default "authenticated")
```

Without the table the plugin has no docs, even if a `docs` folder exists. When the plugin is loaded
(`aether --load-plugins`) Aether reads the folder, checks it and stores the rendered pages with the plugin's
catalog entry, so the documentation travels with each version. They then appear on the
[documentation website](../architecture/running.md) under **Plugins**, in its search, in `/llms.txt`, and to LLM
tools through [the MCP server](../mcp.md).

**Pages.** `README.md` is the landing page; any other file is a page at its path (`guide/setup.md` is
`guide/setup`; `guide/README.md` is `guide`). A page may begin with a `---` block with `title`,
`description` and `order`; without a title the first heading is used. Link to another page with a relative
`.md` link (`[setup](guide/setup.md#install)`). Images must be `https://` addresses, because a plugin cannot
ship image files here. Raw HTML in the markdown is shown as text, never run. Limits: 100 files, 256 KB a
file, 1 MB in all.

**Who can read them.**

| `visibility` | Readers |
|---|---|
| `public` | Anyone who can reach the site. |
| `authenticated` | Any signed-in user. This is the default: publishing is a choice. |
| `org` | Members of an organization that has the plugin installed (super users see all). |

A page the reader may not see is a plain "not found", the same as a page that does not exist, and is left out
of the menu, search and `llms.txt`. When a newer version of the plugin has no `[docs]` table, the plugin is
no longer documented, whatever older versions had.

**Mistakes stop the load.** A link to a page that does not exist, an unsupported link scheme, a relative
image, a file that is too large, or two files with the same address make `aether --load-plugins` fail with
every problem listed, and nothing is stored. The MCP tool `validate_plugin` and `--dry-run` report them too.

**Preview while writing.** `aether --serve-docs --plugin-docs ./my_plugin` serves the docs of that folder at
once and reloads them every few seconds. Because that server has no sign-in it shows only `public` docs and
says in its log which plugins it is hiding; add `--docs-all` (only on `127.0.0.1`) to see them all.

## WASM Runtime

Register each immutable plugin version in the core `plugins` catalog with an
`artifact_path` relative to `app_dir`, an optional SHA-256 `artifact_hash`, and
matching `name` and `version` metadata. Store the package's `plugin.toml` beside
the WASM artifact. Plugins compile on first use, not at start-up; the artifact path and
manifest must resolve inside `app_dir`.

How plugins are compiled, cached and limited is described in
[plugin loading](../architecture/plugin_loading.md).

An organization invokes only the version pinned in its `installed_plugins`
record. The server creates a fresh Extism instance from the cached compiled
module for each call, keeping mutable WASM state isolated between organizations.
Calls use `POST /api/plugins/{plugin}/{function}` with a JSON body; the session
cookie selects the organization. Plugin exports receive the JSON body and return
JSON when possible (otherwise the response is returned as a string).

When a plugin function fails, the caller normally gets a generic `502` and the detail goes
to the server log. An error whose message starts with `aether:user-error:` is for the
caller instead: it is returned as `422` with the text after the marker (the SDK's
`Error::msg` does this).

Plugins can call the host import `aether::command` with one JSON string argument
and a JSON string result. The request shape is `{ "command": "events::emit",
"payload": { "event": "notice", "payload": { "message": "Saved" } } }`.
Host commands are capability-checked from the plugin manifest.

- `events::emit` sends a transient event to the organization's connected members over
  the notification stream. It is not stored.
- `notify::send` stores a notification and pushes it to whoever is connected; see
  [notifications](../architecture/notifications.md). Payload: `{ "title", "body"?, "link"?,
  "level"?, "payload"?, "expires_in_secs"?, "audience"? }`. The audience is `"members"`
  (the default), `"caller"` (whoever made this request, a visitor included),
  `{ "actors": ["users:…", "visitors:…"] }`, or `"everyone"`, which also needs the
  `notify::public` capability. Declare `notify::send` (and `notify::public`) in the
  manifest's capabilities.

