---
title: "Manuals and glossary"
description: "Plugins and the kernel ship end-user manuals and glossary terms tied to pages. A manual icon in every top bar opens the manuals of the current page, a built-in /manuals page lists them all, and a person only ever sees what belongs to pages they may open."
section: architecture
status: stable
order: 435
---
# Manuals and glossary

**Status: built.** How a plugin author writes manuals is in [Manuals and glossary](../plugin/manuals.md) in the
plugin guide. Calls made for the builder are marked *(call)*.

## Why

A person on a page has no way to ask "how does this work?" inside the app. Plugin `[docs]` do not answer this:
they are developer documentation for the docs site, `llms.txt` and the MCP server, with their own `public /
authenticated / org` visibility. **Manuals are a different thing**: written for the end user, attached to pages,
shown inside the app, and gated by page access. The two never share a folder, a table or an endpoint. They share
only the markdown renderer and sanitizer in `aether_docs`.

## Goals

1. Any plugin can ship manuals and glossary terms. The kernel loads, checks and renders them at plugin load.
2. A plugin may attach manuals to **its own pages, another plugin's pages, or kernel screens** (`/users`,
   `/desk/settings`, ...). This is how a plugin "injects" its manuals into a page it does not own.
3. The kernel ships manuals for its own screens in the same format.
4. **Every page in the signed-in app shows a manual icon in the top bar.** No theme or layout can remove or hide it.
5. Clicking the icon opens a side panel with the manuals for the current page.
6. A built-in SvelteKit page, `/manuals`, lists every manual the person may read, grouped by app, with search, and a
   **Glossary** tab at `/manuals/glossary`.
7. **A person sees a manual only if they may open at least one page it is attached to.** The panel shows the
   current page's manuals only if the person may open that page. The server decides; the browser never filters.

## Non-goals

- Editing manuals in the app (stored as records, written by admins). Possible later; this design must not block it.
- Guided tours (see [Guided tours](guided_tours.md)). Manuals are reading material, not overlays on the page.
- Manuals on signed-out screens (`(authentication)` routes: login, sign-up). The icon is for the signed-in app
  `(app)` *(call)*.
- Public docs-site or MCP exposure of manuals.

## Anti-goals (a failure even if it "works")

- A manual or glossary term reveals that a feature exists to someone who cannot open its page.
- A theme ships without the manual icon, or hides it, and nobody notices.
- Unsafe HTML or script from a plugin's markdown reaches the browser.
- The access rule for manuals drifts from the access rule for pages (two copies of "who may open this").

## Approaches considered

| | Approach | Verdict |
|---|---|---|
| **A** | A separate `manuals/` folder per plugin, markdown with frontmatter naming pages, plus `manuals/glossary.toml`; checked and rendered at load, stored on the plugin's catalog row like `docs`. Kernel manuals in the same format, compiled into the binary. | **Chosen.** Keeps developer docs and user manuals apart; reuses the renderer; versioned with the plugin. |
| B | Reuse `[docs]` and tag some pages as manuals. | Rejected: docs are not manuals. Docs go to the public docs site, `llms.txt` and MCP, and their visibility model is not page access. |
| C | Manuals as database records, editable in the app. | Deferred: loses versioning with the plugin, and editing was not asked for. A can grow it later. |

## What a plugin ships

```text
my_plugin/
  plugin.toml
  pages/...
  assets/screens/contacts-list.png
  manuals/
    contacts.md              # default locale
    importing/README.md      # slug "importing"
    importing/csv.md         # slug "importing/csv"
    glossary.toml
    fr/contacts.md           # French version of contacts.md
    fr/glossary.toml         # French terms, matched by id
```

- **No `plugin.toml` table.** A `manuals/` folder means the plugin has manuals, the same as `pages/` *(call)*.
- **Slugs** follow the `[docs]` rules: the path without `.md`; `README.md` is its folder's slug; a top-level
  `README.md` is `index`.
- **Locale folders.** A top-level folder whose name matches `^[a-z]{2,3}(-[A-Z]{2})?$` is a locale folder. Its
  files override the default-locale file at the same relative path. A locale file whose path has no default file is
  a load error. Any other folder is an ordinary manual folder.

### A manual file

```markdown
---
title: Working with contacts
summary: Create, find and merge contacts.
pages: /contacts, /contacts/{id}, /users
order: 10
---
# Working with contacts

Click **New** to create a contact. See [importing from CSV](importing/csv.md).

![The contacts list](../assets/screens/contacts-list.png)
```

