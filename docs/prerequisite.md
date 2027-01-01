---
title: "Prerequisites"
description: "What you need before running Aether: the aether binary and, optionally, the Extism CLI."
section: guide
status: stable
order: 30
---
# Prerequisites

Before running Aether locally or in production, you only need the Aether executable. Aether includes the SurrealDB engine and can run its database inside the `aether` process; you do not need to install or run a separate database server.

## Required

1. **Aether binary (`aether`)**
   Both the CLI and the HTTP server ship in a single `aether` executable. You can download a release tarball from [GitHub Releases](https://github.com/Dawdaborje/aether/releases) or run the container image. Releases come in three editions of the binary, slim, medium and full, which carry different sets of plugins. If you would rather not run a server, see [Aether Enterprise](./editions.md).

## Optional (for high-traffic deployments)

- **External SurrealDB server**: The embedded database is enough for a simple deployment. For high-traffic production systems, use an external SurrealDB server so its resources can be managed and scaled separately from Aether. Configure its connection under `[database]` in `aether.toml` instead of setting `path`.

## Optional (for plugin authors)

- **Extism CLI**: Required only if you plan to compile and package WebAssembly plugins targeting Extism ([github.com/extism/cli](https://github.com/extism/cli)).
- **Lua / Rhai**: No extra toolchain is needed to write Lua or Rhai scripts — the runtimes are embedded in the kernel.

## Next step

Continue to [Quick Start](./get_started.md) to configure Aether's embedded database. You can still connect Aether to an external SurrealDB server if your deployment needs one.
