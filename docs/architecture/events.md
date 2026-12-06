---
title: "Events between plugins"
description: "A plugin announces something that happened (a chat message was posted, a lead was won, a payment cleared) and other plugins react, without the first knowing who they are."
section: architecture
status: stable
order: 150
---
# Events between plugins

A plugin announces something that happened (a chat message was posted, a lead was won, a payment
cleared) and other plugins react, without the first knowing who they are. The same `events::emit` also
updates the browsers of everyone connected, as it always has.

## Announcing

```toml
[plugin]
capabilities = ["events::emit"]

[[events]]
name = "message_posted"      # an emitted event; lower-case letters, digits, _ and -
```

```rhai
events::emit(#{ event: "message_posted", payload: #{ channel: "general", author: "ann" } });
```

The event's **full name** is `<emitting plugin>.<event>`: `chat.message_posted`. Two plugins cannot clash on
a name. Declaring `[[events]]` for what a plugin emits is documentation (it appears with the plugin) and is
checked: an emitted event needs the capability `events::emit`.

## Sending an event to an outside system

An event can also be sent to an outside system by a **webhook**, if the plugin allows it and says which fields may leave:

```toml
[[events]]
name = "message_posted"
webhook = ["channel", "author"]   # only these fields of the payload are ever sent
```

An administrator then subscribes an address to `chat.message_posted`; see
[API tokens, record API and webhooks](api_and_webhooks.md#webhooks).

## Listening

```toml
[plugin]
dependencies = ["chat"]                  # another plugin's events: the emitter must be a dependency
capabilities = ["events::subscribe"]

[[events]]
name = "chat.message_posted"             # <emitting plugin>.<event>
direction = "listen"
handler = "on_message"                   # the function to run
# queue = "default"
# max_attempts = 3
```

```rhai
fn on_message(received) {
    // received = #{ event: "chat.message_posted", source: "chat", payload: #{ ... }, emitted_by: "users:u1", depth: 1 }
    log::info("new message in " + received.payload.channel);
    #{}
}
```

A plugin can also subscribe while it runs, with `events::subscribe("chat.message_posted", "on_message")`
and remove that with `events::unsubscribe("chat.message_posted")` (up to 50 added this way; ones declared in
`plugin.toml` cannot be changed while running). Rust: `events::subscribe`, `events::unsubscribe`,
and `events::Received` as the handler's input.

Listening to another plugin's events is a decision made when the plugin is installed: it must list the
emitter under `dependencies`, and a manifest that listens without that, without `events::subscribe`, or
that names a handler nowhere, is refused when it is loaded. Installing a plugin that depends on `chat` is
the consent to be told what `chat` announces. A plugin may always listen to its own events
(`<its own name>.<event>`), with no dependency.

## What happens when an event is emitted

1. Connected members of the organization are told (transient; no subscriber needed).
2. Every subscription to `<this plugin>.<event>` in the organization whose plugin is **installed and
   enabled** becomes a **background job** (see [the scheduler](scheduler.md)). Plugins that are not installed
   there, or are disabled, get nothing.
3. Each handler runs as the kernel, under *its own* plugin's capabilities and model grants, never as the
   person whose action caused the event (their id is in `emitted_by`). It is retried if it fails and
   delivered at least once, so write it to be safe to repeat.

The emitting call does not wait for handlers, and a failure to queue one does not undo the emit.

## Kernel `data.changed` (live UI)

After a successful `db::create`, `db::update`, or `db::delete` (including writes inside
`db::transaction` and nested child-row writes), the kernel publishes a transient SSE event:

- **plugin:** `aether`
- **event:** `data.changed`
- **payload:** `{ "model": "<model>", "op": "create"|"update"|"delete", "id": "<record id or null>" }`

This is not an `events::emit` plugin event: it does not require a capability, is not listed in
`[[events]]`, and does not enqueue plugin listeners. Connected org members receive it on the same
notification stream as other UI events (see [notifications](notifications.md)). Plugin pages with a
matching `model` (on `<page>` or any registered view — list, form, kanban, calendar) call
`PageState.refresh()` so those views reload without a full page reload. Forms skip the reload
while the user has unsaved edits.

## No endless loops

Every handler job carries `depth`: 1 for an event emitted by an ordinary request, one more for each
handler that emits another event in turn. An event emitted by a handler already **four** deep is shown to
browsers but not passed to plugins (logged as a warning), so two plugins that answer each other's events
cannot run for ever.

## Tables

`event_subscriptions` in every organization database (migration `021_event_subscriptions`), filled from the
catalog's `plugins.event_listeners` (core migration `026_plugin_event_listeners`) when a plugin is installed or
upgraded, plus the ones added while running.

## Events the kernel announces

The kernel itself announces a few events under the source `aether`. A plugin listens to them like any other event, but
needs no entry in `dependencies` (`[[events]] name = "aether.member_added"`, `direction = "listen"`, `handler = "..."`,
with the capability `events::subscribe`).

| Event | When | Payload |
|---|---|---|
| `aether.member_added` | A person joined the organization: an invite was accepted, or an existing account was invited or added | `{ user_id, email, org, extra, invited_by, invited_by_roles }` |

`extra` is whatever the inviter attached to the invite (`extra` in the member request, or in `org::invite`'s payload).
The kernel does not read it; the plugin that understands it acts on it. For example, the `company` plugin gives the new
person access to the companies listed in `extra.companies`. The handler runs as the kernel, in the background, and may
run twice for one person, so it must tolerate repeats.

`invited_by` is who asked (null when the kernel or a command line did) and `invited_by_roles` the roles they hold
everywhere, so a plugin can refuse to give more than the inviter could give. The `company` plugin does this: an
administrator may name any company, anyone else only companies they have access to themselves.
