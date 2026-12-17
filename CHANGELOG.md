# Changelog

Notable changes to Aether. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versions follow [Semantic Versioning](https://semver.org/) once 1.0 ships.

## [Unreleased]

## [0.5.1] - 2026-12-17

### Added

- List layouts. A list can be drawn as a table (as before), compact rows, a grid of cards or a gallery, and people
  switch between them with a control in the list's toolbar; their choice is kept per model. A model sets the layout a
  list opens in and the layouts on offer with `view.layout` and `view.layouts`, and what a card shows with `view.card`
  (title, subtitle, picture, badge and up to four fields). A page can override them with `layout="…"` and
  `layouts="…"` on its `<view type="list">`. Models are checked when a plugin loads: a `grid` without a `card`, or a
  card field that is not a field, is refused. See [Models](docs/architecture/models.md#how-a-list-looks-layouts).

### Fixed

- A plugin that reads a dependency's model no longer has to answer the dependency's rule variables. A bare `$name`
  in a rule is now asked of the plugin that owns the rule, so installing two apps together (Prism with Calendar,
  Mail, Planner or HR) no longer fails with "plugin export `rule_var_…` is missing".
- A record page's plugin calls now send the record's whole id (`table:key`), not the key from the address alone.
  Before, filters and saves failed with "must be a record id like `table:key`", and checks comparing ids in a plugin
  did not match. Filters and writes on a link field also accept the key alone, and row buttons on lists send the whole
  id. A plugin that built its own keys from the bare id of a record page now gets the whole id there.

## [0.5.0] - 2026-12-13

### Added

- Page views: `pivot`, `graph`, `tree`, `gantt` and `map` (they were plain lists or missing). Map pictures are
  fetched by the kernel through the `open_street_map` bridge (new setting `tile_url`).
- Saved reports with snapshots: the `report_builder` view and the commands `report::save`, `list`, `delete`,
  `run`, `snapshot` and `snapshots` (capability `report::save` for the first three).
- Saved reports can be pinned to a board (`report::board`), run in the background (`report::submit`) and
  emailed every day, week or month (`report::subscribe`).
- Sign-in: "don't ask on this browser" (`auth.mfa.remember_days`) and days of grace before a required second factor
  (`auth.mfa.grace_days`), both off by default.
- Passkeys: as a second factor, for step-up, and to sign in without a password.
- Sign-in through any OpenID Connect provider (the `oidc` bridge), per organization, with accounts made at first
  sign-in and provider groups mapped to roles. A browser returning from any provider is now sent to the app instead of
  being shown a JSON reply.
- SCIM 2.0 user provisioning: the identity provider creates, disables and removes members.
- Automations: a plugin's `automations/<model>.json` sets fields, assigns work, notifies people and calls declared
  plugin functions when a record is written, on a schedule or by hand, with a run log, retries, dry run and
  per-organization on/off. Plugins can also save definitions while running (`automation::save`); those run with the
  rights of the person who saved them. See [the guide](docs/plugin/automations.md).
- Automation editors: a saved automation on a model kept per company belongs to that company; `automation::sources`
  says what the caller may build one on; `automation::simulate { draft }` tries one before it is saved, and a person
  may dry-run their own. Pages get `<flow>`, steps drawn on a canvas with a form each.
- `aether -s` in an empty folder writes `aether.toml` (embedded database, this machine only) and opens the setup page.
- Editions: slim, medium and full carry different plugins inside the binary; `scripts/release.py` builds them for
  Linux, Windows and macOS. The web app is compiled into release builds.
- A plugin adds a tab to a member's page with `extends="/users/{id}"`.
- Second factor: the policy `required_for_roles` asks only the roles in `auth.mfa.required_roles` (`org_admin` by
  default).
- Step-up: making an API token takes a second factor given in the last five minutes (**a person without one must set
  one up first**). People who have a factor are also asked before revoking tokens or devices, changing roles,
  transferring ownership, exporting, downloading an export, setting or resetting a member's password and restoring
  history. The web app asks and repeats the request.
- `auth::require_recent_mfa` (capability `auth::step_up`) for plugins, in all four SDKs.
- Fixes to the sign-in challenge: the attempts limit, the audit trail, recovery codes and accessibility of the code
  forms.
- `aether import --org --username --model --file [--mapping] [--run] [--force]`: import a CSV or XLSX file from the
  command line as a member; a dry run unless `--run`.
- `export::run` takes `notation` (`decimal_comma`, `date_order`) or `locale`, to write numbers and dates in csv and
  csv.gz as people there do; the file imports back.
- An import mapping without `columns` keeps the columns guessed from the headers.
- Lists offer **Export** for models that say `"export": true`: CSV, Excel or JSON, with a choice of how CSV writes
  numbers and dates.
- `aether export --org --username --model [--out] [--format] [--fields] [--filter] [--locale] [--include-id]
  [--force]`: the same from the command line.
- `kernel.import_start` from a browser no longer passes `on_done` and `ref` to the import.
- The server can read an organization mailbox over IMAP or JMAP (`mail.inbox.*` settings): new mail is routed like
  mail a provider posts. Nothing in the mailbox is changed.
- `mail::routes` and `mail::assign` (capability `mail::manage`): a plugin lists its own mail aliases and hands an
  unmatched message to one of them.
- `webhooks::subscribe`, `unsubscribe`, `list` and `deliveries`: with `webhooks::manage`, a plugin manages its own
  subscriptions to its own events.
- An API token may be limited to addresses or ranges (`allowed_ips`); a call from elsewhere is `403`.
- `org::scope_database` takes `then: "<function>"`: the call answers at once, a background job makes the database and
  then runs that function with the result. Database jobs run where background jobs are off, are held for 15 minutes,
  report a final failure, and reload the company switcher.
- Every signed-in page shows breadcrumbs, also in a layout with no `breadcrumbs` block.

### Changed

- `--http-port` keeps the `[server] host` from the settings file; before, it listened on every address.
- The role page shows Organization permissions, Record access, Permissions and Holders as tabs.
- A role's holders are one table, including those who hold it in one company. Members are granted the role from a
  dialog opened with **Grant role**.
- A member's roles are split into Organization and Company tabs. A company's roles use the same switches as the
  organization's, and roles held for the whole organization show as on.

### Fixed

- A search field's list is no longer cut off inside a dialog or scrolling panel.
- Creating a company no longer hits the 10 s script limit.
- A member's page keeps the Users link highlighted.

## [0.4.0] - 2026-12-12

### Added

- A page's `menu_app="<plugin>"` lists it in that app's sidebar instead of its own plugin's.
- A `<modal hidden="true">` has no button of its own, and a form in a modal with only `edit_source` shows the clicked
  row read-only.
- TanStack Charts as a chart library: a card with `renderer: "tanstack"` draws `bar`, `stacked_bar`, `row`, `line`,
  `area`, `pie`, `donut`, `scatter` and `bubble` with it.
- The chart builder has a "Chart library" choice for the kinds more than one library can draw.
- `aether --version` and `-V`.

### Fixed

- List views no longer flash record ids before the linked records' names.
- A catalog change drops the cached apps list, and an install seen by the live query tells open browsers.
- Markdown tables in form fields use the full width.

## [0.3.1] - 2026-12-12

### Fixed

- The Mantle page counts and lists databases, not organizations: the cache is kept per database, so a
  company's own database counted as a second organization.
- A record's chatter thread loads its newest 20 lines (`GET /api/chatter/...` takes `limit` and `before`, and
  answers `has_more`) and the page has a "Load older" button, instead of every line up to 500 at once.
- A list page with `<search>` but no `page_size` or `<filter>` searches and filters its rows in the browser,
  over every value of the row, instead of sending `q` / `filter` to a source that ignores them. Facet chips and
  the advanced filter apply to those lists too.

## [0.3.0] - 2026-12-11

### Added

- Model `extends` and `inherits`: a plugin adds fields to another plugin's model (the owner opts in with
  `"extensible": true`; the extender's columns live on the owner's table under its own field ids) or builds a
  model of its own from it (the parent's fields carry over with their ids and follow the parent). Both need the
  other plugin under `dependencies`. Upgrading a parent re-plans its children and extenders and is refused when
  one cannot take the change. See `docs/architecture/models.md`.
- `CONTRIBUTING.md`: pull requests go to `dev`, `main` follows once CI and the tests pass; versions follow
  Semantic Versioning.

### Changed

- `model_schema` keeps one snapshot per plugin and table (migration 054): the unique index is now
  (`model_id`, `plugin`). Uninstalling a plugin that only extends a model no longer touches the owner's table.

## [0.2.0] - 2026-12-08

### Added

- Plugin-defined data isolation (`[data] isolation`): records can belong to the organization (default), one
  company scope (`<plugin>.<scope>`, one database per company), one person (`user`, with read-only
  `see_all_roles`) or every organization (`platform`). Per-company plugin enablement, portal customers and
  scoped roles. See `docs/architecture/data_isolation.md`.
- Second factor at sign-in: authenticator-app codes (TOTP) and recovery codes after password, magic-link and OAuth sign-in, an organization
  policy that can require them, a `/login/verify` page and enrolment on the profile page.
- Guarded updates: an `update` (alone or in `db::transaction`) may carry `expect`, and is refused when the record
  changed since it was read.
- Native app (Nexus): device-code sign-in for apps without a browser (`/nexus/connect`, `/nexus/device`), and
  `[[nexus.operations]]`, the plugin functions the app may call.
- An import dialog in list views.
- An embedded database: `--db-path <folder>` (or `memory`) runs without a separate SurrealDB server.
- A web setup page; the first administrator is a developer of the organization.
- `aether --migrate-layout` and `--migrate-scopes` move older installations to the new database layout
  (see "Upgrading an older installation" in `docs/architecture/database.md`).
- Design pages for document generation and the automation decisions (proposals, not built).
- Plugin manuals (kernel loader, docs rendering, API and `/manuals` pages), hooks (kernel hook
  commands, store, API and settings page), UI overlays and theme overrides with editors, and
  saved list views and column choices.
- Headless UI: themes can replace the Carbon look entirely.
- Data export: streaming writers with format tiers and an automatic format choice, preview,
  page-by-page output, and background export jobs with owner-only download.
- Charts: a renderer registry with an 8-colour palette, LayerChart series, bubble, heatmap,
  sankey, treemap, funnel and geo map renderers, and Carbon Charts renderers for new chart kinds.
- Schedules page access and layout, plus desk and navigation updates.
- Styling hooks for themes: every `ui/*` element has `data-part="ui.<component>[.<piece>]"`,
  and buttons, badges, alerts and sidebar buttons expose `data-variant` / `data-size`. See
  "Component styling hooks" in `docs/architecture/themes.md`.

### Changed

- **Database layout:** the platform is the `core` namespace and each organization has its own namespace.
  Existing installations must run `aether --migrate-layout`. `--db-namespace` was removed.
- Settings are read as global or organization settings, with no silent fallback: when an organization's
  settings cannot be read, the request fails instead of using the global value.
- `/web` decides where to go before drawing anything, so signed-in people no longer see the sign-in page flash.
- Relicensed under AGPL-3.0.
- The web app keeps one component set, its own `ui/*` components on `bits-ui`. IBM Carbon is
  now only the built-in default theme (tokens and CSS); `carbon-components-svelte` and
  `@carbon/charts-svelte` were removed.
- Components read their look from theme tokens (role radii such as `rounded-button` and
  `rounded-field`) instead of fixed classes. The default theme looks the same.

### Fixed

- On the dev server a theme's colour, radius and font tokens lost to the app's own CSS;
  the theme's styles now stay last in `<head>`.

### Removed

- The unused `phosphor-svelte` and `@iconify/svelte` dependencies.

## [0.1.0] - 2026-11-07

### Added

- Initial open-source release: the single-organization edition of the kernel, facets,
  bridges and web app.

### Changed

- Host payroll moved to Aether Enterprise.

### Removed

- The remaining multi-organization code (organization hierarchy, organization switcher,
  organization selection in the header).
