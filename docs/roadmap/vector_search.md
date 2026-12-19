---
title: "Vector search: an index for AI search by meaning"
description: "How ai::search scores every stored chunk today, and the design for 0.6.0: one HNSW-indexed table per embedding model, filtering, migration and limits."
section: roadmap
status: proposal
order: 472
---
# Vector search (design for 0.6.0)

**Status: design, not built yet. Planned for 0.6.0.** Do not write plugins that depend on anything on this page
beyond what [AI](../architecture/ai.md) describes as built. `ai::index`, `ai::search` and `ai::forget` keep their payloads; only how
the kernel stores and finds vectors changes.

## Built today

- `ai::index` cuts text into pieces of about 1 KB, embeds them and inserts rows into `ai_chunk`
  (`kernel/host/ai.rs`): `plugin`, `source`, `ord`, `text`, `model`, `embedding` (`array<float>`). The table comes
  from `migrations/org/032_ai_chunks.surql`; its only index is `ai_chunk_source` on `plugin, source`.
- `ai::search` embeds the question and runs

  ```sql
  SELECT source, ord, text, vector::similarity::cosine(embedding, $vector) AS score FROM ai_chunk
  WHERE plugin = $plugin AND model = $model [AND string::starts_with(source, $prefix)]
  ORDER BY score DESC LIMIT $k;
  ```

  `k` is 1 to 10. There is no vector index: every chunk of the plugin and model is scored, so a search gets
  slower in proportion to what the plugin has indexed.
- Model records have no vector fields; only `ai_chunk` holds vectors.

## Design for 0.6.0

### 1. One table per embedding model

An `HNSW` index fixes the vector size (`DIMENSION`), and two embedding models' vectors do not compare anyway.
So each embedding model gets its own table instead of sharing `ai_chunk`:

- `ai_space` (one row per model): `model`, `provider`, `dimension`, `table` (`ai_vec_<8 hex of sha256(provider/model)>`),
  `date_created`.
- `ai_vec_<hash>`: the same fields as `ai_chunk` today, plus an index

  ```sql
  DEFINE INDEX OVERWRITE ix_embedding ON TABLE ai_vec_<hash> FIELDS embedding
      HNSW DIMENSION <n> DIST COSINE;
  ```

  and `ix_source` on `plugin, source` as today.

The first `ai::index` with a model the organization has not used creates the row in `ai_space` and the table, in
one transaction, taking `dimension` from the first vector. A later vector of a different length is refused
(`the embedding model returned N values, this space has M`), which also catches a provider that changed a model
under the same name.

### 2. Search

```sql
SELECT source, ord, text, vector::distance::knn() AS distance FROM ai_vec_<hash>
WHERE embedding <|$fetch, 40|> $vector AND plugin = $plugin [AND string::starts_with(source, $prefix)]
ORDER BY distance;
```

The answer keeps `score` (`1 - distance`) so callers see no change. HNSW finds the nearest `$fetch` vectors
first and the other conditions filter after, so the plugin and prefix conditions can leave fewer than `k` rows.
The kernel asks for `$fetch = k × 8` (at most 200); when fewer than `k` rows remain, it runs today's exact scan on
that plugin's rows instead. The exact scan is also used while the table holds fewer than 1 000 rows, where it is
as fast and exact.

Results are approximate. The page on [AI](../architecture/ai.md) will say so.

### 3. Forget and re-index

`ai::forget` and a re-index delete by `plugin, source` in the model's table, as today. Changing
`ai.embed_model` does not move old vectors: searches use the space of the current model, as they already do through
the `model` filter. A CLI command `aether --ai-drop-space <model>` removes a space no longer used.

### 4. Migration

An org migration copies `ai_chunk` into spaces: group rows by `model`, take the dimension from the first row's
`embedding` length, create the space, copy the rows, then remove `ai_chunk`. Rows whose length differs from their
group's are dropped and counted in the log. No text is re-embedded.

### 5. DiskANN

`HNSW` keeps its graph in memory. For organizations with millions of chunks `DISKANN` (SurrealDB 3.1+) keeps it on
disk. 0.6.0 ships HNSW only; the index kind is one constant in `ai.rs` so DiskANN can follow once measured.

## Not in 0.6.0

- **Vector fields on models** (`{"type": "vector", "dimension": 768}` with a `similar` filter). Model records are
  filtered by rules, and a nearest-neighbour search that filters afterwards returns short pages; that needs its own
  design (see [Full-text search](fulltext_search.md) for how word search avoids it).
- **Hybrid ranking** (`search::rrf()`, word and meaning together). It needs this page and
  [Full-text search](fulltext_search.md) first, and `search::rrf()` still has to be checked against the 4.0 docs.

## Where it lands in the code

| Part | Place |
|---|---|
| Spaces, index, search, forget | `facets/kernel/src/kernel/host/ai.rs` |
| `ai_space` table, migration from `ai_chunk` | `migrations/org/` (new file) |
| Drop a space | `aether/src/cli/` |

## Tests to add

- The first index of a model creates its space; a vector of another length is refused.
- Two plugins' chunks in one space never appear in each other's results.
- A search that the plugin filter empties falls back to the exact scan and still returns `k` rows.
- The migration copies rows per model and drops `ai_chunk`.

## Open questions

- `$fetch = k × 8` and `EFC`/`M` defaults: measure on a real set before fixing them.
- Should a space table be per plugin too (`ai_vec_<hash>_<plugin>`)? It removes the short-results problem at the
  cost of many tables. (Proposed: no, until measured.)
- Check that SurrealDB 4.0 applies the `plugin = $plugin` condition after the KNN operator as assumed here.
