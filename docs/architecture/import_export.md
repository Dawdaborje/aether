---
title: "Import and export"
description: "Import a CSV or XLSX file into a model with a dry run first, upsert keys, a file of failed rows and undo; export records to xlsx, CSV, gzipped CSV, JSON or PDF. Every row goes through the same rules as a write by the person importing."
section: architecture
status: stable
order: 210
---
# Import and export

**Status: built.** CSV and XLSX in; xlsx, CSV, gzipped CSV, JSON and PDF out. Not built: `import.json` hooks (header aliases, value maps). They are listed under *Not built* below.

Getting data in is the first thing every new organization needs. The importer's promise: **you see exactly what will happen before it happens, and you can take it back.**

## The Import screen

A list page offers **Import** when its model's file says `import` (and the list does not say `import="false"`). It uploads the file, runs a dry run with the kernel's guess, and shows each column of the file with the field it goes into, which the person can change, the field that matches existing records (the upsert `key`), the required fields nothing fills, and the dry run's counts and failed rows. **Check again** runs another dry run with the edited mapping; **Import** runs it for real; **Undo this import** takes it back. A link column is found by the linked model's title field (`link_by`), so a file can name the department instead of giving its id. A template CSV for the model can be downloaded.

The screen calls the reserved functions `kernel.import_ready` (`{ model }` → `{ importable }`), `kernel.import_start`, `_status`, `_result`, `_undo`, `_templates` and `_guess` on the list's plugin (`POST /api/plugins/{plugin}/kernel.import_start`, ...): the `import::*` commands below, answering their `data`. Like the built-in archive and delete, they are the kernel's own, so the plugin need not declare `import::run`, and they are never open to visitors. They are refused for a model whose file does not say `import`: such a model is filled only through its plugin's functions. Each row is still written as the person, through the plugin's model grants and the model's rules. `import::templates` describes a link field with its `target` and that model's `title_field`, with labels in the reader's language.

## How a model takes imports

`import` in the model file:

```json
"import": {}
```

lets the importer write records itself: every row is a `db::create` or `db::update` as the person, so the model's checks and rules apply, and nothing else does. Use it for models whose plugin has no logic around a new record.

```json
"import": {
  "function": "import_employee",
  "undo": "undo_import_employee",
  "fills": ["party", "employee_no"],
  "fields": [
    { "name": "first_name", "label": "%first_name%", "type": "string", "required": true },
    { "name": "wage", "label": "%wage%", "type": "decimal", "scale": 2 }
  ]
}
```

sends each row through a function of the plugin instead, so a row is created the way the plugin's own form creates one (a person hired: the directory record, the number, the first terms). The function is called as the person importing with `{ model, row, data, existing, dry_run }`:

- `data`: the row's values by field name, links already found, `defaults` filled in, and the `fields` columns;
- `existing`: the record the mapping's `key` matched, or null;
- it answers the model's record, or null for a matched record that did not change.

`fields` are columns the function takes that are not fields of the model; they are offered on the Import screen and never stored by the kernel. `fills` names required fields of the model the function fills itself, so the screen does not ask the file for them. `undo` names the function that takes back a record the import created (`{ model, id }`), when deleting it is not enough; without it the record is deleted. A matched record is put back with `db::update`.

A matched record whose values are all already on it is `unchanged` without calling the function; a column the record does not hold (one of `fields`) is the function's to compare.

**The dry run of a function.** A dry run calls the function with `dry_run: true`, and the kernel makes the whole call a dry run: every write it and the plugins it calls make is taken back; `events::emit`, `notify::send`, `realtime::publish` and cache writes are answered as done and not done; anything else with an effect outside the database (`http::request`, `bridge::call`, `communication::send`, `scheduler::*`, `storage::write`, `org::*` changes, `db::delete`, `db::relate`, ...) is refused with "is not done in a dry run". A `db::create` answers the data it was given with the id `<table>:dry_run`, and a `db::update` the current record with the changes, so a function that checks, writes once and answers the record works unchanged. A function whose later steps need the records written before them (a hire, which links the new terms to the new employee) checks the row and answers without writing when `dry_run` is true.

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

## From the command line

