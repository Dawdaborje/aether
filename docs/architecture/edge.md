---
title: Aether Edge
description: Aether's side of the program near an organization's devices - what a plugin declares in [edge], the two addresses and the secret.
section: architecture
status: stable
order: 220
---

# Aether Edge

Aether Edge is a separate program that runs near an organization's devices, on the Aether server or on one of its own. It answers the
logins of devices (RADIUS), keeps their tunnels, and runs plugins' scripts on them. It knows no plugin: everything it does for one
stands in the plugin's `[edge]` section. This page is Aether's side; the program has its own manual.

## What a plugin declares

```toml
[edge]
state  = "edge_state"     # gives the devices, and the tasks to run on them
done   = "edge_done"      # gets the results
login  = "radius"         # gets the logins and usage records of the devices
script = "edge.rhai"      # code that talks to a device
ports  = ["tcp:8728"]     # the only ports that script may open, on the device it was given
```

All keys are optional; `state` and `done` go together. A plugin's tasks may run its own script and those of plugins in its `dependencies` or
`optional_dependencies`, so a driver can ship only the script. The script must end in `.rhai` and is compiled when the plugin is loaded or checked.
It never runs in Aether.

**Scripts are signed.** The signature is the file `<script>.sig` beside the script. Aether passes it on and does not judge it: the edge checks it,
with public keys Aether cannot change, so someone who took over Aether still cannot run code on devices. *Settings > Edge* warns when a
script has no signature.

## What the edge calls

Both addresses take JSON (at most 1 MiB) and need the header `x-aether-edge` with the organization's secret.

| Address | Does |
|---|---|
| `POST /api/edge/<organization>/sync` | `{ "have": ["<hash>"] }` gives `{ "plugins": [...] }`, one entry for each enabled plugin with `[edge]` |
| `POST /api/edge/<organization>/call/<plugin>/login` or `/done` | Calls the function the plugin named there, and answers what it returns. Anything else, or a plugin that is gone, is `410` |

An entry of `sync`:

| Key | Holds |
|---|---|
| `plugin`, `version`, `login` | Who it is, and whether it takes logins |
| `uses` | The plugins whose scripts its tasks may run |
| `hash`, `ports` | Its script: SHA-256 of signature, a zero byte and script |
| `script`, `signature` | Only when the edge does not `have` that hash |
| `state` | What the plugin's `state` function returned |
| `error` | Instead of `state` when that function failed. The other plugins are not affected, and the edge keeps what it had |

The functions get `{ hook, body, received_at, remote_ip }`, the main keys of an [inbound hook](api_and_webhooks.md), and run as the kernel with the
plugin's own capabilities (`edge:<plugin>.<state, login or done>` in the audit log).

## The secret

An administrator makes it under *Settings > Edge*. It works like the secret of an inbound hook: shown once, stored encrypted, replaceable while the old one
works for 24 hours, and the edge can be switched off at once. Without a secret, or for an organization that does not exist, the addresses answer
`404`. Only refused calls count against the request limit. The routes look at no cookies and have no CSRF check.

It is kept in `inbound_hooks` under the name `@edge`, which no plugin can have. `GET /api/ui/edge` lists the plugins that use the edge;
`/api/ui/inbound/@edge` manages the secret.
