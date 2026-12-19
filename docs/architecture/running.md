---
title: "Running Aether"
description: "aether --serve prepares a fresh database itself; the web setup page then creates the organization and its administrator (aether --init does the same from the command line)."
section: architecture
status: stable
order: 380
---
# Running Aether

## Starting in an empty folder

`aether -s` in a folder with nothing in it (hidden files and the `aether` program aside) writes an `aether.toml`,
keeps its database in `db_data/` with no SurrealDB to install, and keeps files in `app_dir/`. It listens on
`127.0.0.1` only, because whoever reaches the setup page first becomes the administrator. To let other machines in,
finish setup, then set `[server] host = "0.0.0.0"` and read about HTTPS below. In a folder that already holds files
nothing is written, and missing settings are reported.

To back up such an installation, stop Aether and copy `aether.toml`, `db_data/` and `app_dir/`.

## Editions

| Edition | Plugins it carries |
|---|---|
| slim | none |
| medium | the base workspace and accounting |
| full | every open-source plugin |

A new organization gets the base plugins installed; the others wait in the catalog. A newer download adds newer
plugin versions to the catalog and never upgrades what an organization has installed. A plugin whose dependencies
an edition does not carry is left out: medium has no `gl_erp` or `gl_hrms`, which need ERP and HRMS.

`python3 scripts/release.py all` builds every edition for Linux (x86-64, arm64), Windows (x86-64) and macOS (arm64)
into `dist/`, with checksums. `--target host` builds for this machine only and `--dry-run` shows the commands. It
rebuilds the web app and the plugins first, reads the plugins from `../plugins/borjestech` (`--plugins`), and lists
any build tool that is missing.

## Installing a release

Each tagged release (`v*`) publishes two things:

- **A tarball** on the GitHub release page, `aether-<tag>-x86_64-linux-gnu.tar.gz`, with a `.sha256` next to it.
  It holds the `aether` binary and the web app in `web/`. Point the server at the web app with
  `AETHER_WEB_BUILD=<unpacked folder>/web`. The binary needs a glibc as new as the one on GitHub's `ubuntu-latest`.
- **A container image**, `ghcr.io/<owner>/<repo>:<version>`. It reads its configuration from
  `/etc/aether/aether.toml`, keeps its data in the `/var/lib/aether` volume (set `app_dir = "/var/lib/aether"`) and
  listens on port 7890:

  ```sh
  docker run -p 7890:7890 \
    -v ./aether.toml:/etc/aether/aether.toml:ro -v aether-data:/var/lib/aether \
    ghcr.io/<owner>/<repo>:<version>
  # first install only: the same image, with `-c /etc/aether/aether.toml --init` as the command
  ```

SurrealDB is not included in either one; run it separately and set it under `[database]`.

## HTTPS: run it behind a reverse proxy

Aether serves plain HTTP. Outside development mode it sends `Strict-Transport-Security` and marks session cookies
`Secure`, so browsers must reach it over HTTPS: put a reverse proxy in front that terminates TLS. Caddy does it in two
lines, certificates included, and passes WebSockets and event streams (SSE) through:

```
erp.example.com {
    reverse_proxy 127.0.0.1:7890
}
```

Then tell Aether which proxy to trust, so it reads the client address and the public host from the forwarded headers
(see [Access](access.md)):

```toml
[server]
host = "127.0.0.1"                 # only the proxy can reach it
trusted_proxies = ["127.0.0.1"]    # the proxy's address as Aether sees it
```

With nginx or another proxy, forward `Host`, `X-Forwarded-For`, `X-Forwarded-Proto` and the WebSocket `Upgrade`
headers, and turn off response buffering for `/api` so event streams arrive at once.

## Health checks

`GET /api/health` needs no sign-in. It answers `200 {"status":"ok"}` when the database answers a trivial query,
and `503 {"status":"unavailable"}` when it fails or takes longer than 2 seconds. Point a load balancer or a
Kubernetes readiness probe at it. The detailed report (scheduler, plugins, cache) is the Desk health page, behind a sign-in
(`GET /api/desk/health`).

## Backup and restore

A backup has three parts. Without the second one, a restored installation cannot read its stored passwords and API keys.

1. **The database.** Every database in Aether's namespace (`[database] namespace`, `aether` by default): `core`
   and one per organization (`SELECT VALUE db_name FROM org_databases` in `core` lists them). Export each one:

   ```sh
   surreal export --endpoint http://127.0.0.1:8000 --user root --pass root \
     --namespace aether --database core core.surql
   # and the same with --database <org db> for every organization
   ```

2. **The secret key.** It encrypts the credentials stored in settings. It is `AETHER_SECRET_KEY`, or
   `[security] secret_key`, or else `<app_dir>/conf/secret.key`. Keep it apart from the database exports: anyone who
   has both can read the credentials.
3. **`app_dir` and `aether.toml`.** `app_dir` holds uploaded files (`media/`, with the `local` media backend),
   installed plugin versions (`plugins/`) and logs. With S3-compatible media, back that bucket up instead.

To restore, stop Aether, import each database into an empty SurrealDB (`surreal import` with the same `--namespace` and
`--database`), put back `app_dir`, the key and `aether.toml`, then start Aether. If the backup is from an older version,
run `aether --migrate` first.

