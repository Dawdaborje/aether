---
title: "Import and export"
description: "Import a CSV or XLSX file into a model with a dry run first, upsert keys, a file of failed rows and undo; export records to CSV or JSON. Every row goes through the same rules as a write by the person importing."
section: architecture
status: stable
order: 210
---
# Import and export

**Status: built.** CSV and XLSX in, CSV and JSON out. Not built: XLSX export, locale-formatted export, expiry of exported files, a Studio page for the mapping step, `aether import` on the command line, `import.json` hooks (header aliases, value maps). They are listed under *Not built* below.

Getting data in is the first thing every new organization needs. The importer's promise: **you see exactly what will happen before it happens, and you can take it back.**

## The flow

1. **Upload** the file as a media file (`POST /api/media`) or put it in the plugin's storage. Size is capped (`import.max_mb`).
2. **Map**: `import::guess` proposes a mapping from column headers to fields (exact name, then label, then a looser match) and reports `unmatched_headers` and `missing_required`. A mapping names `columns` (header to field), an upsert `key`, `defaults`, `values` (value maps), `link_by` (match a link field by a field of the target instead of by id) and `notation` (`decimal_comma`, `date_order` = `dmy`, `mdy` or `ymd`). A key that is not part of the mapping, or a misspelt mapping key, is refused when the import starts.
3. **Dry run** (`mode: "dry_run"`): every row goes through the real write path inside a transaction that ends in `CANCEL TRANSACTION`, so nothing stays. The report says per row `create`, `update`, `unchanged` or `error` with the column, the value and what was expected.
4. **Run** (`mode: "run"`): the same rows are written for real as a job, slice by slice (a slice ends after 90 seconds, a checkpoint is stored, the scheduler continues), and a callback is sent when done.
5. **Undo** (`import::undo`): the job stored the before and after values of every row it changed. Created records are deleted, updated ones get their old values back. A record that was changed after the import is left alone and counted as `skipped`. This does not need the [History](history.md) option.

## What "validated" means

Row by row, with the code of any write: type coercion, `required`, choices, checks, uniqueness, calculated fields, naming series, record and field rules, workflow initial states. The import runs **as the person who started it**, through the plugin's own access: a member whose rules say `owner == $user` can import only rows they own, and the others come back as errors in the rules' words. Failed rows are collected, not fatal, unless `stop_on_error` is set (the run then ends at the first failed row).

## Re-running safely

With a `key`, the same file twice updates nothing and duplicates nothing: unchanged rows are reported as `unchanged`. The job also stores a `file_hash`; an identical file is refused with "already imported" unless `force` is true. Rows that failed are written to `imports/<job>.errors.csv` in the plugin's storage: the original cells plus an `_error` column, ready to be fixed and imported alone.

## Who can see a job

Only the person who started it can read its status and report or undo it (`import_jobs.user`). Other members get the same answer as for a job that does not exist.

## Export

`export::run { model, filter?, fields?, format?, include_id? }` writes CSV (default, UTF-8 with a BOM, so spreadsheets open it correctly) or JSON to the plugin's storage and returns `storage_key`, `rows` and `format`. It reads through the caller's rules, so an export contains exactly what the person can see. The result imports back with the same column names and changes nothing. `export.max_rows` caps it. `report::export` is still the way to get an Excel file or a PDF table of rows a plugin already has.

## Export size tiers

An automatic export picks its format from the row count: xlsx up to `DEFAULT_XLSX_MAX_ROWS`, csv up to `DEFAULT_CSV_MAX_ROWS`, csv.gz beyond, with `DEFAULT_MAX_ROWS` (10 000 000) as the hard cap. Exports up to `DEFAULT_SYNC_MAX_ROWS` run while the caller waits. The defaults are in `facets/report/src/data_export.rs` and come from `bash facets/report/examples/export_bench.sh`, which writes rows of 12 columns (4 text of 8 to 40 characters, some with commas, 3 integers, 3 decimals as text, 2 ISO dates) through `RowWriter` in pages of 500 and measures time, file size and peak memory (RSS, KB).

Measured on an AMD Ryzen 7 5700U (8 cores, 16 threads), 13 GB RAM, Arch Linux, release build, 2026-11-29:

| format | rows | ms | bytes | peak RSS KB |
|---|---:|---:|---:|---:|
| xlsx | 10 000 | 240 | 913 479 | 12 872 |
| xlsx | 50 000 | 1 197 | 4 555 139 | 43 424 |
| xlsx | 100 000 | 2 466 | 9 107 063 | 81 912 |
| xlsx | 250 000 | 6 249 | 22 781 637 | 199 292 |
| xlsx | 500 000 | 12 408 | 45 572 365 | 394 772 |
| xlsx | 1 000 000 | 32 652 | 91 153 845 | 785 652 |
| csv | 10 000 | 51 | 1 680 523 | 12 312 |
| csv | 50 000 | 216 | 8 446 935 | 12 816 |
| csv | 100 000 | 563 | 16 907 228 | 21 060 |
| csv | 250 000 | 1 444 | 42 446 823 | 45 840 |
| csv | 500 000 | 2 504 | 85 001 949 | 87 584 |
| csv | 1 000 000 | 5 360 | 170 091 773 | 170 344 |
| csv | 2 000 000 | 9 337 | 341 297 217 | 337 752 |
| csv | 5 000 000 | 22 796 | 854 852 472 | 839 028 |
| csv.gz | 10 000 | 174 | 479 707 | 12 456 |
| csv.gz | 50 000 | 621 | 2 405 473 | 12 448 |
| csv.gz | 100 000 | 1 290 | 4 812 218 | 12 452 |
| csv.gz | 250 000 | 3 513 | 12 045 094 | 16 660 |
| csv.gz | 500 000 | 6 631 | 24 098 264 | 28 304 |
| csv.gz | 1 000 000 | 12 857 | 48 202 285 | 51 636 |
| csv.gz | 2 000 000 | 26 770 | 96 445 884 | 98 660 |
| csv.gz | 5 000 000 | 66 840 | 241 177 421 | 239 880 |

