---
title: "SurrealDB features worth using"
description: "What SurrealDB 3.x and 4.0 offer that Aether does not use yet, which of it is worth adopting, and what SurrealDB Earth is."
section: roadmap
status: proposal
order: 470
---
# SurrealDB features worth using

**Status: proposal. Nothing here is built.** Aether uses the `surrealdb` 4.0.2 crate. This page was written on
2026-12-14 from the code and SurrealDB's published pages; the code references were re-checked on 2026-12-15.
Nothing was benchmarked. The 4.0 release notes page could not be fetched, so version tags come from the
`DEFINE INDEX` reference (read in full on 2026-12-15): count index 3.0, DiskANN 3.1, spatial index 4.0, `OVERWRITE`
behaviour 4.0. `search::rrf()` is not on that page.

## Worth adopting

| # | Feature | Today | Gain | Catch |
|---|---|---|---|---|
| 1 | Full-text index (`FULLTEXT ANALYZER … BM25`, 3.0+) | Built in part: `"index": "fulltext"` and the `search` filter. List search (`q`) and record pickers still use substring matching, which no index serves. Rest: [Full-text search](fulltext_search.md) (0.6.0) | Faster search on large tables, ranking, highlighting | Matches words, not any substring. Part-word search needs an n-gram analyzer. |
| 2 | Vector index (`HNSW`; `DISKANN` from 3.1) | AI search scores every stored chunk (`kernel/host/ai.rs`). Design: [Vector search](vector_search.md) (0.6.0) | Search by meaning stays fast as data grows | The vector size is fixed per index and providers differ. Results are approximate; test with the `plugin` filter. |
| 3 | Hybrid ranking (`search::rrf()`, 3.0+) | None | One ranking from 1 and 2; may replace the OpenSearch phase of [Deduplication](deduplication.md) | Needs 1 and 2. |
| 4 | Count index (`DEFINE INDEX … COUNT`, 3.0+) | Many `count() … GROUP ALL` queries. Design: [Count index](count_index.md) (0.6.0) | Instant counts for a whole table or a fixed condition | The query must match the index condition exactly, so counts filtered by rules or parameters gain little. |

Start with 1: every list and record picker benefits. 1, 2 and 4 have their own design pages, planned for 0.6.0.

## Open questions for 1–3

- **Permissions.** Results from an index come back before the kernel's permission and rule filters. Ranking and
  `LIMIT` would then count rows the user may not see, so pages can come back short. Fetch extra and filter, or
  push the permission condition into the query; decide before building.
- **Who declares the indexes.** Models come from plugin manifests, so a full-text index per searchable field has to
  be declared there (or derived from a field flag) and created with the model, like other indexes.
- **One index type per statement.** From 4.0 a `DEFINE INDEX` takes only one of `UNIQUE`, `COUNT`, `FULLTEXT`,
  `HNSW`, `DISKANN`, `SPATIAL`; a field that needs two kinds needs two indexes.
- **One vector index per embedding model.** The vector size is fixed per index, so changing provider means a new
  index and re-embedding the chunks in `ai_chunk`.

## Worth it with the related feature

| Feature | When |
|---|---|
| Change feeds | A possible source of write triggers for [Automation](../architecture/automation.md). Compare with its outbox design first. |
| Client-side transactions (3.0+) | Could replace some hand-built `BEGIN … COMMIT` strings. A cleanup, not a new ability. |
| Spatial index (4.0; ordering by distance needs 4.1) | With the `map` view in [Views and reports](../architecture/views_reports.md). |

## Not for Aether

`DEFINE API`, file buckets and Surrealism (WebAssembly extensions inside the database) would each be a second path
beside the kernel's permission checks, audit and storage.

## Already gained on 4.0

Model upgrades use `DEFINE INDEX OVERWRITE`, which on 4.0 rebuilds an index only when its definition changes or the
index is not ready.

## What SurrealDB Earth is

SurrealDB's serverless hosting, running on Cloudflare. You create a database and connect to it; there are no
servers or instance sizes to choose, it stops when idle and is billed by use. It is a way to *host* SurrealDB, not
a feature of the crate.

- **Status:** beta according to its documentation; features, limits and prices can change.
- **Connect:** WebSocket or HTTP, and the PostgreSQL and MySQL protocols. The pages do not mention the Rust SDK.
- **Not available yet:** change feeds, WebAssembly extensions, JavaScript functions, reliable file buckets.
  Live queries and transactions are supported. The pages say nothing about HNSW or DiskANN.
- **Operations:** no snapshots or backup schedule (export yourself), no metrics or logs.
- **Data residency:** worldwide, EU or US, chosen at creation. SurrealDB says this is placement, not a compliance
  control.
- **Price:** a free monthly allowance, after which instances pause until next month; Pro was announced at $15 a
  month at launch. Pro has no spending limit yet.

For Aether: it could suit a demo or a trial installation. Do not rely on it for customer data while it is in beta
and has no backups. Nobody has run Aether against it.

## Sources

- [SurrealDB 3.0 release notes](https://surrealdb.com/releases/3.0)
- [SurrealDB 3.1: DiskANN](https://surrealdb.com/blog/surrealdb-3-1-stability-diskann-and-a-new-release-process)
- [`DEFINE INDEX`](https://surrealdb.com/docs/reference/query-language/statements/define/indexes)
- [Hybrid search](https://surrealdb.com/docs/learn/data-models/vector-search/hybrid-search)
- [SurrealDB Earth](https://surrealdb.com/docs/operate/instances/earth)
