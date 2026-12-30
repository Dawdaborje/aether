---
title: "Architecture Overview"
description: "How the SvelteKit frontend, the Rust kernel, the WebAssembly plugin host and SurrealDB fit together, with links to every architecture topic."
section: architecture
status: stable
order: 10
---
## Architecture Overview

![Aether Architecture Overview](./architecture-overview.svg)

## Topics

These pages document the kernel and the platform features plugins build on. What a single plugin or suite does (its models, roles, roadmap) is documented in that plugin's own `docs/` folder under `plugins/`.

| Doc | What it covers |
|---|---|
| [Mantle](mantle.md) | Working-set cache engine: labels, heat, warm-set tiers, desk inspector |
| [System health](system_health.md) | The desk page and API that show whether the database, scheduler, plugin runtime and cache are working, and the figures of every request |
| [Caching layer](cache.md) | Plugin-facing `cache::*`, Moka / Redis backends |
| [Logging](logging.md) | Process log level, stderr vs `[logging]` file under `app_dir`, CLI overrides |
| [Data isolation](data_isolation.md) | Who a plugin's records belong to (organization, a company, one person, every organization), where each is stored and how calls, jobs and caches keep them apart |
| [History](history.md) | Record versions, point-in-time reads, undo, restore, redaction, retention |
| [Uninstalling plugins](uninstall.md) | Uninstall keeping data, orphaned data, purge with backup, `on_uninstall` |
| [Audit chain](audit_chain.md) | Hash-chained, signed, verifiable audit trail |
| [API and webhooks](api_and_webhooks.md) | API tokens, the record API with generated OpenAPI and outgoing webhooks and inbound hooks (built) |
| [Import and export](import_export.md) | CSV and XLSX importer with dry run, upsert keys and undo; CSV, JSON and PDF export (built) |
| [Document generation](document_generation.md) | PDFs from Typst templates, and tables of any length (built for PDF) |
| [Aether Edge](edge.md) | Scripts, devices and logins for the program near an organization's devices (Aether's side built) |
| [Inbound mail](inbound_mail.md) | Email into records and chatter (mostly built) |
| [Auth hardening](auth_hardening.md) | Second factor, per-organization policy and step-up (built); passkeys, generic OIDC and SCIM (built) |
| [Automation](automation.md) | Rules that act, assignment, schedules, notifications and message templates, approvals (built); repeats (not yet) |
| [Approvals](approvals.md) | Workflow moves that wait for approvers: steps, quorum, delegation, deadlines, separation of duties |
| [Views and reports](views_reports.md) | Pivot, graph, gantt, map, tree; saved reports and snapshots |
| [Customization](customization.md) | Theme edits and saved views (built), per-organization overlays and sandboxed hooks (partly built) |
| [Realtime](realtime.md) | WebSocket with topics, presence and typing for chat-like apps |
| [Custom pages](custom_pages.md) | Panes, live data and plugin layouts (partly built) |
| [Universal document viewer](document_viewer.md) | One viewer for every file, plugin viewers in sandboxed JavaScript (partly built) |
| [Manuals and glossary](manuals.md) | End-user manuals and glossary terms tied to pages, a manual icon in every top bar, and a built-in /manuals page, gated by page access (built; author guide: [plugin/manuals.md](../plugin/manuals.md)) |

Work that is planned or only designed is in the [roadmap](../roadmap/README.md).
