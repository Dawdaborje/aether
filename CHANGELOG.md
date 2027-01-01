# Changelog

Notable changes to Aether. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versions follow [Semantic Versioning](https://semver.org/) once 1.0 ships.

## [Unreleased]

### Added

- **Places are set on the map itself**: a map whose places are not known opens where the plugin says, not on the whole world, and with `place="fn"` a person gives something its place by
  pressing the map. Around a place the map can draw what stands there, such as the internet lines and devices of a router, each in the colour of its state.
- **A `netmap` page view**: a plugin page can show its network three ways, switched by tab — a per-router **device** map (searchable router list, the chosen router's
  devices drawn as status-coloured icons by kind), a real-world **map** (reusing the geographic map view) of rows that carry a location, and a **heat** view that recolours the
  devices by a load figure with a flag for trouble. NetOps uses it for its Network map.
- **A Requests page on the desk**, for super users: how many requests, how long they take, how much of that is the database, and the same for
  each address, user, organization and database command, with the slowest requests and the latest failures and their cause. Kept for 7 days. See
  [System health](docs/architecture/system_health.md#requests).
- **Festive pages made of blocks.** New blocks `scene` (snow, fireworks, lanterns, confetti, stars, sparkles, balloons or hearts behind a heading) and `countdown`; a form can have a box to tick (`check`), and a card shows an old price crossed out (`was`).
- **Guest pages open on old phones.** A browser from before 2022 showed a white page. Now it gets a light version of the pages made of blocks, such as Wi-Fi sign-in:
  the same design, plans and payment, in code it can run. Any other page says that the browser is too old. It works from about Android 7.1.
- **Administration in the home menu, the search and a theme's bar**, for administrators who are no super user. It was only in the menu bar. A member's page opens for them too, and the Users page no longer shows "super user access required".
- **A guest page can say what kind of device it is on**: `send="device_type"` on `<blocks>` gives `source` a word such as `iPhone`.
- **The browser tab names the page**: `Ada Example - Employee | Your app` for a record, `Employees | Your app` for a list. It was only the application's name. While a page loads it says `Loading...`.
- **Tabs inside a tab.** A `<notebook>` in a tab keeps its place in the address as `tab2`, so a refresh reopens both.
- **A button block can ask for a second tap**: `again` holds the words it then shows, for a link that cannot be undone.
- **Fast paging with `after`.** `db::find` takes `after`, a record id, and returns the records after it in id order. The last page of a long
  list is as fast as the first.
- **`<viewer>` shows a file a function just made**, such as the PDF of `document::render`, with its Print and Download buttons, without storing it.
- **PDFs from templates.** `document::render` turns a [Typst](https://typst.app) template in a plugin's `documents/` folder and its data into a
  PDF, with the plugin's own pictures and fonts. See [Document generation](docs/architecture/document_generation.md).
- **Export to PDF.** `export::run`, the Export window of a list and `aether export` write PDF files. A plugin can give a template, such as a sheet
  of tickets. Aether reads the rows itself, so the plugin's limits do not apply.
- **A row of logos.** A page made of blocks can show the ways to pay with their logos: Wave, AfriMoney, QMoney, APS, MyNafa, Yonna, Visa and
  Mastercard come with the Modem Pay bridge. A form can offer them as a `choice`, and `create_payment` takes the chosen `network` and
  `account_number`, so the customer does not choose again at Modem Pay. See [Pages](docs/plugin/pages.md#blocks-the-page).
- **Data used, and of how much.** A figure in bytes on a page made of blocks now says its limit, such as `120 MB of 5 GB`, not only as a bar.
- **A countdown in a table.** A column with `fieldType="countdown"` shows the time left until a date and time, every second.
- **Values kept in the browser.** A page made of blocks can `remember` a short value, such as a voucher code, and a form starts with it. They are kept for 24 hours; an empty value makes the browser forget one, and a page can `send` a kept value to its `source` to check it first.
- **Icons on block buttons.** A block's button, form and card take an `icon`; a button can look like a link, and a `band` takes `links`.
- **Block pages are tighter on a phone**, so a sign-in page with two plans fits the screen without scrolling: the logo takes the height the screen has left. A header keeps the place of a logo that is still loading.
- **`<viewer>` keeps its height.** Below a form it was squeezed to the space left over, so a PDF showed only a strip.
- **Fix: a router known by name.** A page of blocks hid a button, and ignored a form's answer, that led to the site's own router by its name
  (`acme-wifi.example.com` for `acme.example.com`). Guests could not sign in from there.
- **One or two cards on a page made of blocks.** A single card fills the width; two stand side by side, also when one has a `badge`. Their text is
  centred.
- **A mark and a button on a card.** A card on a page made of blocks can have a `badge`, such as Recommended: it is as wide as the page and stands
  out. Its `action`, such as Buy now, is drawn as a button. See
  [Pages](docs/plugin/pages.md#blocks-the-page).
- **Install under another name.** `just install ae` installs the program as `ae` and leaves an installed `aether` alone, so two editions can
  sit side by side.
- **Bridge logos on buttons.** A page made of blocks can put a logo that a bridge brings on a button, such as Wave's on "Pay with Wave". See
  [Pages](docs/plugin/pages.md#blocks-the-page).
- **Workspaces and Apps tabs in Manage apps.** One lists the plugins by workspace, the other by category.

### Changed

- **Categories come from the manifests.** They were the workspace's name. A plugin is now listed under the `categories` of its
  `plugin.toml`, else those of its `workspace.toml`, else Other. Load the plugins again once after updating. See
  [Plugins](docs/plugin/README.md#categories).

### Fixed

- **Calls no longer slow down with every installed plugin.** Each signed-in call to a plugin asked the database about every installed plugin. Aether now remembers the answer for each plugin version.
- **The Print button of the file viewer** was missing: the viewer took it away as it opened the file.
- **Large exports were cut off.** Each page of an export took longer than the one before, so a background export of more than about 150 000 rows
  ran out of time. Pages now take the same time however far the export is. The record API and MyAether lists that page with `after` gain the same.
- **PDF tables were cut.** Downloads through `report::export` stopped after 45 rows and printed `?` for letters outside English. They now have as many
  pages as they need and print every letter.
- **Links in emails.** Password reset, invite and approval emails led to a page that does not exist. They now open the right one, and
  so do the links in emails already sent.
- **Modem Pay can be switched on.** It was missing from the list of bridges, so its secret key could not be entered on a new
  installation. On a server that is already set up, run `aether --seed` once after updating.

## [0.6.0] - 2026-12-25

### Added

- **Repeats.** An automation's `repeat` makes a record again on the calendar: `every` 1 month `on_day` 1, `until` a date,
  with the fields to `copy` (child rows included) and to `reset`. Each copy is made from the newest one by an ordinary
  run, once per date however many servers there are. `automation::repeats` lists the series and `automation::repeat`
  stops one or lets it go on. See [Automations](docs/plugin/automations.md#repeats).
- **Search that ranks and finds part words.** `"index": "fulltext_partial"` on a text field finds a word by its beginning;
  the list search box and record pickers use it and show the best matches first. `"order": "relevance"` ranks any query
  with a `search` term. See [Queries](docs/architecture/queries.md).
- **Faster counts and AI search.** Every model table keeps a running total for `db::count` without a filter, added when a
  plugin is installed or upgraded. `ai::search` uses a nearest-neighbour index; text indexed earlier moves over on first use.
- **Inbound hooks that answer at once.** `queue = true` in `[[inbound]]` stores the checked call, answers `202` and runs
  the function from the job queue, with retries. See [API and webhooks](docs/architecture/api_and_webhooks.md).
- **A `band` header block for designed pages.** The block renderer (`<blocks>`) gains a `band` element — a two-colour diagonal
  header (theme `accent` and a new optional `accent2`) with an optional logo, title and subtitle — for guest portals and other
  pages people design themselves.
- **Live figures on designed pages.** `<blocks>` takes `send`: which values after the `#` its `source` function gets too, in the
  request's body. A value the server answers now wins over the same one after the `#`.
- **SVG pictures in designed pages.** The block renderer and designer accept `image/svg+xml` for logos, image blocks and the
  page background, kept as vector (not rasterised through a canvas). Safe because every picture is shown as a base64 `data:`
  URL in an `<img>` or a CSS background, where an SVG's scripts and external loads never run.
- **Home cards for the native app (MyAether).** A compiled page may carry `icon`, `priority` and `home_card`; the Nexus
  catalog passes them on, so a plugin can mark a small page to show on the app's Home (role-gated like any page, hidden
  when the person may not see it). `hr_attendance` ships the first: clock-in and recent days.
- **The native app (MyAether) gets the organization's colours.** A new `GET /api/nexus/v1/theme` turns the active theme
  into the app's own palette — twelve colours for light and dark, a corner radius, the product name and a logo address —
  with an ETag. Colours out of range, or a text/background pair too hard to read, are refused and the app keeps its
  built-in look; setup and the server check always stay on the app's own look (NXS-SEC-80).
- **Boards: a calendar for date ranges, number tiles that fill the row, and Print.** A `period` filter opens quick choices beside two months;
  readings may carry their own small trend line; a board with `print: true` prints alone or saves as a PDF.
  A `null` in a line's values leaves a gap.
- **Pages served from a folder are checked for a newer version** (`Cache-Control: no-cache`), so a page no longer opens blank after a rebuild.
- **Board filters with one value.** A `select` filter with `single: true` is a dropdown instead of buttons for several values.
- **Sign-up.** People can create their own account, confirmed by a code sent to their address, and join with an invitation.
  Off until an administrator turns it on under *Administration > Sign-up*, which also lists
  who waits for an answer. *Members* invites people by link, code or email. People can delete their own account.
  The app (MyAether) offers the same. See [Sign-up](docs/architecture/sign_up.md).
- **The start screen is data.** An administrator words the cards people choose from, picks an icon or pastes an SVG,
  adds types and says which apps each type begins with. Plugins take part with `[setup]` in `plugin.toml`: how they
  are offered, what they ask, and which function gets the answers. The web and the app draw whatever arrives.
- **Super users and developers are two things.** A *super user* looks after the whole server; a *developer* belongs to one
  organization and now gets, besides its schedules and audit log, its part of Mantle, plugin activity, plugin error
  details, the API explorer and the database schema, and nothing of any other organization. New page *Administration >
  Super users* to list, add and remove them, behind a fresh second factor; the last one cannot be removed. A super user in an
  organization they are not a member of sees a bar, and the visit is written to its audit log. Command line:
  `--grant-super-user` and `--revoke-super-user`; `--grant-developer` and `--revoke-developer` now need `--org`.
  See [Organizations](docs/architecture/organizations.md).
- **Global settings** has its own page, *Administration > Global settings* (`/system-administration/settings`), for super
  users, whichever organizations they belong to. It shows how many organizations have their own value for each setting.
  *Organization settings* (`/desk/settings`) names the organization, changes only that organization, and has
  **Use the global value**. `/api/settings` requests say which level they mean with `?scope=global` or
  `?scope=organization`; without it a request is about the organization and never changes a global setting.
  See [Settings](docs/architecture/settings.md).
- **Approvals.** A workflow transition can wait for people to agree: `"approval"` in the rule file names steps, who may
  approve, how many are needed, a deadline and what happens after it. The kernel makes the move when the last approval
  arrives and refuses every other write to that state, administrators' included. The requester, the record's creator
  and its last editor cannot approve; a change to the record voids the answers. People answer under **My approvals**
  (beside the bell) or on the record's page, can delegate, and can name who approves while they are away. Settings
  `approval.allow_self` and `approval.email`, both off. See [Approvals](docs/plugin/approvals.md).
- Automation `notify` can name a **message template**: two keys of the plugin's translation catalogs (`<name>.subject`,
  `<name>.body`) filled with the record's fields, in the server's language. `via: ["app", "email"]` also sends it by
  email to each person's account address. Missing keys are refused when the plugin loads or an automation is saved.
- `<flow>`: a `choice` field with `search: true` is drawn with a search box.
- `<blocks>` draws a page from a look and a list of blocks a plugin answers, and `<block_designer>` lets people design such
  pages by dragging blocks onto a phone, with drafts, versions, pictures and saved elements. Designs are data: there is no
  custom HTML, CSS or script. See [Pages and data](docs/plugin/pages.md).
- The roles page can be narrowed to system, app or custom roles.
- **Application logo** and **Favicon** in settings are chosen as pictures, scaled to 256 pixels and kept with the
  setting. A path or web address saved earlier still works.

- **Aether Edge: Aether's side.** A plugin says in `[edge]` what the program near its devices does for it: answer logins, run its signed script
  on devices, take results. One secret for each organization, under *Settings > Edge*. See [Aether Edge](docs/architecture/edge.md).

### Changed

- **Designed-page tables and form inputs read more clearly.** Tables (`<blocks>`) gain a rounded outer border with smaller
  text and tighter cells; a form's text boxes are taller, so a voucher or code box stands out on a guest portal.
- **Bare pages stay chrome-free for signed-in admins too.** A public `layout="bare"` page (such as a guest Wi-Fi portal) no
  longer shows the floating manual button or the switcher modals when an administrator views it; it already hid the app's
  sidebar and header.
- **Inbound hooks: only refused calls count against the request limit**, per address and organization. A busy system with a right secret (such as the
  NetOps edge with hundreds of guests) is no longer cut off at 300 calls a minute, and one wrong secret no longer shuts out other organizations.
- **Plugin error details** go to super users and developers of the organization. Administrators of the organization now see only
  the plain message.
- `GET /api/auth/me` and the sign-in answer no longer repeat `user.is_super_user` as `user.is_developer`; `me` says
  `is_org_developer` and `visiting` instead. `GET /api/ui/users` rows have `is_super_user`.
- Long role descriptions are cut off with `…`; hovering one shows the whole text.

### Fixed

- **An organization's owner could take over accounts that are not the organization's.** An owner can make any account a
  member, and could then set its password, get a reset link for it, or let the organization's own SSO claim it, a super
  user's account included. All three now need an account that was made for that organization (see
  [Organizations](docs/architecture/organizations.md)). It mattered on servers with many organizations, and most where
  strangers may start one.
- **A webhook no longer answers `500` when a plugin deliberately refuses a call.** A plugin's own client error — a 4xx, such as a bad or expired one-time code at `POST /api/hooks/<org>/<plugin>/<name>` — now comes back as `422` ("the hook cannot take this"), telling the sender not to retry; only a genuine server-side failure still answers `500`.

## [0.5.1] - 2026-12-17

### Added

- A plugin role can come with another plugin's role: `[[roles]] granted_with = ["crm.crm_user"]`. Whoever holds
  that role (for the organization or one company) holds this one too, so a suite is given as one role. A user's
  Roles tab shows such roles as on, "Comes with …".
- A user's roles page has **Give all** on each workspace: it grants every role of that workspace they lack (never
  the administrator role), for the organization or for one company.
- Four more list layouts: `list`, `feed`, `board` and `timeline`. A list whose model declares no `card` gets one
  from its columns, so the card layouts are offered everywhere.
- A list with a `model` and no `source` (`<view type="list" model="crm_lead">`) shows the model's records: paged,
  searched and filtered by Aether under the plugin's grants and the person's rules, with no script.
- `--no-db-log`, or `database = false` under `[logging]`, keeps only the database's errors in the log. On by default.
- A plugin can name the Aether versions it works with, `aether = ">=0.5.1, <0.6"` under `[plugin]`. It is optional;
  outside the range the plugin is refused when its manifest is read.
- List layouts. A list can be drawn as a table (as before), compact rows, a grid of cards or a gallery, and people
  switch between them with a control in the list's toolbar; their choice is kept per model. A model sets the layout a
  list opens in and the layouts on offer with `view.layout` and `view.layouts`, and what a card shows with `view.card`
  (title, subtitle, picture, badge and up to four fields). A page can override them with `layout="…"` and
  `layouts="…"` on its `<view type="list">`. Models are checked when a plugin loads: a `grid` without a `card`, or a
  card field that is not a field, is refused. See [Models](docs/architecture/models.md#how-a-list-looks-layouts).

### Fixed

- The automation editor could time out (HTTP 504). `automation::sources` no longer compiles plugins, keeps what
  each plugin version offers and each person's list (for a minute), and gives fields, roles and actions only for the
  one `model` asked about. The list checks only that a rule lets the person read some records, so it no longer asks
  plugins for their rules' variables (which compiled them all).
- Automations had no icon in the sidebar: `workflow` is now an icon name.
- The import dialog's file picker was unstyled. It is now a drop area that also takes a dragged file.
- Dropdowns showed two arrows on top of each other. A card's action buttons were cut off; two or more now sit in a "⋯" menu.
- "Compact rows" looked the same as the table. `automation::sources` takes `plugins`, to ask about those only.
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
