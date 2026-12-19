---
title: "Customization: theme edits, saved views, overlays and hooks"
description: "Every company wants \"one more field on the customer\" or \"this column first\". Today that means editing the plugin, which breaks on the next upgrade."
section: architecture
status: stable
order: 120
---
# Customization: theme edits, saved views, overlays and hooks

**Status: partly built.** Built: [theme edits](#theme-edits) (the API, the `ui.customize` permission and the editor on
Settings → Appearance, with controls for every group and a narrow and wide window preview), [saved views](#saved-views)
with per-person preferences on the server, and [overlays](#overlays) without schema change (the operations marked built
below, role targeting, versions, preview, export and import, and the editor on Settings → Customization), and
[hooks](#hooks) on save, with previews and the `hook::*` kernel commands. Still a proposal: the overlay operations
`add_option` and `add_field` and the upgrade pre-flight report. Choices are marked *Decide* in the last section.

Every company wants "one more field on the customer" or "this column first". Today that means editing the plugin, which
breaks on the next upgrade. This page lets an organization tailor what its people see without touching a plugin, and
lets each person keep their own views. It is possible cleanly here because every model and field has a stable id
([Models](models.md)), pages are data ([Pages](../plugin/pages.md)), and the kernel can already change another plugin's
page with a patch (`plugin_manager/page_patch.rs`).

Four layers, each its own table, API and lifecycle:

| Layer | Who edits it | What it changes | Built on |
|---|---|---|---|
| [Theme edits](#theme-edits) | organization admin | colours, type, shape, density, focus, motion of the active theme | the theme file and its checks ([Themes](themes.md)) |
| [Saved views](#saved-views) | every person | filters, grouping, sort and columns of a list, for themselves or shared | `ui_views` (replaces `search_favorites`) |
| [Overlays](#overlays) | organization admin | labels, hidden and reordered fields and columns, form sections, defaults, later added fields | page patches, the runtime model |
| [Hooks](#hooks) | organization admin, reviewed | a check or a computed value on save | the Rhai and Lua sandbox |

None of them runs code in the browser. Theme edits, saved views and overlays are data the kernel checks and the web app
draws with its own widgets; hooks run on the server in the plugin sandbox. No layer can widen access: [Rules](rules.md),
record rules and hidden fields decide what a person may read or do, and every layer is applied *after* them.

## What is never accepted

From any customization: JavaScript, Svelte or HTML, event attributes, module paths or component names, template strings,
expressions other than the small condition grammar below, SQL or filters outside the [query language](queries.md), URLs to
other sites, and stylesheets. Labels are drawn as text. A theme plugin's `theme.css` stays a plugin capability, installed and
reviewed like any plugin; the editors here never write CSS.

## Theme edits

An organization admin adjusts the **active theme** without forking its plugin. The edit is an override document over the
theme file's token groups:

```json
{ "theme": "sea_theme", "light": { "primary": "oklch(0.55 0.18 250)" }, "dark": { "primary": "oklch(0.70 0.15 250)" },
  "radius": "0.5rem", "density": "compact", "type": { "roles": { "metric": { "weight": 300 } } } }
```

- Allowed groups: the palettes, `radius`, the font stacks (a family the theme does not load falls back to the next one in
  the stack), `density`, `shape`, `type`, `elevation`, `motion`, `focus`, `apps`, `field` and `table`
  (`theme_overrides::GROUPS`). Not allowed: `css`, `icons`, `launcher`, layouts, nav, screens, error pages, assets. Those
  stay in theme plugins.
- The override is merged over the theme and checked with the same validators as a theme file (`themes.rs`,
  `theme_extras.rs`, merged in `theme_overrides.rs`). A value the theme check refuses is refused here, with its JSON path.
  At most 64 KB and 6 levels deep.
- One draft and one published override per organization and theme (`ui_theme_overrides`; the built-in default is stored
  under `_builtin`). Publishing is one transaction, makes a version in `ui_theme_override_versions` (author, action,
  reason), invalidates the theme cache and sends `plugins.changed`, so open pages read the theme again. Switching to
  another theme keeps each theme's override. The draft is checked again on publish, since the theme may have changed.
- `GET /api/ui/theme` returns the merged result, so the web app's `applyTheme` is unchanged. A preview call returns the
  draft merged the same way, for the editor only.
- If a theme upgrade makes an override invalid, the invalid keys are dropped from the merge, logged, and listed in the editor.

The editor (`ThemeEditor.svelte`) shows the light and dark palettes, previews the draft on the page itself, shows the
contrast of every `…-foreground` token on its surface against WCAG AA (4.5:1), has reset-to-theme for every value, a
reason for each publish, and the history with restore. Corners, type, shadows, motion, focus, fields, tables and the
per-app colours have their own controls (`ThemeTokenGroups.svelte`, `lib/theme/tokenGroups.ts`). **Window sizes** shows
the app in a narrow (390 px) and a wide (1280 px) frame drawn with the draft: each frame is the app opened with
`?theme_preview`, which takes its theme from the editor by `postMessage` (same origin and the parent window only,
`lib/theme/previewFrame.ts`) instead of the server. Choosing the theme is for super users only; adjusting it needs
`ui.customize`.

## Saved views

**Built.** A saved view is a list's search, order and columns, kept in the organization's database (`ui_views`,
`views_api.rs`) for one person or shared:

| Field | Meaning |
|---|---|
| `model` | the model the list shows; views are offered on every list of that model |
| `label` | the name, at most 120 characters |
| `filter`, `q`, `group_by` | the search, in the [query](queries.md) form the list sends its source (filter at most 16 KB, 10 groupings) |
| `order` | `field`, or `-field` for descending: the list's `order` |
| `columns` | ordered `[{ field, visible }]`, at most 200; null keeps the page's columns |
| `visibility` | `private` (default), `role:<role>` or `org` |
| `is_default` | applied when the list opens with no search in the address |

- A view stores the query, never results. The list runs it as the viewer, so a shared view shows each person only what
  they may see.
- Anyone may keep private views (at most 200 in an organization). Sharing with a role or the organization, and changing or
  deleting a shared view, needs `ui.customize`. The web app offers the person's own roles as audiences.
- Defaults: the person's own default wins, then one shared with a role they hold, then one shared with everyone, then the
  page's own. Making a view the default clears the other defaults for the same audience.
- Columns are names, checked as field names when saved and matched against the list when drawn: a column the list does not
  declare is ignored, a declared column the view does not mention is shown at the end (so a column a plugin adds later
  appears), and a view never hides every column.
- Saved searches made before views (core `search_favorites`, which had no organization) are copied into an organization
  the first time the person lists views for that model there. `/api/ui/search/favorites` answers on the new store.

Without a saved view, a list has a **Columns** menu (show, hide, reorder); the choice is the person's own for the model,
kept with their preferences (`list.columns:<model>`).

**Per-person preferences** (built) live on the server in the organization's `user_ui_prefs` (user, key, value; at most 200
keys of 16 KB each), behind `/api/ui/me/prefs`. The web app keeps a copy in the browser for the first paint and writes
changes back, so the folded sidebar, pinned pages, workspace tabs and list columns follow the person to another device.
Pane widths stay in the browser. These are separate from the organization's interface settings (`/api/ui/prefs`).

## Overlays

**Built** for the operations marked so below. An organization stores changes to a plugin's pages in `ui_overlays`, as
**operations** addressed by page route and stable ids. The editor sends operations, never patches or markup: the kernel
checks each one against the page (as the plugins build it, patches and tabs included) and the page's model
(`plugin_manager/overlays.rs`), and applies them to the served page right after the plugin patches, before the model
hints, so a column an overlay adds is typed like any other.

```json
{ "page": "/crm/deals", "model": "mdl_4fs4ygtivr", "roles": ["sales.manager"], "ops": [
  { "list_columns": [ { "field": "title" }, { "field": "fld_9qk2mzt1aa", "label": "Region" }, { "field": "status" } ] },
  { "list_sort": { "field": "expected_close", "direction": "asc" } },
  { "set_label": { "field": "fld_5v6ldprbyc", "label": "Stage" } },
  { "hide": { "field": "fld_prefhbkkqr" } },
  { "form_sections": [ { "label": "Deal", "fields": ["title", "customer", "stage"] },
                       { "label": "Forecast", "fields": ["amount", "expected_close"] } ] }
]}
```

### Operations

| Op | Does | Checked | |
|---|---|---|---|
| `list_columns` | order, show, hide and relabel list columns; a column the overlay leaves out stays, at the end | each field is on the page's model; at least one column stays | built |
| `list_sort` | the list's default order (`default_order`) | a sortable field, `asc` or `desc` | built |
| `set_label` | a field's label on every field, column, filter and status bar of the page | plain text, at most 80 characters, the field is on the page | built |
| `hide`, `show` | take a field off forms and lists, or put back one an earlier overlay hid | a form field that is required and has no default cannot be hidden | built |
| `form_sections` | group and order form fields in sections, where the form's first group was; emptied groups go | a field is in one section only | built |
| `add_filter` | a facet in the list's Filters menu (`field`, `label`, `options`) | a select, yes/no, link, date or text field; options as `<filter options>` | built |
| `list_group` | the list's default grouping | a groupable field | built |
| `set_default` | a field's default on create | value of the field's type, or a literal option | built |
| `add_option` | an option on a `select` field (`x_` key) | | proposal |
| `add_field` | a new field, name `x_…` | see below | proposal |

What an overlay may **not** do: remove or retype a plugin field, change a field's rules, loosen a rule or remove a `check`,
add a capability, change the workflow's states, add a widget or view type the page does not have, or touch another
organization. `hide` is a presentation change only.

### Targeting and resolution

An overlay names the page it changes and, optionally, `roles`. For a page, the kernel applies, in this order:

1. the plugin's page,
2. other plugins' patches and tabs (as today, in `sort` then plugin-name order),
3. the organization's published overlay without `roles`,
4. published overlays whose `roles` the person holds, in the order the admin sets.

Then the person's own saved view applies to a list. Later steps win where they touch the same thing. Hiding is settled across all of them before anything is removed, so a role overlay can `show` what the organization's
overlay hid. The published overlays of a page are cached per organization and page route (`overlay_store.rs`, five
minutes), and a publish, revert, archive, role change or import drops that entry and tells open pages to reload.

Conditions inside an overlay are limited to role membership and the page's route values (`{ "role": "…" }`,
`{ "route": "id", "present": true }`), at most 4 per op.

### Added fields (later)

`add_field` adds a field to the organization's copy of a model: name `x_…` (reserved for organizations, so it never clashes
with a later plugin field), a label, and a type from the plain types (text, number, date, datetime, bool, `select`, a
link to a model the plugin can already read). The kernel merges it when it builds the runtime model
(`data_model/runtime.rs`, `apply.rs::plan`): the field becomes a column named by its own `fld_` id in that organization's
table. Removing an added field archives the column; its data is kept until the admin purges it. Record rules of the model
apply to added fields as to plugin fields.

Overlays are kept on a page's **declared** route (`/crm/deals/{id}`, not `/crm/deals/7`), so one overlay serves every
record.

### Lifecycle

- **Draft and publish** (built). Each overlay has one draft and a published version. Saving a draft and publishing both
  check the whole document; publish is one transaction that makes a version in `ui_overlay_versions` (author, action,
  reason, the document and its roles), drops the cached overlays and is logged with the request id. Revert publishes an
  earlier version as a new one; version 0 is "no changes". Archive stops applying an overlay and keeps its history;
  reverting an archived overlay brings it back.
- **Preview** (built). The editor gets the page with the page's other published overlays and the draft applied, as
  someone holding one chosen role (or none), without publishing; it also lists the ops that were skipped.
- **Upgrade** (partly built). Because operations name ids and routes, a plugin upgrade that renames or reorders fields
  keeps them working. After an upgrade, an op that no longer applies is skipped and logged; the rest of the overlay
  still applies, and publishing again reports it with its path. The page is never broken by an overlay. Listing affected
  overlays in the upgrade [pre-flight](../roadmap/verification.md#3-upgrade-pre-flight) is a proposal.
- **Export and import** (built). An organization's active overlays export as one JSON file (`kind: "aether.overlays"`,
  ids, not names) and import into another organization with the same plugins. Every overlay is checked as on publish
  and nothing is written unless all pass; an imported overlay with the same page and name as an active one becomes a new
  version of it.

### Metadata for the editor

The editor (Settings → Customization, `OverlayEditor.svelte`) is built from `GET /api/ui/customize/pages/{route}`: the
page's model, its fields (id, name, label, type, required, read-only, has default, sortable, groupable), the columns and
form fields the page has, the operations it supports, the organization's roles and the page's overlays. The kernel
answers from the model of the page's own plugin and the page after plugin patches. The browser's choices are checked
again on save: a field id is accepted because the model has it, not because the editor showed it. The editor writes
fields by id; ops it does not draw (with `when` conditions, from an import or the API) are kept as they are.

## Hooks

**Built**, except the `hook.*` settings (the limits below are fixed for now). For logic the declarative layers do not cover, an organization may attach a **hook**: a
short Rhai or Lua script (the sandboxed languages the kernel already hosts, `plugin_manager/script/`) bound to a model and
an event. The script has a function named after its event (`kernel/host/hooks.rs`):

```rhai
// before_save on quote
fn before_save(input) {
    if input.record.discount > 30 && !("sales.manager" in input.actor.roles) {
        fail("Discounts above 30% need a manager");
    }
    #{ total: input.record.price * input.record.quantity }   // more values to save
}
```

- `input` is `{ event, model, id, is_new, record, changes, actor: { id, kind, roles } }`. `record` is the record as it
  will be saved (its current values with the changes on top), `changes` what this save sets.
- **`before_save`** runs on every create and update, by any path (a plugin's `db::create` or `db::update`, the record API,
  `db::transaction`, an import, a restore), before the write is checked. `fail("…")` refuses the save with that message
  for the person. A returned map sets more fields; they go through the same field rules, checks and workflow as the
  person's own values. Hooks of a model run in the order the admin set, each seeing what the ones before it set.
- **`after_save`** runs once the write is kept: after a single write, or after the whole `db::transaction` (or nested
  write) for each record it created or updated, in write order. It cannot undo the write, and what it returns is ignored.
- **Previews.** `POST /api/ui/customize/hooks/preview` (and `hook::preview`) runs a script once on a sample record, with
  roles to pretend the saving person holds, and answers `ok` with what it returned, `refused` with its message, or
  `error`. It has no capabilities and no models, so it reads nothing and saves nothing; Settings → Save hooks offers it
  as "Try it".
- They run in the same sandbox as script plugins (no files, no network, the operation and time limits of a script call)
  and **as the saving person**, never with extra rights: a hook reads its own model only, through the person's record and
  field rules, never writes records (so hooks never trigger each other) and has only the capabilities an administrator
  approved for it that the writer also has. Approvable: `db::query`, `notify::send`, `events::emit`, `report::query`.
- A hook is checked when it is saved and again when it is enabled: language, event, that it compiles and has the event's
  function, and its capabilities. Unknown field names are not checked yet.
- Every saved change is a version in `hook_versions` (with enable, disable and automatic disable); every run is logged in
  `hook_runs` (outcome `ok`, `refused` or `error`, message, time). A hook that errors (rather than calls `fail`) refuses
  the save it guards, and after 5 errors in a row the kernel disables it and says why. A new hook starts disabled.

## Who may do what

A new kernel permission, `ui.customize` ("Customize the interface"), held by `org_admin` by definition and grantable to a
custom role like the others (`roles.rs`, `permission::CATALOG`). It covers theme edits, shared saved views and overlays.
Hooks need `ui.customize` and `hook.manage` ("Manage save hooks"), which `org_admin` also holds. Activating a theme stays as it is.

Every customization API checks the organization of the session, `ui.customize` where needed, and the CSRF token, and writes
an audit entry on publish, revert and import.

## API and commands

HTTP, for the web app:

| Route | Permission | Does |
|---|---|---|
| `GET /api/ui/customize/theme` | `ui.customize` | the theme's tokens, the draft, the published edit and the last 50 versions (built) |
| `PUT/DELETE /api/ui/customize/theme/draft`, `POST …/publish`, `POST …/revert { version }` | `ui.customize` | theme edit; version 0 is the theme unedited (built) |
| `POST /api/ui/customize/theme/preview` | `ui.customize` | the theme as `GET /api/ui/theme` would answer it with the given document (built) |
| `GET /api/ui/views?model=`, `POST /api/ui/views`, `PUT/DELETE /api/ui/views/{id}` | signed in; sharing needs `ui.customize` | saved views; the list answers `{ views, default }` (built; `/api/ui/search/favorites` is kept as an alias) |
| `GET /api/ui/me/prefs`, `PUT /api/ui/me/prefs/{key}` | signed in | per-person choices; `null` removes one (built) |
| `GET /api/ui/customize/pages` | `ui.customize` | the pages that show a model, with their overlay counts (built) |
| `GET /api/ui/customize/pages/{route}` | `ui.customize` | editor metadata (built) |
| `POST /api/ui/customize/overlays { page, label, roles? }` | `ui.customize` | a new overlay with an empty draft (built) |
| `GET/PUT /api/ui/customize/overlays/{id}`, `DELETE …/draft`, `POST …/preview`, `…/publish`, `…/revert`, `…/archive` | `ui.customize` | overlays (built) |
| `GET /api/ui/customize/export`, `POST /api/ui/customize/import` | `ui.customize` | move overlays between organizations (built) |
| `GET/POST /api/ui/customize/hooks`, `POST …/hooks/preview`, `GET/PUT …/hooks/{id}`, `POST …/enable`, `…/disable` | `ui.customize` and `hook.manage` | hooks, previews, their versions and runs (built) |

Errors are `{ "errors": [{ "path": "/ops/2/field", "message": "…" }] }` so the editor can point at the setting.

Kernel commands, for plugins (a migration tool, a setup wizard):

| Command | Capability | Does |
|---|---|---|
| `overlay::get { page }` | `overlay::read` | the organization's published overlays for a page (built) |
| `overlay::apply { overlay, document?, reason }` | `overlay::manage` | check, version, publish the document or the draft (built); a person the call acts for needs `ui.customize` |
| `overlay::revert { overlay, version }` | `overlay::manage` | publish an earlier version (built) |
| `hook::list {}`, `hook::get { id }`, `hook::preview { event, language, source, record, … }` | `hook::read` | the hooks; one with its versions and runs; try a script (built) |
| `hook::save { … }`, `hook::enable { id }`, `hook::disable { id }` | `hook::manage` | make a hook (no `id`) or save a new version; switch it on or off (built) |

A `hook::*` call acting for a person needs them to hold `ui.customize` and `hook.manage`; a system call (a job, the
command line) needs only the capability.

## Settings and tables

Settings: `customize.enabled`, `customize.max_overlays_per_page` (20, fixed for now: `overlays_api::MAX_PER_PAGE`),
`customize.max_ops` (100 per overlay, fixed for now: `overlays::MAX_OPS`),
`views.max_per_user` (200, fixed for now: `views_api::MAX_PER_USER`), `hook.enabled`, `hook.max_per_model`, `hook.fuel`, `hook.error_limit`.

Limits on every document: 64 KB, nesting depth 6, 200 items in any list, 80 characters for a label, 200 for any other text.

Tables (organization database unless noted):

| Table | Holds |
|---|---|
| `ui_theme_overrides` (built) | theme, draft, published, version, who and when |
| `ui_theme_override_versions` (built) | every published document with its action, author and reason |
| `ui_views` (built) | the saved view fields above, the owner, and `legacy_id` for a copied search |
| `user_ui_prefs` (built) | user, key, value, date |
| `search_favorites` (core) | saved searches from before views; read once per person, organization and model |
| `ui_overlays` (built) | page, model, name, roles, order, state (`active`/`archived`), version, schema version, draft, published document, who and when |
| `ui_overlay_versions` (built) | every publish, revert, import and archive with its document, roles, author and reason |
| `hooks`, `hook_versions`, `hook_runs` (built) | as above |

Each document carries `schema_version` (1 today). A newer kernel reads older versions; an older kernel refuses newer ones.

## Not in scope

Client-side scripts in the browser, custom stylesheets from the editor, replacing a plugin's page wholesale (copy the plugin
instead), new widget or view types from an organization (a plugin ships those), overlays that change another
organization, a marketplace of overlays (the store handles plugins).

## Build order

1. **Theme edits** (built): overrides, preview, publish, editor. No change to the page path.
2. **Saved views** (built): columns, order, sharing and defaults in `ui_views`; the column chooser on lists; `user_ui_prefs`.
3. **Overlays without schema change** (built, except the pre-flight report): labels, hide/show,
   list columns, sort, form sections, filters; role targeting, versions, preview. An end-to-end check lives in
   `tests/e2e/customization/`.
4. **Added fields**: `add_field`, `add_option` and `plan` integration.
5. **Hooks** (built): `before_save`, `after_save`, computed values, previews, versions and logs.
6. Export and import (built).

## Decide

| # | Question | Proposal |
|---|---|---|
| 1 | Address overlay targets by name or id | **Id** for fields and models, the route for pages, so upgrades never break them. |
| 2 | Can a customization widen access? | **Never.** |
| 3 | Added field names | **`x_` prefix**, reserved for organizations. |
| 4 | Whose rights does a hook run with? | **The saving user's.** |
| 5 | Hook language | **Rhai and Lua**, already sandboxed. |
| 6 | One "profile" bundling theme, overlays and views, or separate layers? | **Separate layers.** They change at different rates and are cached differently; an export bundles them when needed. |
| 7 | Target roles, groups, or both? | **Roles.** Groups are not a kernel concept. |
| 8 | Who customizes? | **`ui.customize`** for organization-wide changes; every person for private views. |
| 9 | Where do per-person choices live? | **On the server** (`user_ui_prefs`), except pane widths. |
| 10 | Can the editor write CSS? | **No.** CSS stays in reviewed theme plugins. |
