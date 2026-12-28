---
title: "SurrealDB features worth using"
description: "Which SurrealDB 3.x and 4.0 features Aether uses since 0.6.0, which others are worth adopting, and what SurrealDB Earth is."
section: roadmap
status: proposal
order: 470
---
# SurrealDB features worth using

**Status: the full-text, vector and count indexes are built (2026-12-24, for 0.6.0). Everything else here is a proposal.**
Aether uses the `surrealdb` 4.0.2 crate. This page was written on 2026-12-14 from the code and SurrealDB's published
pages, and brought up to date on 2026-12-25. The three built indexes were measured; their pages have the numbers. Nothing
else was benchmarked. The 4.0 release notes page could not be fetched, so version tags come from the `DEFINE INDEX`
reference (read in full on 2026-12-15): count index 3.0, DiskANN 3.1, spatial index 4.0, `OVERWRITE` behaviour 4.0.
`search::rrf()` is not on that page.

## Built in 0.6.0

| Feature | What Aether does with it | Left out |
|---|---|---|
| Full-text index (`FULLTEXT ANALYZER … BM25`, 3.0+) | `"index": "fulltext"` finds whole words, `"fulltext_partial"` also the beginning of a word. The `search` filter and `"order": "relevance"` use both; list search and record pickers use `fulltext_partial`. See [Full-text search](fulltext_search.md) | Highlights. Text from the middle of a word is not found: use `like` |
| Vector index (`HNSW`) | `ai::search` finds the nearest texts through one table for each embedding model and vector size. See [Vector search](vector_search.md) | `DISKANN` (3.1), for collections too large for memory |
| Count index (`DEFINE INDEX … COUNT`, 3.0+) | Every model table has one, so `db::count` without a filter is instant. See [Count index](count_index.md) | Counts with a filter or a record rule still read the records |

What the open questions came to:

- **Permissions.** The kernel's conditions are in the same query as the search, so pages do not come back short.
- **Who declares the indexes.** The model does, field by field. The count index is added to every model.
- **One index type per statement.** A field has one `index`, so a field with a full-text index has no plain one.
- **One vector index per embedding model.** Changing the provider or model starts a new table; texts are embedded again
  when the plugin indexes them again.

## Worth adopting

| Feature | Today | Gain | Catch |
|---|---|---|---|
| Hybrid ranking (`search::rrf()`, 3.0+) | None. The two indexes it needs are built | One ranking from words and meaning; may replace the OpenSearch phase of [Deduplication](deduplication.md) | Has no release yet. Check first that the function exists in 4.0.2 |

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
