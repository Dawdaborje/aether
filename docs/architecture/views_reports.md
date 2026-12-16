---
title: "More views and saved reports"
description: "Tree, pivot, graph, gantt and map page views, and reports a person saves, shares and snapshots."
section: architecture
status: stable
order: 440
---
# More views and saved reports

**Status: built.** `tree`, `pivot`, `graph`, `gantt`, `map` and saved reports: snapshots, pinning to a
board, background runs and email. Not built: a file (XLSX or PDF) with the email, since the kernel's
mail carries no attachments, and choosing the time of day. How to use each view is in [Pages](../plugin/pages.md).

## The contract stays the same

A view gets its data from a plugin function named in `source`, and acts through functions named in attributes (`move`,
`open`), exactly as `calendar` and `board` do. A new view therefore adds no new data path and cannot bypass rules.
Compiling a view type is generic in `plugin_manager/pages.rs`; the work is the widget and its hints.

## The views

| View | Source returns | Interactions |
|---|---|---|
| `tree` | rows with `parent` | expand and collapse, move under a new parent (`move`), lazy branches (`under`) |
| `pivot` | a `report::query` answer | choose rows, columns, measure; drill into a cell |
| `graph` | a `report::query` answer | bar, stacked bar, line, area, pie; table toggle; drill |
| `gantt` | `{ id, label, start, end, parent?, depends_on[], progress }` | move and resize (`move`), dependency arrows |
| `map` | `{ id, label, lat, lon, group? }` | pan, zoom, cluster, click to open |

Every view works with the keyboard and follows the theme. Views that draw a picture have a table toggle.

## Saved reports

The `report_builder` view (see [Pages](../plugin/pages.md)) builds and saves a report:

```
saved_reports: plugin, owner, title, query (the report::query JSON), view (table|pivot|graph), visibility, pinned
```

- Only the query is stored. Running it goes through `report::query` as the viewer, so a shared report
  shows each person only what they may see. A report belongs to the plugin that saved it.
- Visibility: `private`, `role:<role>` or `org`. Sharing, and changing someone else's shared report,
  needs `ui.customize`, as for [saved views](customization.md#saved-views).
- **Snapshots** (`report_snapshots`) keep the figures one run saw. Figures depend on who ran it, so a
  snapshot is shown only to the person who took it; one taken by a system job (schedule
  `report::snapshot` from a plugin) is shown to people who hold `ui.customize`.

## Pinned, background and emailed

- **Pinned** (`pinned: true` on `report::save`): `report::board` answers a `board` source with the pinned
  reports the caller may see, each run as the caller (at most 12): a graph with one grouping as bars,
  anything else as a table. A plugin's board is one function: `function my_board() return report.board({}) end`.
- **Background** (`report::submit`): a job takes a snapshot as the caller and notifies them. Use it for a
  report too slow to wait for.
- **Email** (`report::subscribe`): anyone who can see a report may get it every day, week or month, counted
  from when they asked. Each email is run as that person and sent to their own address, as a table in the
  message (at most 200 rows). It ends when they ask `never`, the report is deleted or they can no longer
  run it. Emails are not sent by a system call.

## Commands

| Command | Capability | Does |
|---|---|---|
| `report::save { id?, title, query, view?, visibility?, pinned? }` | `report::save` | make or change one; answers `{ id }` |
| `report::list` | `report::save` | `{ reports, can_share }`, those the caller may see |
| `report::delete { id }` | `report::save` | delete it and its snapshots |
| `report::run { saved }` | `report::query` | run it as the caller |
| `report::submit { saved }` | `report::query` | snapshot in the background; `{ job_id }` |
| `report::subscribe { saved, every }` | `report::query` | `day`, `week`, `month` or `never` |
| `report::board` | `report::query` | the pinned reports as board cards |
| `report::snapshot { saved }` | `report::query` | keep the current result |
| `report::snapshots { saved }` | `report::query` | `{ snapshots: [{ id, taken_at, rows, total }] }`, the newest 50 |

## Settings

`report.max_saved_per_user` (100) and `report.snapshot_keep_days` (365). Tables: `saved_reports`,
`report_snapshots`, `report_mail`.

## Not in scope

Free-form SQL or query editors, a spreadsheet engine in the browser, 3D or geospatial analysis beyond points.
