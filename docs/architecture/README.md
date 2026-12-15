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
| [System health](system_health.md) | The desk page and API that show whether the database, scheduler, plugin runtime and cache are working |
| [Caching layer](cache.md) | Plugin-facing `cache::*`, Moka / Redis backends |
| [Logging](logging.md) | Process log level, stderr vs `[logging]` file under `app_dir`, CLI overrides |
| [Gaps roadmap](gaps_roadmap.md) | Index of the gaps, what is built of each, and the build order of the rest |
| [Build plan](build_plan.md) | The order in which the unbuilt proposals and gaps are implemented (proposal) |
| [Data isolation](data_isolation.md) | Who a plugin's records belong to (organization, a company, one person, every organization), where each is stored and how calls, jobs and caches keep them apart |
| [History](history.md) | Record versions, point-in-time reads, undo, restore, redaction, retention |
| [Uninstalling plugins](uninstall.md) | Uninstall keeping data, orphaned data, purge with backup, `on_uninstall` |
| [Audit chain](audit_chain.md) | Hash-chained, signed, verifiable audit trail |
| [API and webhooks](api_and_webhooks.md) | API tokens, the record API with generated OpenAPI and outgoing webhooks and inbound hooks (built) |
| [Import and export](import_export.md) | CSV and XLSX importer with dry run, upsert keys and undo; CSV and JSON export (built) |
| [Inbound mail](inbound_mail.md) | Email into records and chatter (mostly built) |
| [Auth hardening](auth_hardening.md) | Second factor, per-organization policy and step-up (built); passkeys, generic OIDC and SCIM (built) |
| [Field encryption](field_encryption.md) | Per-field encryption with customer-held keys (proposal) |
| [Sharing](sharing.md) | Share a record with a person or link, with expiry (proposal) |
| [Automation](automation.md) | Rules that act, assignment, repeats, approvals (proposal) |
| [Verification](verification.md) | Static checks, previews on a copy, upgrade pre-flight (proposal) |
| [Document generation](document_generation.md) | One facet that renders Typst and Word templates to PDF and DOCX; HTML and CSS later (proposal) |
| [Print](print.md) | Print buttons, batches, archiving and organization templates (proposal) |
| [Views and reports](views_reports.md) | Pivot, graph, gantt, map, tree; saved reports and snapshots |
| [Customization](customization.md) | Theme edits and saved views (built), per-organization overlays and sandboxed hooks (partly built) |
| [Federation](federation.md) | Signed, consented exchange between organizations (proposal) |
| [SurrealDB features](surrealdb_features.md) | SurrealDB 3.x and 4.0 features worth adopting, and what SurrealDB Earth is (proposal) |
| [Full-text search](fulltext_search.md) | Ranked word search on model fields: index and `search` filter (built); relevance order, list search, highlights (design, 0.6.0) |
| [Vector search](vector_search.md) | An HNSW index per embedding model for `ai::search` (design, 0.6.0) |
| [Count index](count_index.md) | Instant counts for unconditioned `count()` queries (design, 0.6.0) |
| [Realtime](realtime.md) | WebSocket with topics, presence and typing for chat-like apps |
| [Kernel improvements](kernel_improvements.md) | Review of the kernel and the work to do, in build order (partly built) |
| [Custom pages](custom_pages.md) | Panes, live data and plugin layouts (partly built) |
| [Universal document viewer](document_viewer.md) | One viewer for every file, plugin viewers in sandboxed JavaScript (partly built) |
| [Guided tours](guided_tours.md) | Plugin-declared walkthroughs, with optional video steps, shown on first visit and remembered per person (proposal) |
| [Manuals and glossary](manuals.md) | End-user manuals and glossary terms tied to pages, a manual icon in every top bar, and a built-in /manuals page, gated by page access (built; author guide: [plugin/manuals.md](../plugin/manuals.md)) |
