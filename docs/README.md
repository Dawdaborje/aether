---
title: "Aether Official Documentation"
description: "Where to start: running Aether, writing plugins, connecting services and the kernel's architecture."
section: guide
status: stable
order: 10
---
# Aether Official Documentation

**Aether** is a foundation for business software that companies can trust: a small Rust kernel that runs every plugin in a sandbox, checks every capability on every call, and keeps an audit trail that holds up when controls are examined.

Business applications are built as plugins on top of the kernel, so they can grow and evolve without weakening security or tenancy guarantees.

## Why teams choose it

- **Sandboxed plugins**: Plugins run as WebAssembly (Extism), Lua (Luau), or Rhai, and can call each other across languages. They never access the database, filesystem, or network directly.
- **Capability enforcement**: Every plugin declares the exact capabilities it needs (such as `db::query`, `email::send`, or `storage::write`). The kernel verifies those capabilities on every call.
- **No frontend code for plugin authors**: Plugins describe their screens in an XML DSL, and the SvelteKit frontend renders them with built-in tables, forms, charts, saved views, and data exports.
- **Single binary**: The server, CLI, and documentation site ship as one `aether` executable.
- **Pluggable storage and integrations**: Local disk and S3-compatible object storage (such as Garage) are supported out of the box, alongside optional first-party bridges for Stripe, Paystack, Mayan EDMS, Resend, Africa's Talking, and more.

## Open source and Enterprise

Aether is open source and self-hosted, with one organization per installation. **Aether Enterprise** is the cloud-hosted edition: it serves many organizations and is maintained for you. See [Open source vs Enterprise](./editions.md) for the comparison.

## Origin & naming

The name **Aether** comes from the Greek *aither* — the pure upper sky: everything in the system passes through the kernel the way light passes through it.

Aether is released under the **GNU Affero General Public License v3.0 (AGPL-3.0)**.

## Where to go next

- [Get started](./get_started.md): install, run the server, write a first plugin.
- [Prerequisites](./prerequisite.md): what to install first.
- [Open source and Enterprise](./editions.md): which edition fits.
- [Passkeys and trusted browsers](./passkeys.md): signing in without typing a code.
- [Writing plugins](./plugin/README.md): the manifest, models, pages, commands, and the
  [step-by-step tutorial](./plugin/tutorial/README.md).
- [Bridges](./bridges.md): connecting outside services (mail, payments, storage, AI, sign-in).
- [SDK](./sdk.md) and [Build plugins with an LLM](./mcp.md).
- [Architecture](./architecture/README.md): how the kernel works, one page per topic.
- [Roadmap](./roadmap/README.md): plans and designs for what is not built yet.
