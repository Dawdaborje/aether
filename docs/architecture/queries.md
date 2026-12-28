---
title: "Queries: filters, counts and aggregates"
description: "Plugins never write SurrealQL. db::find, db::count, db::aggregate and db::search take a filter, and data_model/query.rs is the only place that turns it into a WHERE clause."
section: architecture
status: stable
order: 360
---
# Queries: filters, counts and aggregates

Plugins never write SurrealQL. `db::find`, `db::count`, `db::aggregate` and `db::search` take a
**filter**, and `data_model/query.rs` is the only place that turns it into a `WHERE` clause. Field
names are looked up in the model (and replaced by their stored ids); values are always bound, never
spliced in.

```json
{ "status": "active", "salary": { "gte": 1000, "lt": 5000 },
  "or": [ { "dept": "hr" }, { "dept": { "in": ["it", "ops"] } } ],
  "not": { "manager": { "null": true } } }
```

* `"field": value` is an equality; `"field": { op: value, … }` takes `eq ne gt gte lt lte in nin like nlike starts ends between null under search`.
  `like` is a case-insensitive substring; `nlike` is its opposite, and `starts` / `ends` test the beginning or end of the text
  (also case-insensitive). `between: [low, high]` is `gte low` and `lte high`, both ends included, on numbers and dates. `null: true` means the field is empty, `false` that it has a value.
  `nin` is also true for a record where the field is empty.
* `search` is a word search on a field with a `"index": "fulltext"`: `{ "title": { "search": "invoice march" } }` matches records whose title has those words (case-insensitive, accents ignored), not part words. With `"index": "fulltext_partial"` a word also matches by its beginning, from two characters (`inv 2024` finds `INV-2024`); a single character is left out, and searched for as `like` when it is all there is. A field without either index is refused. Combine it with other terms as usual.
* `"order": "relevance"` in `db::find` and `db::search` puts the best matches of the filter's `search` terms first (their scores added up), then sorts by id. It needs a `search` in the filter. A model with a field called `relevance` is sorted by that field.
* `under` is for a link field that points at its own model (a `parent`, a `manager`): `{ "parent": { "under": "department:x" } }` matches records whose parent, or parent's parent, and so on up to 12 levels, is that record. A rule can name a whole team tree without a list of ids. It is strictly below: combine with `{ "id": "department:x" }` in an `or` to include the root.
* `eq ne gt gte lt lte` also take `{ "field": "other" }` to compare with another field of the same record
  (`{ "end": { "gte": { "field": "start" } } }`). Both fields must be the same kind of number; for an ordering,
  a record missing either field does not match.
* The keys of one object are ANDed. `and` / `or` take a list of filters, `not` takes one.
* Limits: 8 levels of nesting, 64 comparisons, 500 values in a list. The old flat form
  (`{"field": value}`) is still a filter of equalities.

## Commands

| Command | Payload | Returns |
|---|---|---|
| `db::find` | `model`, `filter`, `order`, `limit` (max 1000), `offset`, `after` | records. `after` is a record id: the records after it, in id order. Use it to read a long list page by page; every page is as fast as the first, which `offset` and a filter on `id` are not |
| `db::count` | `model`, `filter` | a number |
| `db::aggregate` | `model`, `filter`, `group_by: [field]`, `aggs: { name: "count" \| {sum\|avg\|min\|max: field} }` | one row per group (one row without `group_by`), at most 1000 |
| `db::search` | `model`, `filter`, `q`, `fields`, `order`, `limit`, `offset` | `{ "rows": […], "total": N }` |

`db::search` ANDs `filter` with an OR of `{ field: { like: q } }` over `fields` when `q` is
non-empty (`search` instead of `like` for a field with a `fulltext_partial` index; when every one of `fields` has it and no
`order` is given, the best matches come first), then returns matching rows plus a total count. Prefer it for list pages that take free
text from the faceted search bar.

All four need `db::query`, are limited to the plugin's granted models and write a `data_access` row
(an aggregate lists no record ids). The Rust SDK has `db::Filter`, `Filter::from_json`,
`Find::matching`, `Find::count`, `db::count`, `db::aggregate` and `db::search`.

## Reports