xlsx stops at 1 000 000 rows (one sheet holds 1 048 575).

The rules and what they give:

- **xlsx** while the export takes at most 30 s and 256 MB (262 144 KB) of memory: the largest measured row count that passes both is 250 000 (500 000 needs 394 772 KB). `DEFAULT_XLSX_MAX_ROWS = 250_000`.
- **csv** while the file is at most 256 MB: at 1 000 000 rows a row takes 170 091 773 / 1 000 000 = 170.09 bytes, so 268 435 456 / 170.09 = 1 578 180 rows, rounded down to a multiple of 10 000. `DEFAULT_CSV_MAX_ROWS = 1_570_000`.
- **sync** while the automatically chosen format finishes in at most 5 s: 10 000 to 100 000 rows (xlsx) take at most 2 466 ms, 250 000 (xlsx) takes 6 249 ms. 500 000 rows (csv) take 2 504 ms, but sync is a single cutoff, and every size up to it must pass, so `DEFAULT_SYNC_MAX_ROWS = 100_000`.

The xlsx writer's memory grows with the row count (about 0.8 KB a row) even in constant-memory mode, which is why memory, not time, sets the xlsx cutoff. Csv and csv.gz are built in memory too, so their peak tracks the file size.

## Commands

| Command | Capability | Does |
|---|---|---|
| `import::start { model, media_key \| storage_key, mode?, mapping?, sheet?, stop_on_error?, force?, on_done?, ref? }` | `import::run` | returns `{ job }`; `mode` is `dry_run` (default) or `run` |
| `import::status { job }` | `import::run` | state, counters, `mapping_used`, `errors_key`, `error` |
| `import::result { job, offset?, limit?, only_errors? }` | `import::run` | per-row outcomes with `before`/`after`, paged by `next_offset` |
| `import::undo { job }` | `import::run` | take back a finished real run |
| `import::templates { model }` | `import::run` | field list and a CSV header line generated from the model |
| `import::guess { model, headers }` | `import::run` | mapping proposal |
| `export::run` | `export::run` | write an export file |

Lua and Rhai call them as `imports.start`, `imports.status`, ... and `exports.run`; the Rust SDK has `import` and `export` modules. The job is a scheduler job of kind `import` on the queue `import`; when it ends, the function named by `on_done` is called with `{ job, status, ref }`.

## Settings

`import.max_mb` (50), `import.max_rows` (1 000 000), `import.batch_size` (500), `import.dry_run_required` (a real run is refused until a dry run of the same file succeeded), `export.max_rows`. Organizations can override them.

## Tables

`import_jobs` (who, plugin, model, mapping, file hash, status, counters, checkpoint) and `import_rows` (per-row outcome with before and after values), in the organization database (migration `039_imports`). Both are reserved: plugins cannot read or write them.

## Where it lives

`facets/core/src/import/` (`table.rs` the CSV and XLSX readers, `mapping.rs` guess and coercion, `rows.rs` one row through the write path, `job.rs` the sliced job), `kernel/host/import.rs` (the commands), `capabilities/{import,export}.json`, the scheduler arm in `scheduler/worker.rs`, the dry-run flag in `kernel/host/context.rs` and `db.rs`, SDK `../sdks/rust/src/{import,export}.rs`. HTTP end-to-end checks: `tests/e2e/api_tokens/import_e2e.py` (templates, dry run, run, upsert, undo, rules of an ordinary member, XLSX, 3 000 rows, export round trip).

## Not built

XLSX export, locale formatting on export and expiry of exported files; the `import.json` hook file with header aliases and value maps (mappings can carry `values` instead); a Studio or desk page for the mapping step; `aether import --org ... --file ...`; importing from another system's database directly; recurring imports (a [file watch](watch.md) plus `import::start` does this).

## Decisions

| # | Question | Built as |
|---|---|---|
| 1 | Is a dry run mandatory? | Optional; `import.dry_run_required` makes it mandatory. |
| 2 | Run in the kernel or in a plugin? | Kernel, as the starting person, slice by slice. |
| 3 | Error rows | Collected, with an error file; `stop_on_error` is available. |
| 4 | Undo | Always available (stored before and after values), not tied to History; changed-since records are skipped. |
| 5 | Same file twice | Refused without `force`. |
