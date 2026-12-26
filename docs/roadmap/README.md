---
title: "Roadmap"
description: "What is planned or designed but not built, or only partly built: build order, gaps and proposals."
section: roadmap
status: stable
order: 10
---
# Roadmap

Plans and designs for work that is not built, or only partly built. Do not write plugins that depend on anything
here unless its page says that part is built. What exists is described in [Architecture](../architecture/README.md).

**Start with [Road to 1.0](road_to_1_0.md)**: which release each piece belongs to.

| Release | In one line |
|---|---|
| 0.6.0 | Finish what is open: approvals, sign-up, setup contract, search and count indexes, repeats |
| 0.7.0 | Printed documents, share links, backup and restore, fast line entry |
| 0.8.0 | Preview, safe upgrades, extension points, own fields, an assistant that acts after you confirm |
| 0.9.0 | Other people's plugins, publishing, plans and licences, guided tours |
| 1.0.0 | No new features: freeze, security review, speed, upgrade tests |

| Doc | What it covers |
|---|---|
| [Gaps roadmap](gaps_roadmap.md) | Index of the gaps and what is built of each |
| [Road to 1.0](road_to_1_0.md) | The releases from 0.6.0 to 1.0.0 and when each is done (proposal) |
| [Build plan](build_plan.md) | Size, dependencies and exit test of each unbuilt item (proposal) |
| [Field encryption](field_encryption.md) | Per-field encryption with customer-held keys (proposal) |
| [Sharing](sharing.md) | Share a record with a person or link, with expiry (proposal) |
| [Verification](verification.md) | Static checks, previews on a copy, upgrade pre-flight (proposal) |
| [Document generation](document_generation.md) | One facet that renders Typst and Word templates to PDF and DOCX; HTML and CSS later (proposal) |
| [Print](print.md) | Print buttons, batches, archiving and organization templates (proposal) |
| [Federation](federation.md) | Signed, consented exchange between organizations (proposal) |
| [SurrealDB features](surrealdb_features.md) | SurrealDB 3.x and 4.0 features Aether uses, others worth adopting (proposal), and what SurrealDB Earth is |
| [Full-text search](fulltext_search.md) | Ranked word search on model fields: index and `search` filter (built); relevance order, list search, highlights (design, 0.6.0) |
| [Vector search](vector_search.md) | An HNSW index per embedding model for `ai::search` (design, 0.6.0) |
| [Count index](count_index.md) | Instant counts for unconditioned `count()` queries (design, 0.6.0) |
| [Kernel improvements](kernel_improvements.md) | Review of the kernel and the work to do, in build order (partly built) |
| [Guided tours](guided_tours.md) | Plugin-declared walkthroughs, with optional video steps, shown on first visit and remembered per person (proposal) |
| [Deduplication](deduplication.md) | Finding records that are the same thing (proposal) |
| [Streaming AI results](ai-streaming.md) | Streaming to jobs and pages (plan; part 1 built) |