`report::query` is the grouped report. It needs the capability `report::query`. The model is one
the plugin owns, or `dependency.model` when that plugin is in `dependencies` (read only, with that
model's own record rules and hidden fields). One call reads one model and writes one `data_access`
row. The answer has no record ids.

```json
{
  "model": "crm_deal.deal",
  "filter": { "pipeline": "crm_pipeline:1" },
  "dimensions": ["stage", { "field": "expected_close", "grain": "month" }],
  "measures": {
    "n": "count",
    "value": { "sum": "amount" },
    "won": { "count_if": { "closed_at": { "null": false }, "lost_reason": { "null": true } } },
    "slip": { "avg_days": { "from": "expected_close", "to": "now" } }
  },
  "fill": { "model": "crm.crm_stage", "key": "id", "label": "name", "filter": { "pipeline": "crm_pipeline:1" } },
  "order": "-n",
  "limit": 1000,
  "preview": true
}
```

* `dimensions` are field names. `grain` is `day`, `week`, `month`, `quarter` (`YYYY-Qn`) or `year`, and only on a date or datetime. A record without the date falls in a group with no value, not an error.
* `measures` are `count`, `{sum|avg|min|max: field}`, `{count_if: filter}` (the same filter language),
  `{sum_if: {field, where}}` and `{avg_if: {field, where}}` (the figure over only the rows matching `where`:
  the value of won deals, the average of late invoices; `sum_if` is 0 and `avg_if` null when none match)
  and `{avg_days: {from, to}}`. `to` is a field on the same model, or `"now"`.
* `formulas` derive extra columns from measures of the same report, after the query (so they are not
  orderable): `{ratio: [num, den]}` (null when `den` is 0), `{delta: [a, b]}` and `{share: measure}`
  (row over report total). `{prev: measure}` and `{change: measure}` read the previous period: the
  preceding row when ordered by the first dimension, among rows that share the other dimensions
  (`change` is `(now - prev) / prev`; null on the first period). They also appear on `total`.
* `subtotals: true` with two or more dimensions adds `subtotals: { "1": rows, … }`, the measures
  grouped by the first 1, 2, … dimensions (correct for avg too). Use it for pivots.
* A filter field may be `{ "in_period": name }` (in `filter` and in `count_if`, `sum_if`, `avg_if`), replaced by
  `gte`/`lt` bounds in UTC. Names: `today yesterday this_week last_week this_month last_month
  this_quarter last_quarter this_year last_year last_7_days last_30_days last_90_days`.
* `limit` is at most 10000 groups for a report (1000 default).
* `fill` reads the dimension model and adds groups the fact table did not produce, with zero
  measures, so an empty stage still appears. `fill.model` uses the same own-or-dependency rule.
* `preview: true` returns only the first `ui.report.preview_rows` groups (5, 10, 25 or 50; default
  10). Organizations override that setting the same way as `ui.list.page_size`. `total` stays the
  full ungrouped measures, so a headline is not clipped. The group cap does not change.

The answer is `{ rows, total, shown, total_groups, preview_rows?, subtotals? }`.

`report::sources` (capability `report::query`) lists what a report may read, for a query builder:
`{ sources: [{ name, plugin, model, fields: [{ name, label, type, target, scale, options }] }] }`.
It holds the plugin's own models and its dependencies'. A model the caller's rules let them read
nothing of is left out, and so is any field those rules hide, so the builder never offers a column
the query would refuse. `"*"` under `optional_dependencies` stands for every plugin installed in
the organization (a reporting tool's way of reading whatever the user picks); such a model is
attached only when it has record rules, so a wildcard never opens a model nobody wrote rules for.

`report::export` (capability `report::export`) does not query. It turns rows the plugin already has
into a table:

```json
{ "format": "xlsx", "title": "Funnel", "columns": [{ "field": "name", "label": "Stage" }], "rows": [] }
```

`format` is `xlsx` or `pdf` (as many pages as it needs, see [Document generation](document_generation.md)). The answer is `{ filename, content_type, data }` with `data` base64.
At most 10000 rows. The Rust SDK is `report::query` and `report::export`. Rhai and Lua call
`report::query(#{ ... })` and `report::export(#{ ... })`.

Successful `db::create` / `db::update` / `db::delete` also publish a transient `aether` /
`data.changed` UI event so open pages for that model can refresh (see [events](events.md)).

## Faceted list UI

The Filters menu on a list has tick boxes for the `<filter>` presets (several values of one field mean "any of
them", an `in` filter) and **Add custom filter…**, a familiar rule builder: rules of *column, operator, value* joined by
"all" or "any", with nested groups. Each column offers the operators that fit it (text: contains, does not contain,
starts with, ends with; numbers and dates: greater or less than, between; choices: any of, none of; every column: is
set, is not set). The result is one `filter` object like the ones above, kept as a single chip, in the page address
and in saved views. Incomplete rules are ignored until they are filled in.

List pages build a kernel filter in the browser (chips → filter JSON) and send it to the plugin
`source` as `filter`, plus optional `q` / `search_fields` / `group_by`. The plugin should AND
`filter` into its query (or pass it through to `db::search`). Saved searches are **saved views** (search, order and columns, private or shared), kept per organization in
`ui_views` behind `/api/ui/views`; see Customization ([customization.md](customization.md#saved-views)).