## Starting and stopping

On a fresh install `aether --serve` applies the schema and seeds itself, then shows a
**setup page** at `/web/setup` that asks for the organization's name and the administrator's
username and password (see [Organizations](organizations.md)). `aether --init` does the same
from the command line. Until setup has finished every other page and API call is refused (see
[Organizations](organizations.md#while-setup-is-pending)). After upgrading Aether,
apply new migrations with `aether --migrate` (migrations only — no
re-seed and no new super user). It brings the core database and every
organization database up to date; `aether --migrate core` does only the core
database. Organization databases are otherwise migrated only when the
organization is created, so an existing organization lacks the tables of newer
migrations until `--migrate` runs. One organization failing does not stop the
others; the command reports each and exits with an error if any failed.

Ctrl+C or SIGTERM shuts it down gracefully: it stops accepting connections,
lets in-flight requests finish (for up to 10 seconds, since open event streams (SSE)
would otherwise hold it open), stops background tasks, signs the
database session out and exits with status 0. All requests share one websocket
to SurrealDB, which closes when the process exits.

Process logs go to stderr by default; set `[logging] file = true` (or
`--log-file` / `--log-dir`) to also append under `app_dir`. See
[logging.md](logging.md).

## The documentation website

These docs are compiled into the `aether` binary, so they are available wherever it runs, with no
source tree, no config file and no database.

```sh
aether --serve-docs                  # http://127.0.0.1:7899
aether --serve-docs 0.0.0.0:8080     # another address
```

`aether --serve` also serves the same site, at `/docs` by default (`http://localhost:7890/docs`).
Change or turn it off in `aether.toml`:

```toml
[docs]
enabled = true     # false: do not serve the documentation under --serve
path = "/docs"     # where it is mounted; "/" is refused because the API uses it
```

To publish the documentation without running Aether, write it out as static files:

```sh
aether --export-docs ./site                         # for the root of a host
aether --export-docs ./site --docs-base /aether-docs   # for https://you.github.io/aether-docs/
```

The folder can be copied to any web host. It is the same pages as the live site, without the search box (searching
needs the server), and it holds each page's markdown (`<page>.md`), `llms.txt`, `llms-full.txt`, a `404.html` and
a `.nojekyll` file for GitHub Pages. Plugin docs are not exported: they belong to the instance that has the plugins.

Plugins can ship their own docs (see [Documenting a plugin](../plugin/README.md#documenting-a-plugin)). Under
`--serve` they appear in the site under **Plugins**, and who sees what follows the plugin's `visibility` and the
reader's sign-in. `aether --serve-docs` has no sign-in, so it shows only `public` docs, from the catalog (when
`-c aether.toml` reaches the database), from the `plugin_paths` of that file, and from any folder given with
`--plugin-docs <path>` (repeat for several). It logs which plugins it is hiding and why;
`--docs-all` shows every plugin's docs for previewing on your own machine and is refused on any address but
`127.0.0.1`.

The site has a search box (`/search?q=...`), a light and a dark theme, and every page as plain
markdown by adding `.md` to its address (`/plugin/pages.md`). `/llms.txt` lists all pages and
`/llms-full.txt` is the whole documentation in one file, for language models. Pages marked
*proposal* describe designs that are not built yet; the site and both text files say so.

## Loading plugins while the server runs

On Desk Apps (`/desk/apps`), super users can **Reload from disk** (re-reads
`plugin_paths` in `aether.toml` and loads into the catalog) or **Upload zip**
(a package or workspace archive). That only updates the catalog — install or
upgrade into organizations stays a separate step. For auto-upgrade of every
org that already has a plugin when sources change, use `--serve --watch`
instead (development only).

## The first super user

The account `--init` (or the setup page) creates is a **super user** (`is_super_user`): it looks after the whole server,
bypasses permission checks and lands on the desk after login. Add others at `/system-administration/super-users` or with
`aether --grant-super-user --username <name>`, and keep them few. Someone who only works on one organization's apps is made
a developer of that organization instead: `aether --grant-developer --username <name> --org <organization>`.
[organizations.md](organizations.md) says what each may do.

## Developing plugins: `--watch`

`aether --serve --watch` reloads plugins when their source changes, so you edit and try without loading
and upgrading by hand. The catalog remembers the folder each plugin was loaded from (`aether
--load-plugins <folder>`); the server listens to those folders and, half a second after a change settles
(an editor or a build writes several files), does what you would do yourself: loads the folder again
(identical content is recognized and ignored; changed content becomes a new revision of the same version,
such as `0.1.0+20261005T161642Z`) and moves every organization that has the plugin installed to it. The next
call to the plugin runs the new code, and its models, pages, schedules, watches and event listeners follow.

* A change that does not load (a script that does not compile, a manifest error, a model change the data
  cannot take) is logged as an error, once, and the running version is left alone. Fix it and save again.
* Changes to hidden files and to `target/`, `node_modules/` and editor scratch files are ignored, and
  reading a plugin's files never counts as a change.
* A plugin loaded after the server started is picked up within ten seconds.
* This is for development: it moves **every** organization that has the plugin to the new revision, so
  do not use it on a server with real data.
