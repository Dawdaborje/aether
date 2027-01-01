---
title: "SDKs"
description: "SDKs for Rust, Go, Python and TypeScript, and what to do when your language has none."
section: guide
status: stable
order: 50
---
## SDKs

With an SDK you write a plugin as ordinary functions and do not touch Extism or the kernel's JSON protocol.

| Language | SDK | Notes |
|---|---|---|
| Rust | [aether_sdk_rs](https://github.com/Dawdaborje/aether_sdk_rs) | The reference SDK: the others follow it. |
| Go | [aether_sdk_go](https://github.com/Dawdaborje/aether_sdk_go) | Standard library only. You pass it the function that calls the host. |
| Python | [aether_sdk_py](https://github.com/Dawdaborje/aether_sdk_py) | Mirrors the Rust SDK module for module; calls are synchronous. |
| TypeScript and JavaScript | [aether_sdk_ts](https://github.com/Dawdaborje/aether_sdk_ts) | Asynchronous, with an Extism host adapter. |

The Go, Python and TypeScript SDKs are newer than the Rust one. Read the SDK's README before you start.

Lua and Rhai need no SDK: their runtimes are built into Aether. See [Lua plugins](plugin/lua.md) and
[Rhai plugins](plugin/rhai.md).

## Your language is not listed

Any language that compiles to WebAssembly with an [Extism plugin development kit](https://extism.org/docs/concepts/pdk)
can write Aether plugins. You have two ways to go:

- **Write the calls yourself.** A plugin sends a JSON command to the host function `aether::command` and reads a JSON
  answer. [Kernel commands](plugin/commands.md) lists every command, payload, limit and status.
- **Have an AI write the SDK.** Give it the Rust SDK and the kernel commands page, and let it port them to your
  language. The [documentation server for AI assistants](mcp.md) lets it read these pages itself.

## What an SDK wraps

What the kernel offers a plugin today, and so what an SDK wraps:

| Area | Commands | Capability |
|---|---|---|
| Data | `db::get`, `db::find`, `db::create`, `db::update`, `db::upsert`, `db::delete`, `db::increment` | `db::query`, `db::mutate` |
| Reports | `report::query`, `report::sources`, `report::export`, `report::save`, `delete`, `list`, `run`, `snapshot`, `snapshots`, `submit`, `subscribe`, `board` | `report::query`, `report::save`, `report::export` |
| Documents (PDF) | `document::render` | `document::render` |
| Data (atomic) | `db::transaction` | `db::transaction`, `db::mutate` |
| Cache | `cache::get`, `cache::set`, `cache::invalidate`, `cache::clear` | same names |
| Files | `storage::read`, `storage::write`, `storage::delete`, `storage::list` | same names |
| Web APIs | `http::request` | `http::request` (+ `http_hosts`) |
| Other plugins | `plugins::call` | `plugins::call` (+ `dependencies`) |
| Files | `fs::read`, `fs::write`, `fs::list`, `fs::stat`, `fs::rename`, `fs::delete` (and `[[watch]]` in the manifest) | `fs::read`, `fs::write`, `fs::list`, `fs::delete` |
| Integrations | `bridge::call` | `bridge::call` (+ `bridges` in `plugin.toml`) |
| Events between plugins | `events::emit`, `events::subscribe`, `events::unsubscribe` | `events::emit`, `events::subscribe` |
| Messages | `communication::send` (one command; the type says email, SMS, …) | `communication::send` + `email::send` / `sms::send` |
| Sign-in security | `auth::require_recent_mfa` | `auth::step_up` |
| Background work | `scheduler::enqueue`, `scheduler::job`, `scheduler::cancel_job`, `scheduler::register`, `scheduler::cancel` | `scheduler::enqueue`, `scheduler::register`, `scheduler::cancel` |
| Many calls at once | `parallel::fan_out(..).send(items)`, `parallel::join(..)`, `parallel::progress` (Rust SDK; built on the scheduler, no new host command) | `scheduler::enqueue` |
| Notifications | `notify::send` | `notify::send`, `notify::public` |
| Live events | `events::emit` | `events::emit` |
| Who is calling | `context::get` (includes working `company` when set) | none |

There is no raw SurQL: a plugin names a model it was granted, and the kernel builds the query,
scoped to the organization and audited. Bridge and event-subscription commands are reserved in the capability catalog
but not implemented yet.

Rust, for example:

```rust
use aether_sdk::prelude::*;

Message::find().filter("channel", "general").limit(20).all()?;
Notification::new("New message").link("/chat").to(Audience::Members).send()?;
events::emit("typing", &json!({ "who": "ann" }))?;
```