| Key | Meaning |
|---|---|
| `title` | Shown in lists and as the heading. Default: the first `#` heading, else the file name. |
| `summary` | One line under the title in lists. Optional. |
| `pages` | Comma-separated route patterns, same syntax as `<page route>` (`{name}` allowed). May name this plugin's routes, another plugin's routes, or kernel screen routes (see [Kernel screens](#kernel-screens)). Optional: a manual without `pages` is a **general manual** (see [Who sees what](#who-sees-what)). |
| `order` | Sort key inside the plugin. Default: `index` is 0, others 1000 + position. |

- **`pages` comes from the default-locale file only.** A translation cannot change where a manual shows. A
  `pages` key in a locale file is a load error.
- **Links** to other manuals of the same plugin are relative `.md` links, checked at load like `[docs]` links,
  and rendered as `manual:<plugin>/<slug>#anchor`. The web app rewrites them to `/manuals/<plugin>/<slug>#anchor`.
  Links to other plugins' manuals are not supported in v1 *(call)*.
- **Images** may only point into the plugin's own `assets/` folder (`../assets/...` from the manuals root, at any
  depth that stays inside the package). They are rewritten to `/api/ui/plugins/<plugin>/assets/<path>`, which
  `plugin_assets.rs` already serves to logged-in users. Any other image source is a load error. This differs from
  `[docs]`, which forbids relative images *(call)*.
- External `https:` links are allowed and open in a new tab with `rel="noopener noreferrer"`.

### `glossary.toml`

```toml
[[term]]
id = "lead"                       # stable, [a-z0-9_]+, unique in this plugin; matches translations
term = "Lead"
aliases = ["Prospect"]
definition = "A person or company that **might** buy, before any [opportunity](#opportunity) exists."
pages = ["/crm/leads", "/crm/leads/{id}"]   # optional; same meaning as in a manual
see = ["opportunity"]             # ids of related terms in this plugin
manual = "leads"                  # optional slug of a manual of this plugin to "Read more"
```

- `definition` is markdown, inline only (bold, italic, code, links). It is rendered and sanitized with the manual
  renderer. At most 1000 characters.
- `#<id>` links in a definition point to another term of the same plugin.
- A translation file (`fr/glossary.toml`) holds `id`, `term`, `aliases` and `definition` only. Unknown ids are a load
  error. Missing ids fall back to the default locale.
- Two plugins may define the same word. Both entries are shown, each labelled with its app *(call)*.

### Limits

Same as `[docs]` (`aether_docs::plugin_docs::{MAX_FILES, MAX_FILE_BYTES, MAX_TOTAL_BYTES}`), counted over all
locales together, plus at most 500 glossary terms per plugin. Raw HTML in markdown is shown as text, as in docs.

## Kernel screens

The kernel's own screens get manuals, and plugins may attach manuals to them.

**Kernel manuals** live in `facets/core/manuals/`, in exactly the plugin format above (including `glossary.toml` and
locale folders). They are compiled in with `include_dir` (already a dependency in the workspace) and built once at
startup with the same builder. They appear under the plugin name `kernel`, with the label "Aether" *(call)*. A unit
test builds them, so a broken kernel manual fails `cargo test`, not the server.

**Who may open a kernel screen** is today decided only in the browser, by the `allowed` table in
`web/src/routes/(app)/(system)/+layout.svelte`. Manuals need the same answer on the server. Add
`facets/core/src/system_screens.rs`:

```rust
pub enum Gate { Member, ManageUsers, ManageRoles, OrgDeveloper, ManageOrg, Developer }

/// Keep in step with `allowed` in web/src/routes/(app)/(system)/+layout.svelte.
pub const SCREENS: &[(&str /* route prefix */, Gate)] = &[
    ("/apps", Gate::Member), ("/assistant", Gate::Member), ("/profile", Gate::Member),
    ("/manuals", Gate::Member),
    ("/users", Gate::ManageUsers), ("/roles", Gate::ManageRoles),
    ("/schedules", Gate::OrgDeveloper), ("/desk/settings", Gate::ManageOrg),
    ("/desk", Gate::Developer), ("/organizations", Gate::Developer), ("/bridges", Gate::Developer),
    ("/settings", Gate::Developer), ("/studio", Gate::Developer),
];
pub fn screen_for(path: &str) -> Option<Gate>   // longest matching prefix, on segment boundaries
```

The flags come from the same computation `facets/authentication/src/api/me.rs` uses for `can_manage_users`,
`can_manage_roles`, `can_manage_org` and `is_org_developer`. Extract that computation into a function both `me.rs`
and the manuals code call; do not copy it. Add `/manuals` to the browser table too (every member). Making the
browser read the server table is out of scope *(call)*. The "keep in step" comment on both sides follows the
existing `blockRegistry` / `BLOCK_TYPES` precedent.

## Who sees what

All checks are on the server. One access check, used by pages and manuals alike:

**Refactor first.** The tail of `resolve_with` in `facets/core/src/pages_api.rs` (public page, logged-in member,
roles via `crate::roles::allows_in_plugin`, developer bypass) becomes a reusable check:

```rust
/// Everything needed to answer "may this caller open this page?", fetched once per request.
pub struct PageAccess { /* actor, is_developer, user_roles, org_roles, gate flags */ }
impl PageAccess {
    pub async fn for_identity(state: &AppState, identity: &Identity) -> Result<Self, Refusal>;
    pub fn may_open(&self, page: &PageRow) -> bool;        // plugin pages
    pub fn may_open_screen(&self, gate: Gate) -> bool;     // kernel screens
}
```

`resolve_with` keeps its refusals, logging and visitor creation, and calls `may_open` for the yes/no. Existing page
tests must pass unchanged. The same code exists in `aether_enterprise` (identical today) and gets the same refactor.

**Rules.** The org's enabled plugins come from `installed::list_cached` filtered by `is_enabled`. The kernel
counts as always enabled.

| Item | Shown when |
|---|---|
| A manual with `pages`, in the **page panel** for path `P` | The manual's plugin is enabled, one of its `pages` patterns matches `P` (`RoutePattern::matches`), **and** the caller may open `P`. "May open `P`" means: for a kernel screen, `screen_for(P)` and `may_open_screen`; otherwise find the page that answers `P` with the same lookup `resolve_with` uses (installed exact match first, then patterns, via `pick_page`), then `may_open(row)`. That is the exact check the page itself uses, without `resolve`'s side effects (visitor creation). Kernel screens are checked first: `screen_for(P)` wins over plugin routes. |
| A manual with `pages`, in the **library**, search, or fetched by slug | Its plugin is enabled and, for **at least one** of its `pages` entries, the caller may open the page declared with that route. Match the entry against declared page routes of enabled plugins by `RoutePattern::canonical`, then `may_open(row)`. For kernel screen routes, use the gate. An entry no installed page answers grants nothing. |
| A general manual (no `pages`) | Its plugin is enabled and the caller is a signed-in member. It appears in the library and search, never in a page panel *(call)*. |
| A glossary term | The same rules as a manual, using its own `pages`. |

- A manual or term the caller may not see is answered **404, not 403**, so its existence is not revealed.
- Anonymous visitors (public pages) get no manuals in v1. The endpoints require a signed-in member *(call)*.
- An administrator impersonating a person sees what that person sees. This falls out of using `Identity`.

## Storage and loading

- **Collect** in the plugin loader next to `docs` (`facets/kernel/src/plugin_manager/docs.rs` is the model). Add
  `plugin_manager/manuals.rs` that walks `manuals/` with the same rules: stay inside the package even through
  symbolic links, skip hidden entries, check sizes before reading, report every problem rather than the first.
- **Build** in `facets/docs/src/manuals.rs` (new, beside `plugin_docs.rs`): `build(plugin, version, files,
  glossary_files) -> Result<PluginManuals, Vec<String>>`. Reuse `render` and `sanitize`. Extend the frontmatter
  parser to read `summary` and `pages`, as a separate function or a shared one with a flag. Docs must keep
  ignoring `pages`.

  ```rust
  pub struct PluginManuals {
      pub plugin: String, pub version: String,
      pub manuals: Vec<Manual>,            // default locale, sorted by order
      pub glossary: Vec<Term>,             // default locale
      pub locales: BTreeMap<String, LocaleOverride>, // per-locale manuals and terms, by slug / id
  }
  pub struct Manual { slug, title, summary, pages: Vec<String>, order, html, headings, chunks }
  pub struct Term { id, term, aliases, definition_html, pages, see, manual }
  ```
- **Validate `pages`**: each entry must parse with `RoutePattern::parse`. An entry naming this plugin's own route
  shape that no page of the plugin declares is a load **error**. Other plugins' routes and kernel routes cannot
  be checked at load, so they are **warnings** in the load log and in `--dry-run` / `validate_plugin` *(call)*.
- **Store** on the plugin's catalog row as `manuals` (`option<object>`), exactly like `docs`. New migration
  `migrations/core/NNN_plugin_manuals.surql` beside `046_plugin_docs.surql`. Set it in
  `catalog/load.rs` where `docs:` is set. A version without `manuals/` stores `NONE`.
- **Read** through the warm cache like pages: `surface::manuals_cached(cache, core, name, version)` using
  `cache.warm_plugin_decoded::<PluginManuals>(name, version, "manuals")`. Kernel manuals sit in a `OnceLock`.
- **Mistakes stop the load**, with every problem listed, the same as docs. `aether --load-plugins --dry-run`
  and the `validate_plugin` MCP tool report them because they run the same loader.
- Upgrade replaces the manuals with the new version's. Nothing per organization or per person is stored, so
  uninstall has nothing to clean.

## API

All routes under `/api/ui/manuals`, signed-in members only, in a new `facets/core/src/manuals_api.rs` mounted like
`pages_api::routes()`. The locale comes from `pages_api::locale_chain`. Each item resolves to the first locale in
the chain that has it, else the default.

| Route | Answer |
|---|---|
| `GET /api/ui/manuals/for?route=<path>` | Page panel: `{ manuals: [{ plugin, app, slug, title, summary }], terms: [{ plugin, app, id, term, definition_html }] }` for that path, per the rules. An empty list is a normal answer. |
| `GET /api/ui/manuals` | Library: `{ apps: [{ plugin, app, manuals: [{ slug, title, summary, pages }] }] }`. The kernel comes first, then apps by label. |
| `GET /api/ui/manuals/{plugin}/{*slug}` | One manual: `{ plugin, app, version, slug, title, html, headings }`. 404 if absent or not visible. |
| `GET /api/ui/manuals/glossary?route=<path>` | Visible terms, sorted by `term`. With `route`, only terms tied to that path plus general terms. |
| `GET /api/ui/manuals/search?q=<text>` | `{ hits: [{ kind: "manual"\|"term", plugin, slug\|id, title, snippet, anchor }] }` over visible items only. Reuse `aether_docs::search` over `chunks` if its API fits; otherwise a plain case-insensitive match over chunk text and terms. At most 50 hits. |

`app` is the plugin's label from the launcher catalog (`apps_api`), or "Aether" for the kernel. `route` is limited
to `MAX_ROUTE_BYTES` like pages. All lists are computed per request from the cached per-version data and one
`PageAccess`. Do not call `resolve` once per manual; build a route → page-row index once per request.

## Web app

### The manual block (top bar)

- New block type **`manual`**. Add it to `BLOCK_TYPES` in `facets/kernel/src/plugin_manager/layout_blocks.rs`
  and to `blockRegistry` in `web/src/lib/components/layout/composed/registry.ts`, with **no `isEmpty`**, so it
  always draws. The layout validator **rejects** `when`, `roles` and `hide_below` on a `manual` block, so a theme
  cannot make it conditional.
- Add `{ type: 'manual' }` before `user-menu` in every layout in `composed/builtins.ts`.
- **Guaranteed placement.** `ComposedLayout.svelte` runs `ensureManual(def)` before rendering. If no region has a
  `manual` block, it appends one to the first region present among `topbar`, `subbar`, `banner` and `sidebar`. This
  covers old stored theme layouts without a reload or migration.
- `custom/customNavbar.svelte` renders `<ManualButton />` before `<UserMenu />`.
- `ManualButton.svelte` (in `web/src/lib/manuals/`): an icon button (book icon from the existing icon set),
  `aria-label` "Manual for this page", `data-part="shell.manual"`. It opens the panel. Keyboard shortcut `?`
  outside text inputs, registered the way `ScreenSearchPalette` registers its shortcuts *(call)*.

### Nothing can hide it

1. **Theme CSS.** `theme_css.rs` rejects any stylesheet whose selectors mention `manual` (case-insensitive), so a
   theme cannot target the button or the panel by name. The error message says why.
2. **Runtime check.** Each mounted `ManualButton` registers in a small store (`manualHost.svelte.ts`). After
   mount, on resize, and on theme change, it calls `element.checkVisibility({ checkOpacity: true,
   checkVisibilityCSS: true })`, and also checks the element has a non-zero size and is inside the viewport. If no
   registered button passes, **`ManualFab`** shows: a fixed round button at the top-right of the viewport, with the
   same action. `ManualFab` is mounted once in `web/src/routes/(app)/+layout.svelte`, outside every layout.
3. **Bare layout.** `bare` has no chrome, so no button registers and `ManualFab` shows automatically. Nothing to
   add to `bareLayout.svelte`.

The remaining limit: a theme that hides `body` content wholesale also hides the floating button. That theme is
broken for everything, so this is accepted.

### The page panel

`ManualPanel.svelte` uses the stock `sheet` component (`$lib/components/ui/sheet`), opening on the right.

```text
┌──────────────────────────────┐
│ Manual · Contacts         ✕ │
│ ─────────────────────────── │
│ ▸ Working with contacts      │  ← manuals for this page, grouped by app
│ ▸ Importing from CSV         │
│   CRM Extras                 │
│ ▸ Lead scoring               │
│ ─────────────────────────── │
│ Terms on this page           │
│   Lead — A person or company │
│ ─────────────────────────── │
│ Open all manuals ↗           │  → /manuals
└──────────────────────────────┘
```

- It fetches `/api/ui/manuals/for?route=<current path>` when opened. It refetches on navigation only while open.
- Clicking a manual shows it **inside the panel** (back arrow returns to the list). A link "Open full page" goes to
  `/manuals/<plugin>/<slug>`.
- Empty state: "There is no manual for this page yet." plus the link to `/manuals`. The icon still shows.
- The rendered `html` is trusted only because the server sanitized it. Insert it with `{@html}` in one component
  (`ManualBody.svelte`) that also rewrites `manual:` links to SvelteKit links. Nowhere else.

### The `/manuals` page

A new system route `web/src/routes/(app)/(system)/manuals/`, open to every member:

| Route | Shows |
|---|---|
| `/manuals` | Search box, then the library grouped by app (kernel first). |
| `/manuals/glossary` | All visible terms A–Z with a letter index, filter box, app label on each, "Read more" to its manual, `see` links. |
| `/manuals/[plugin]/[...slug]` | One manual: title, app, table of contents from `headings`, body via `ManualBody`, and "Applies to" links to its pages. |

A documentation-site layout: a left sidebar lists Manuals, Glossary and every app's manuals (the current one
highlighted); a manual page has an "On this page" rail that follows the reader, and Previous / Next links in library
order. Top-level numbered lists render as steps. All UI strings are paraglide messages in
`web/messages/`. The Apps launcher and user menu get a "Manuals" entry *(call)*.

