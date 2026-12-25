---
title: "Full-text search: ranked word search on model fields"
description: "What the fulltext field index does today, and the design for 0.6.0: relevance order, list search and record pickers on the index, highlights and part-word search."
section: roadmap
status: stable
order: 471
---
# Full-text search (design for 0.6.0)

**Status: built 2026-12-24, except highlights. How to use it: [Queries](../architecture/queries.md) and
[Models](../architecture/models.md).** The design below is kept for its reasons. Where it was built differently:

- Part-word search is its own index kind, `"index": "fulltext_partial"`, not an option of `fulltext`.
- `q` in `db::search` and record pickers use word search only on `fulltext_partial` fields. A plain word index does
  not serve somebody who is still typing: "inv" would stop finding "invoice".
- Relevance adds up the scores of all `search` terms instead of taking the first.
- A part-word index finds nothing when the query holds a piece it does not store (`-`, one letter), so the kernel leaves
  those out, and uses `like` when nothing remains.
- Highlights are not built: no screen shows them, and they need existing indexes to be rebuilt.

Measured on SurrealDB 4.0.2 with 12 000 records of about 46 words: the index is used together with the kernel's own
conditions, also for an `OR` of two indexed fields. An `OR` with a field that has no index reads the whole table, as
before. One write took 2.8 ms without an index, 3.2 with `fulltext` on the title, 3.5 on title and text, and 3.4 and 4.5
with `fulltext_partial`. Filling an empty table in bulk was about 8 times slower with two part-word indexes.

## Built today

- A field can declare `"index": "fulltext"` (`IndexKind::Fulltext`, `data_model/definition.rs`), for `string` and
  `text` fields. Applying the model defines one shared analyzer and a BM25 index
  (`data_model/apply.rs`, `statements`):

  ```sql
  DEFINE ANALYZER IF NOT EXISTS aether_text TOKENIZERS class FILTERS lowercase, ascii;
  DEFINE INDEX OVERWRITE ix_<field> ON TABLE <table> FIELDS <field> FULLTEXT ANALYZER aether_text BM25;
  ```

- The `search` filter operator (`data_model/query.rs`, `Op::Search`) compiles
  `{ "title": { "search": "invoice march" } }` to `title @@ $value`, bound. It matches whole words, ignoring case
  and accents. A field without the index is refused before the query runs.
- `search` terms combine with every other filter term and with the kernel's rule and permission conditions in the
  same `WHERE`, so `LIMIT` and `count()` only see rows the caller may read.

Not done: results are **not** ordered by relevance; `q` in `db::search`, the list search box and record pickers still
use `like` (`string::contains(string::lowercase(…))`), which no index can serve; there are no highlights and no
part-word matching.

## Design for 0.6.0

### 1. Relevance order

A query whose filter holds a `search` term may ask for `"order": "relevance"`. The compiler numbers the term's
operator (`title @1@ $value`) and orders by `search::score(1) DESC`, then by the model's default sort to keep pages
stable. Only one `search` term can drive the order; with several, the first one in the filter does, and the others
still filter. `"order": "relevance"` without a `search` term is an error. It is never the default, so existing
queries do not change.

### 2. `q` uses the index where there is one

`expand_search_filter` (`kernel/host/db.rs`) turns `q` over `fields` into an `or` of `like` terms. In 0.6.0 each
field with a fulltext index gets a `search` term instead, the others keep `like`. When every field in `fields` is
indexed, `db::search` orders by relevance unless the request names an `order`. The list search box goes through this path. Record pickers
(`record_titles_api.rs`) match in the API today; they move to the same compiled filter. Both then get faster and
ranked without changes to plugins: a plugin opts in by adding the index to the fields it searches.

`like` and `search` give different matches ("inv" finds "invoice" with `like`, not with `search`). The list page
shows nothing new for this; part-word search (4) closes most of the gap.

### 3. Highlights

`db::find` and `db::search` take `"highlight": ["title"]`. For each named field that has a `search` term, a row
gains `_highlight.<field>` from `search::highlight('<mark>', '</mark>', n)`. The web UI renders only `<mark>`
from it and escapes the rest. Highlights are not cached by Mantle (they depend on the words searched).

### 4. Part-word search

`"index": "fulltext"` keeps today's analyzer. A second form,
`"index": { "kind": "fulltext", "partial": true }`, uses a second shared analyzer with an `edgengram(2, 10)` filter
(`aether_text_prefix`), so "inv" matches "invoice". Prefix indexes are larger and slower to write; the model
author chooses per field.

### 5. Changing the analyzer

The analyzers are defined `IF NOT EXISTS`, so changing their definition later would not reach existing
databases. Any change gets a new analyzer name (`aether_text_v2`) and a model-apply step that redefines the
indexes that use it, which rebuilds them. Per-language stemming (`snowball(...)`) is left out: an organization
mixes languages in one field, and a wrong stemmer gives worse results than none.

## Where it lands in the code

| Part | Place |
|---|---|
| `relevance` order, `@n@` numbering, `search::score` | `facets/core_base/src/data_model/query.rs` |
| `q` to `search`, `highlight` | `facets/kernel/src/kernel/host/db.rs` (`expand_search_filter`, `db_find`, `db_search`) |
| Record pickers | `facets/core_api/src/record_titles_api.rs` |
| `partial`, second analyzer | `data_model/definition.rs` (`IndexKind`), `data_model/apply.rs` (`statements`) |
| Highlight rendering | `web/` list and picker components |

## Tests to add

- `relevance` orders by score and refuses a filter with no `search` term.
- `q` over an indexed field compiles to `@@`, over an unindexed one to `like`; a mixed list gives an `or` of both.
- A row the rules hide never appears, also in the first page of a relevance-ordered search (database test).
- `partial` matches a prefix; plain `fulltext` does not.
- Highlights escape everything except `<mark>`.

## Open questions

- Should `q` switch to `search` silently when a field gains the index, or only when the plugin asks? (Proposed:
  silently; the index is the opt-in.)
- Check against SurrealDB 4.0 that `@n@`, `search::score` and `search::highlight` work with `OR` across fields and
  with the kernel's extra `WHERE` terms, and that the planner still uses the index there.
- Edge n-gram sizes (2 to 10) and the write cost on a large `text` field: measure before fixing them.
