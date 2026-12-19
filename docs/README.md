---
title: "Aether Official Documentation"
description: "Where to start: running Aether, writing plugins, connecting services and the kernel's architecture."
section: guide
status: stable
order: 10
---
# Aether Official Documentation

Aether is a plugin platform: a Rust kernel runs sandboxed plugins (WebAssembly, Lua, Rhai) over SurrealDB, and
a web app draws their pages.

- [Get started](./get_started.md): install, run the server, write a first plugin.
- [Prerequisite](./prerequisite.md): what to install first.
- [Passkeys and trusted browsers](./passkeys.md): signing in without typing a code.
- [Writing plugins](./plugin/README.md): the manifest, models, pages, commands, and the
  [step-by-step tutorial](./plugin/tutorial/README.md).
- [Bridges](./bridges.md): connecting outside services (mail, payments, storage, AI, sign-in).
- [SDK](./sdk.md) and [Build plugins with an LLM](./mcp.md).
- [Architecture](./architecture/README.md): how the kernel works, one page per topic.
- [Roadmap](./roadmap/README.md): plans and designs for what is not built yet.