## Accessibility

The button is a real `<button>` with a label. The panel is a focus-trapped dialog (the stock sheet already does
this) and Escape closes it. Glossary letters are links. Manual headings keep the ids the renderer gives them.

## Build order

Each step is mirrored in `aether_enterprise` in the same change, per the workspace rule. Run the same checks in both
repos.

| Step | Deliverable | Tests |
|---|---|---|
| 1 | `aether_docs::manuals::build` + frontmatter `summary` / `pages` + `glossary.toml` parsing + locale folders + image rewrite + limits | Unit tests: good package; each load error (bad link, locale file without default, `pages` in locale file, foreign image, unknown term id, over limits); sanitizer strips script |
| 2 | Loader `plugin_manager/manuals.rs`, catalog field + migration, `surface::manuals_cached`, own-route validation (error) and foreign-route warnings in `--dry-run` | Load a fixture plugin; dry-run shows errors and warnings |
| 3 | `PageAccess` refactor of `resolve_with`; `system_screens.rs`; shared flag computation out of `me.rs` | Existing page tests unchanged; new tests for `may_open` and every `Gate` |
| 4 | `manuals_api.rs`, all five routes, kernel manuals via `include_dir` with a starter set for `/users`, `/roles`, `/desk/settings`, `/profile`, `/apps` | Integration: a member without the page role gets the page panel empty and 404 by slug; with the role sees it; a manual of plugin B on plugin A's page shows only when B is enabled; general manual in library, not panel; locale fallback |
| 5 | `manual` block (server + client), `ensureManual`, `customNavbar`, theme CSS rule, `ManualButton`, `manualHost`, `ManualFab` | Vitest for `ensureManual`; layout validator tests; theme CSS rejection test |
| 6 | `ManualPanel`, `ManualBody`, `/manuals` routes, glossary page, messages | Playwright: icon present in `default`, `navbar`, `desk`, `custom` and `bare` layouts, and with a theme layout that omits it; a theme stylesheet hiding the topbar shows the floating button; panel lists and opens a manual |
| 7 | Docs: a `docs/plugin/manuals.md` author page; a row in `docs/architecture/README.md`; a `manuals/` stub in `scaffold_plugin` | — |

## Left to the builder

- Exact file names inside `web/src/lib/manuals/`, icon choice, panel width.
- Whether `PageAccess` lives in `pages_api.rs` or its own module.
- Search ranking, provided only visible items are searched.
- Caching the per-org "visible set", if profiling shows the need. Correctness first: no cache in v1.

## Later

- Admin-written manuals in the app (approach C) on top of the same API.
- Links across plugins' manuals.
- Glossary terms highlighted inline on pages.
- "Was this helpful?" counts.
- Manuals on signed-out screens.
