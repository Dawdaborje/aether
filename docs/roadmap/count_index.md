---
title: "Count index: instant record counts"
description: "How the kernel counts records today, and the design for 0.6.0: a count index on model tables used when a count has no condition."
section: roadmap
status: stable
order: 473
---
# Count index (design for 0.6.0)

**Status: built 2026-12-24.** Every model table has the index; an organization gets it for the models it has when the
plugin is next upgraded. There is no `"count_index": false`: measured on SurrealDB 4.0.2, one write took 2.95 ms with it
and 2.84 without, and 16 writers at once lost no count. Counting 40 000 records went from 18 ms to 0.1 ms, also when the
table is named with `type::table($t)`. No kernel table got one: only `webhook_subscriptions` is counted without a
condition, and it is small. The design below is kept for its reasons. `db::count` and
`db::search` keep their payloads and answers; only how the kernel gets some counts changes.

## Built today

- `db::count` (`kernel/host/db.rs`, `db_count`) runs
  `SELECT count() AS n FROM <table> [WHERE <filter and rule conditions>] GROUP ALL`. The result is cached by Mantle
  per query, and concurrent identical counts wait for one database call.
- `db::search` is `db::find` plus `db::count` with the same filter, for list pages that show a total.
- The aggregate query (`data_model/query.rs`, `Agg::Count`) counts per group for views and reports.
- Kernel code counts its own tables too: `count()` appears in about 70 source files (views, scheduler, themes,
  catalog and others).
- No table has a `COUNT` index. Every count reads every matching row once; Mantle saves the repeats, not the first.

## What a count index can do

SurrealDB 3.0+ keeps a running total for `DEFINE INDEX … COUNT` and answers `SELECT count() FROM <table> GROUP ALL`
from it without reading rows. It helps only when the query has **no condition** (or exactly the condition the index
was defined with). Most counts in Aether carry the caller's rule conditions or a list filter, and those gain
nothing. So the design is narrow on purpose.

## Design for 0.6.0

### 1. A count index on every model table

Applying a model also defines

```sql
DEFINE INDEX OVERWRITE cx_<table> ON TABLE <table> COUNT;
```

From 4.0 a `DEFINE INDEX` takes one kind only, so this is its own index next to the field indexes. Removing a model
removes it with the table. A model may opt out with `"count_index": false` (for a table written very often, if
measurement shows the counter slows writes).

### 2. When the kernel uses it

`db_count` already builds the condition before it queries. When that condition is empty (no filter, and the
caller's rules on the model add none), the query is plain
`SELECT count() FROM <table> GROUP ALL` and the database answers from the index. Nothing else changes: with a
condition, the query is the same as today and reads rows.

Mantle keeps caching both. The gain is the first count of a large table, and list pages and dashboards opened by
people who see everything.

### 3. Kernel tables

Kernel tables that grow without bound and are counted without a condition get the same index in an org migration.
Candidates to check first: the audit log, chatter, the job queue and `record_versions`. A table counted only with a
condition gets none; the list is fixed when building, from the queries, not here.

## Not in 0.6.0

- **Counts with a fixed condition** (`"counts": [{ "when": { "status": "open" } }]` on a model, matched against the
  filter). A count index with a condition answers only the exact condition it was defined with, and rule conditions
  differ per person, so few real counts would match. Revisit if measurements show a hot count that fits.
- Per-group counts (reports); the index does not serve `GROUP BY`.

## Where it lands in the code

| Part | Place |
|---|---|
| `cx_` index with the model, `count_index` | `facets/core_base/src/data_model/apply.rs`, `definition.rs` |
| Plain query when there is no condition | `facets/kernel/src/kernel/host/db.rs` (`db_count`) |
| Kernel tables | `migrations/org/` (new file) |

## Tests to add

- Applying a model defines `cx_<table>`; `"count_index": false` leaves it out; an unchanged model is still a no-op.
- `db_count` with no filter and no rule condition sends the plain query; with either, today's query.
- The count from the index equals a full count after creates, deletes and a restore (database test).

## Open questions

- The write cost of the counter on a table with many writes per second: measure before turning it on for every
  model.
- Check against SurrealDB 4.0 that a `COUNT` index is used for `count() … GROUP ALL` with `type::table($t)` (how
  `db_count` names the table), not only for a literal table name.
