<p align="center">
  <img src="./web/static/logo.svg" alt="Aether" width="96">
</p>

<h1 align="center">Aether</h1>

<p align="center">
  <strong>A plugin-driven business suite framework: a Rust kernel runs sandboxed plugins over SurrealDB, and plugins describe their own pages in XML.</strong><br>
  One <code>aether</code> binary serves the kernel, CLI and documentation.
</p>

---

## Why teams choose it

| | |
|---|---|
| **Sandboxed plugins** | Plugins run as WebAssembly (Extism), Lua (Luau) or Rhai, and can call each other across languages. They never touch the database, filesystem or network directly. |
| **Capability enforcement** | A plugin declares the capabilities it needs (`db::query`, `email::send`, `storage::write`). The kernel checks them on every call. |
| **No frontend code for plugin authors** | Pages are written in an XML DSL and rendered by the SvelteKit frontend. |
| **One organisation per installation** | Serving several organisations from one installation (multi-tenancy) is part of Aether Enterprise. |
| **Single binary** | The server, CLI and documentation site ship as one `aether` executable. |
| **Pluggable storage and integrations** | Local disk, S3-compatible storage and others. Bridges for Stripe, Paystack, Mayan EDMS, Resend and Africa's Talking are compiled in as optional Cargo features. |

## What it covers

**Kernel and facets**
The kernel handles plugin lifecycle, routing, capability enforcement and database access. Facets are core modules built into it (auth, scheduler, cache, audit log, storage, localization, reports and more) so plugins never reimplement them.

**Plugins**
Written in Rust, Python, Go, TypeScript or any language that targets WASM, or in Lua or Rhai. Plugins can ship manuals, hooks, UI overlays and theme overrides.

**Web app**
A SvelteKit frontend with its own `ui/*` components on `bits-ui`. IBM Carbon is the built-in default theme, and themes can replace the look entirely. Charts, saved list views and column choices, and data export in several formats are built in.

**Integrations**
First-party bridges to third-party services, kept in `bridges/`.

## How a plugin call works

```text
plugin calls Db.query()
  -> kernel checks the plugin's declared capabilities
  -> kernel scopes the query to the caller's organization
  -> kernel runs it against SurrealDB
  -> result returns to the plugin
```

## Concepts

| Term | Meaning |
|---|---|
| Kernel | The Rust server and WebAssembly runtime. Handles plugin lifecycle, routing, capability enforcement and database access. |
| Plugin | A unit of functionality written in Rust, Python, Go, TypeScript or any other language that targets WASM, or in Lua or Rhai. |
| Facet | A core module built into the kernel: auth, tenancy, scheduler, cache, audit log. Plugins use facets and never reimplement them. |
| Bridge | A first-party integration with a third-party service. |
| Capability | A named permission a plugin must declare before the kernel lets it act. |
| DSL | The XML page definition language that plugins use to describe their UI. |

## Stack

| Layer | Technology |
|---|---|
| Kernel and CLI | Rust, Axum, Tokio |
| Plugin runtime | Extism (WASM), Lua, Rhai |
| Database | SurrealDB |
| Object storage | Garage (S3-compatible), local disk |
| Frontend | SvelteKit, TypeScript |

## Repository layout

| Path | Contents |
|---|---|
| `aether/` | The `aether` binary: server and CLI |
| `facets/` | Core kernel modules |
| `bridges/` | Third-party service integrations |
| `capabilities/` | Capability definitions |
| `web/` | SvelteKit frontend |
| `migrations/`, `seeds/` | Database schema and seed data |
| `docs/` | Kernel and plugin-authoring documentation |
| `tests/` | End-to-end and integration tests |

## Getting started

You need the `aether` binary and a running SurrealDB. The [Extism CLI](https://github.com/extism/cli) is only required if you build WASM plugins. See [docs/prerequisite.md](docs/prerequisite.md) for details and [docs/get_started.md](docs/get_started.md) for the first steps.

## Documentation

- [Documentation index](docs/README.md)
- [Architecture](docs/architecture/README.md)
- [Writing plugins](docs/plugin/README.md)
- [Bridges](docs/bridges.md)
- [MCP server](docs/mcp.md)
- [Changelog](CHANGELOG.md) and [Security policy](SECURITY.md)

## Status

Version 0.6.0; see the [changelog](CHANGELOG.md) for what each release brings, and the [road to 1.0](docs/roadmap/road_to_1_0.md) for what comes next.

Aether began as an experiment by Dawda Borje Kujabi: a way to explore systems programming, capability-based security and plugin architecture. Building it has taught Dawda a great deal, and that experience has given the project a clear vision of what it is and what it stands for.

Aether is a foundation for business software that companies can trust: a small kernel that runs every plugin in a sandbox, checks every capability on every call, and keeps an audit trail that holds up when a company's controls are examined. Business applications are built as plugins on top of it, so they can grow without weakening those guarantees.

Until 1.0, releases may still change things in ways that are not backwards compatible; the changelog says how to upgrade. From 1.0 on, Aether will be backwards compatible.

The name comes from the Greek *aither*, the pure upper sky: everything in the system passes through the kernel the way light passes through it.

## Credits

Aether owes a great deal to [Odoo](https://www.odoo.com) and [Frappe](https://frappe.io). Most of its ideas come from them, and they are a huge inspiration for why Aether was created and how it works. Thank you to the people and communities who build them.

Aether is an independent project, not affiliated with or endorsed by either.

## License

Released under the [GNU Affero General Public License v3.0](LICENSE).
