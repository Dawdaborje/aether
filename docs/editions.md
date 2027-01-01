---
title: "Open source and Enterprise"
description: "Compare Aether with Aether Enterprise."
section: guide
status: stable
order: 35
---
# Open source and Enterprise

Aether comes in two editions. They share the same kernel, plugins, bridges and web app, and a plugin written for one runs on the other. What differs is **how many organizations one installation serves** and **who runs it**.

|  | **Aether** (open source) | **Aether Enterprise** |
|---|---|---|
| **Hosting** | You run it yourself, on your own server or container | Hosted in the cloud for you |
| **Maintenance** | You install upgrades, watch the logs and look after the database | Done for you: the service is kept running and up to date |
| **Organizations per installation** | One | Many (multi-tenancy) |
| **Data isolation between organizations** | Not needed: one organization | Each organization gets its own SurrealDB database; the kernel scopes every query |
| **Organization hierarchy** | n/a | Organizations can have a parent; overlays pass down by export and import |
| **Creating, disabling and deleting organizations** | Refused (`409`) | Supported, in the web app, the API and `aether --create-org` |
| **Organization switcher** | Hidden | Shown to people who belong to more than one organization |
| **How an organization is found** | Always the one organization | `[tenancy] org_resolution`: `subdomain`, `path` or `header` |
| **Different plugins per company** | Run separate installations | Run separate organizations |
| **Kernel, plugins, capabilities, sandboxing** | Yes | Yes |
| **Bridges (Stripe, Paystack, Resend, S3 and more)** | Yes | Yes |
| **Second factor, passkeys, OpenID Connect, SCIM, audit chain** | Yes | Yes |
| **Release version** | 0.5.0 | 0.5.0 |
| **License** | [AGPL-3.0](https://github.com/Dawdaborje/aether) | Hosted service |
| **Support** | Community, through [GitHub issues](https://github.com/Dawdaborje/aether/issues) | Maintenance included with the service |

## Which one should I pick?

**Choose the open-source edition** if one organization is all you need, you want to read and change the source, and you are happy to run the server yourself. Start with the [Quick Start](./get_started.md).

**Choose Aether Enterprise** if you serve several organizations (your own companies, or your customers), or you would rather not run and upgrade the server at all. You get the same platform, with the hosting and maintenance taken off your hands.

## What stays the same

- The plugin API, capabilities and the XML page language. Plugins you build against the open-source edition work on Enterprise.
- The security model: every call is checked against the capabilities a plugin declared, and the audit trail is kept either way.
- The documentation. Pages that only apply to several organizations say so, for example [Organizations](./architecture/organizations.md) and [Data isolation](./architecture/data_isolation.md).

> In the open-source edition, setting `[tenancy] mode = "multi"` is rejected with a message that it is an Enterprise feature.