```sh
aether import --org acme --username ann --model crm.lead --file leads.csv [--mapping map.json] [--run] [--force]
```

The [Import screen](#the-flow) without a browser: the file is imported as `--username`, an active member of `--org`,
through their rules, into a model whose file says `import`. It is a **dry run** unless `--run` is given. It prints the
job's status and the rows refused (the first 200), and exits with 1 when the job fails or a row is refused. `--mapping`
is a mapping as below; one without `columns` keeps the guessed columns. The server need not be running: the command runs
the job itself (and any other import of that organization that is due), unless a scheduler takes it first. Put `import`
or `export` first, or after `-c`, `-l`, `-e` and `-v`.

## Export from a list

A list offers **Export** when its model's file says `"export": true` (and the list does not say `export="false"`). The
person picks CSV, Excel or JSON and, for CSV, how numbers and dates are written, and downloads every record they may
read: not only the page shown, and not narrowed by the list's search. A large export is written in the background and
the dialog waits for it; closing the dialog does not stop it.

It goes through `kernel.export_ready`, `kernel.export_run` and `kernel.export_status`, so the plugin needs no
`export::run` capability and no code. `export_run` takes only `model`, `filter`, `fields`, `format`, `include_id`,
`notation` and `locale`; `on_done` and `ref` are dropped (on `kernel.import_start` too), so a caller cannot choose a
function for the kernel to run.

From the command line, as a member, under the same opt-in:

```sh
aether export --org acme --username ann --model crm.lead [--out leads.csv] [--format csv|csv.gz|xlsx|json|pdf|auto]
              [--fields name,email] [--filter '{"status":"won"}'] [--locale fr] [--include-id] [--force]
```

The file is `<model>.<format>` in the current folder unless `--out` names it, and its ending picks the format. An
existing file is kept unless `--force`. Like `import`, it needs no running server.

## Who can see a job

Only the person who started it can read its status and report or undo it (`import_jobs.user`). Other members get the same answer as for a job that does not exist.

## Export

`export::run { model, filter?, fields?, format?, include_id?, notation?, locale?, template?, title?, preview?, on_done?, ref? }` writes the records of `model` matching `filter` to a file in the plugin's storage (`exports/<model>-<random>.<extension>`). It reads through the caller's rules, so an export contains exactly what the person can see. `fields` defaults to every field that is not deprecated, a many-to-many or a child table; `include_id` adds an `id` column first. Values stay as stored (ISO dates, decimals as plain text) and the headers are field names, so the file imports back with the same column names and changes nothing.

**Numbers and dates as people write them.** Without `notation` or `locale` values are written as stored. `notation` is
the one an import mapping takes, `{ decimal_comma, date_order }`; `locale` (`de`, `fr-FR`, `en-US`, `ja`, ...) picks it
for you, and a locale the kernel does not list is refused (give `notation` then). Give one of the two, not both.
Decimal and float fields use the comma where the notation does, and the file is then separated by `;`; dates are written
`01/03/2026`, `03/01/2026` or `2026/03/01` and date-times add the time in UTC. Such a file imports back with the same
`notation` in the mapping. Only `csv` and `csv.gz` change: `xlsx` and `json` keep their values, and a `preview` shows
rows as stored.

**Formats.** `format` is `csv` (the default, UTF-8 with a BOM, so spreadsheets open it correctly), `xlsx`, `csv.gz`, `json`, `pdf` or `auto`. `auto` picks by the row count (see *Export size tiers*): xlsx up to `export.xlsx_max_rows`, csv up to `export.csv_max_rows`, csv.gz beyond. An explicit format that cannot hold that many rows is switched: `xlsx` above `export.xlsx_max_rows` (or the 1 048 575 rows of one sheet) becomes what `auto` would pick, `csv` above `export.csv_max_rows` becomes `csv.gz`; the answer then names the asked-for format in `switched_from` (otherwise `null`). `json`, `csv.gz` and `pdf` are never switched. A `pdf` is for reading and printing: it takes a `title` and a `template` of the plugin, its headers are the fields' labels, and it cannot be imported back (see [Document generation](document_generation.md)).

**Counting first.** The kernel counts the matching records before writing anything. More than `export.max_rows` is refused with "more than <n> records match; narrow the filter"; a background export that passes the limit while writing (records added meanwhile) fails with the same message. A `json` export of more than `export.csv_max_rows` records is refused with "json exports are limited to <n> rows; use csv or csv.gz" (json keeps exact values, so it is not switched to another format). While the file is written, an export whose file passes `export.max_mb` megabytes stops with "the export is larger than <n> MB; narrow the filter or choose fewer fields" (xlsx is not measured this way; its row cutoff bounds it).

**Preview.** With `preview: true` nothing is written. The answer is `{ preview: true, count, format, switched_from, rows, totals }`: the first 50 records (in the export's columns), the count, the format the export would use, and `totals`, the sum of every int, float and decimal column over the whole matching set. A column the caller may not read is left out of the totals, as a read leaves it out of the rows.

**Written now.** At or below `export.sync_max_rows` the file is written while the caller waits. The answer is `{ storage_key, rows, bytes, format, switched_from, job, download }`; read the file with `storage::read(storage_key)`, or send the person to `download`. `download` and `export::status` work only for the signed-in person who asked; for a visitor or a scheduled job they answer not found. An anonymous caller has no owner to download it, so its answer leaves out `job` and `download`.

**Not a person.** A caller that is not a signed-in person (the kernel running a scheduled job, a visitor, an anonymous caller) cannot have a background export. Above `export.sync_max_rows` it is refused with "more than <n> records match; an export that is not started by a person can write at most <n> rows; narrow the filter".

**In the background.** Above `export.sync_max_rows`, for a signed-in person, the export becomes a job and the answer is `{ job, status: "queued", count, format, switched_from }`. The job is a scheduler job of kind `export` on the queue `export` (up to 3 attempts when the database or storage fails). It writes the file **as the person who asked**, through their record and field rules. When it ends, that person gets a notification, "Your export is ready" (the row count and format, "Rows changed while it ran may or may not be included.", linking to the download) or "Your export failed" (the error), and the function named by `on_done` is called with `{ event: "export.done", job, status, model, format, rows, bytes, storage_key, download, error, ref }`, as for `import::start`.

Above `export.sync_max_rows` a person's export therefore answers `{ job, status: "queued", … }` with no `storage_key`, `rows` or `bytes`; a caller written for the earlier answer reads them from `export::status` once it is `done`. If the job cannot be queued, the job is marked `failed` with the reason and `export::run` returns the error.

A run may write for the scheduler's `lease_secs` less 15 seconds (105 s with the default 120 s lease, at least 10 s; for how many rows that is, see *End to end*), so it ends before the scheduler's own time limit (`lease_secs` less 5) cuts it off. An export that is not written by then fails, without another attempt, with "too large to export within <n> s; narrow the filter", and the person and `on_done` are told as for any failure. At most 2 background exports run at once in one process, since each holds its file in memory; another export found waiting is queued again 30 s later, without using an attempt.

**Status.** `export::status { job }` answers `{ job, status, format, rows, bytes, storage_key, download, error }`. `status` is `queued`, `running`, `done` or `failed`; `download` is set once it is `done`. Only the plugin and the person that started the export can read it: anyone else's job, an unknown one and an expired one all get the same "no such export" error.

**Download.** `GET /api/ui/exports/{job}` sends the file, named `<model>-<YYYY-MM-DD>.<extension>`, to the signed-in member who owns the job, in that organization, once it is done and before it expires. Anything else (another member, another organization, not written yet, expired, unknown) is a 404. The route reads the whole file from storage before sending it (storage has no streaming read yet), so each download holds the file in memory once.

Only the download route and `export::status` are limited to the owner. The file itself sits in the plugin's storage under `exports/`, and the plugin's own code can read it there with `storage::read`, as it can any file in its storage.

**Expiry.** A file can be downloaded for 24 hours after it was written. Expired `done` and `failed` jobs and their files are deleted when the next export starts in the organization; a `queued` or `running` job is never deleted.

`report::export` is still the way to get an Excel file or a PDF table of rows a plugin already has.

## Export size tiers

An automatic export picks its format from the row count: xlsx up to `DEFAULT_XLSX_MAX_ROWS`, csv up to `DEFAULT_CSV_MAX_ROWS`, csv.gz beyond, with `DEFAULT_MAX_ROWS` (10 000 000) as the hard cap. Exports up to `DEFAULT_SYNC_MAX_ROWS` run while the caller waits. The defaults are in `facets/report/src/data_export.rs` and come from `bash facets/report/examples/export_bench.sh`, which writes rows of 12 columns (4 text of 8 to 40 characters, some with commas, 3 integers, 3 decimals as text, 2 ISO dates) through `RowWriter` in pages of 500 and measures time, file size and peak memory (RSS, KB). The time includes generating the rows, not only writing them; it does not include reading them from the database (see *End to end* below).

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

The benchmark measures xlsx only up to 1 000 000 rows (one sheet holds 1 048 575).

The rules and what they give:

- **xlsx** while the export takes at most 30 s and 256 MB (262 144 KB) of memory: the largest measured row count that passes both is 250 000 (500 000 needs 394 772 KB). `DEFAULT_XLSX_MAX_ROWS = 250_000`.
- **csv** while the file is at most 256 MB: at 1 000 000 rows a row takes 170 091 773 / 1 000 000 = 170.09 bytes, so 268 435 456 / 170.09 = 1 578 180 rows, rounded down to a multiple of 10 000. `DEFAULT_CSV_MAX_ROWS = 1_570_000`.
- **sync** while the export finishes in at most 5 s end to end, database reads included (see *End to end*): 10 000 rows take 1.7 s, 25 000 take 5.6 s, so `DEFAULT_SYNC_MAX_ROWS = 10_000`. The writers alone would allow 100 000 (xlsx at 2 466 ms).

The xlsx writer's memory grows with the row count (about 0.8 KB a row) even in constant-memory mode, which is why memory, not time, sets the xlsx cutoff. Csv and csv.gz are built in memory too, so their peak tracks the file size.

Attaching the constant-memory sheet to the workbook (`add_worksheet_with_constant_memory`) instead of creating it apart and adding it at the end (`new_worksheet_with_constant_memory` and `push_worksheet`, as now) makes no difference: both set the same flags in rust_xlsxwriter 0.79, and the measured peak was 199 268 KB against 199 180 KB at 250 000 rows and 394 816 KB against 394 924 KB at 500 000.

### End to end

**These times are from before 0.6.0 and are now too high for large exports.** Each page then asked for the records after
the last id with a condition that was checked on every record of the table, so every page took longer than the one before.
A page now starts reading at the last record (`after` in `db::find`). Measured 2026-12-28 on the database alone
(SurrealDB 4.0.2 in memory, the same machine, 7 fields, pages of 1 000 with a text condition and the audit row):

| page after row | before, 500 rows | now, 1 000 rows |
|---:|---:|---:|
| 0 | 35 ms | 48 ms |
| 150 000 | 476 ms | |
| 299 000 | 886 ms | |
| 699 000 | | 44 ms (600 rows) |

Reading all 700 000 rows took 30 s, the same 4.2 s for every 100 000. A whole `export::run` has not been measured again.

The earlier measurement: `export::run` (csv, 12 columns: 5 text, 3 integers, 3 floats, 2 dates as text) through the real `db_find` paging, against SurrealDB 3.1.3 in memory on the same machine. The test binary was a debug build (a release build of the database client could not be linked in the machine's memory); during the run the database server took about 65 % of a core and the export about 26 %, so most of the time is the database's.

| path | rows | seconds |
|---|---:|---:|
| written now | 10 000 | 1.7 |
| written now | 25 000 | 5.6 |
| written now | 50 000 | 16.4 |
| written now | 100 000 | 49.9 |
| job | 150 000 | 103.2 |
| job | 300 000 | 451.8 |

With the default 120 s lease a background export has 105 s. `export.max_rows` (10 000 000) is the refusal limit, not a size that can be written in one run. A PDF takes much longer to write than the other formats and reaches the limit first (see [Document generation](document_generation.md)).

Storing the file takes the whole file at once, so every export is held in memory once when it is stored; that is why csv is capped by file size. xlsx exports need a writable temporary directory at runtime: rust_xlsxwriter's constant-memory mode spills rows to a temporary file.

## Commands

| Command | Capability | Does |
|---|---|---|
| `import::start { model, media_key \| storage_key, mode?, mapping?, sheet?, stop_on_error?, force?, on_done?, ref? }` | `import::run` | returns `{ job }`; `mode` is `dry_run` (default) or `run` |
| `import::status { job }` | `import::run` | state, counters, `mapping_used`, `errors_key`, `error` |
| `import::result { job, offset?, limit?, only_errors? }` | `import::run` | per-row outcomes with `before`/`after`, paged by `next_offset` |
| `import::undo { job }` | `import::run` | take back a finished real run |
| `import::templates { model }` | `import::run` | field list and a CSV header line generated from the model |
| `import::guess { model, headers }` | `import::run` | mapping proposal |
| `export::run { model, filter?, fields?, format?, include_id?, notation?, locale?, template?, title?, preview?, on_done?, ref? }` | `export::run` | write the file now (`{ storage_key, rows, bytes, format, switched_from, job, download }`), queue it (`{ job, status: "queued", count, format, switched_from }`) or preview it |
| `export::status { job }` | `export::run` | `{ job, status, format, rows, bytes, storage_key, download, error }` |

Lua calls them as `imports.start`, `imports.status`, ... and `exports.run`, `exports.status`, Rhai as `imports::start`, `imports::status`, ... and `exports::run`, `exports::status`; the Rust SDK has `import` and `export` modules (`export::run`, `export::status`). The import job is a scheduler job of kind `import` on the queue `import`; when it ends, the function named by `on_done` is called with `{ job, status, ref }`.

## Settings

`import.max_mb` (50), `import.max_rows` (1 000 000), `import.batch_size` (500), `import.dry_run_required` (a real run is refused until a dry run of the same file succeeded), `export.xlsx_max_rows` (250 000), `export.csv_max_rows` (1 570 000), `export.sync_max_rows` (10 000), `export.max_rows` (10 000 000), `export.max_mb` (512). Organizations can override them. Each settings file is seeded once, so a database seeded before these export settings existed keeps `export.max_rows` at 50 000 until an administrator changes it, and does not list the other four (the kernel uses their defaults).

## Tables

`import_jobs` (who, plugin, model, mapping, file hash, status, counters, checkpoint) and `import_rows` (per-row outcome with before and after values), in the organization database (migration `039_imports`), and `export_jobs` (who, plugin, model, the plan, format, status, rows, bytes, file, expiry; migration `050_export_jobs`). All three are reserved: plugins cannot read or write them.

## Where it lives

`facets/core/src/import/` (`table.rs` the CSV and XLSX readers, `mapping.rs` guess and coercion, `rows.rs` one row through the write path, `job.rs` the sliced job), `kernel/host/import.rs` (the commands), `facets/report/src/data_export.rs` (the writers, the tiers and their defaults), `facets/kernel/src/export/job.rs` and `facets/core/src/export/job.rs` (the export job), `facets/core_api/src/exports_api.rs` (the download), `capabilities/{import,export}.json`, the scheduler arm in `scheduler/worker.rs`, the dry-run flag in `kernel/host/context.rs` and `db.rs`, SDK `../sdks/rust/src/{import,export}.rs`. HTTP end-to-end checks: `tests/e2e/api_tokens/import_e2e.py` (templates, dry run, run, upsert, undo, rules of an ordinary member, XLSX, 3 000 rows, export round trip).

## Not built

The `import.json` hook file with header aliases and value maps (mappings can carry `values` instead); choosing `link_by` or value maps on the Import screen (it finds links by the target's title field); one file filling several models (import them one after the other, the linked ones first); importing from another system's database directly; recurring imports (a [file watch](watch.md) plus `import::start` does this).

## Decisions

| # | Question | Built as |
|---|---|---|
| 1 | Is a dry run mandatory? | Optional; `import.dry_run_required` makes it mandatory. |
| 2 | Run in the kernel or in a plugin? | Kernel, as the starting person, slice by slice. |
| 3 | Error rows | Collected, with an error file; `stop_on_error` is available. |
| 4 | Undo | Always available (stored before and after values), not tied to History; changed-since records are skipped. |
| 5 | Same file twice | Refused without `force`. |
