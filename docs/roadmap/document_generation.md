---
title: "Document generation"
description: "One facet, facets/document, turns a template and data into a PDF or a Word file. Typst and Word templates first; HTML and CSS later."
section: roadmap
status: proposal
order: 345
---
# Document generation (proposal)

**Status: proposal, nothing built.** `facets/document` is an empty stub. The only PDF the kernel writes today is
the one-page table from `report::export` (`facets/report/src/export.rs`). It is hand-written PDF code using
Helvetica: it stops after 48 lines, cuts each line at 120 characters, and prints any non-ASCII character as `?`.
Invoices, payslips and contracts made by plugins inherit those limits.

This page designs **one facet, `facets/document`, for every generated document**. A plugin gives it a template and
data and gets a file back. [Print](print.md) builds on it for print buttons, archiving and organization templates.

## Two kinds of output

| Kind | Examples | Where |
|---|---|---|
| **Data exports**: rows and columns | CSV, gzipped CSV, XLSX, JSON of a model's records | `export::run` ([Import and export](../architecture/import_export.md)), unchanged |
| **Laid-out documents**: a template filled with data | invoice, payslip, offer letter, contract, statement | **this page**, `document::render` |

`report::export` is between the two: a table of rows the plugin already has. Its XLSX stays as it is. Its PDF is
made by this facet from a built-in table template, so its limits go away without any change to plugins.

## Engines

The template file's extension decides the engine. The choice is made in one place in the facet, so new engines are
added there and nowhere else.

| Template | Output | State |
|---|---|---|
| `.typ` ([Typst](https://typst.app)) | PDF | first |
| `.docx` with `{tag}` placeholders | DOCX | first |
| `.html` + CSS | PDF, DOCX | later: an Aether library for HTML and CSS to PDF and DOCX, being written separately |
| `.docx` | PDF | later, with the HTML library |

A combination that isn't built yet is refused with an error that names it. The kernel never silently falls back to
a different engine.

**Typst** is a typesetting language compiled by a Rust library inside the `aether` binary. It needs no Chrome and no
LibreOffice. It handles multi-page tables with repeated headers, page X of Y, any script (Arabic, Devanagari, CJK)
with right-to-left text, embedded fonts and images, and PDF/A. The data arrives as `sys.inputs`:

```typst
#import sys: inputs
#import "aether.typ": money, date

= Invoice #inputs.number
#inputs.customer.name \ #date(inputs.issued)

#table(columns: (1fr, auto, auto),
  table.header[*Item*][*Qty*][*Total*],
  ..inputs.lines.map(l => (l.item, str(l.qty), money(l.total, inputs.currency))).flatten())
```

**Word templates** are ordinary `.docx` files written in Word or LibreOffice, using docxtemplater's tag syntax:

- `{name}` inserts a value; a tag with no value prints nothing.
- `{#lines}…{/lines}` repeats a table row or paragraph for each item.
- `{^notes}…{/notes}` shows its content only when the value is empty.

Tags work in the body, headers and footers, and still match when Word has split a tag across several runs of text.
An organization can upload its own letterhead as a `.docx` and use it with no developer involved.

## Command

| Command | Capability | Does |
|---|---|---|
| `document::render { template \| template_media, data, format?, files?, filename? }` | `document::render` | returns `{ filename, content_type, data }` (base64), the same shape as `report::export` |

- `template` is a path inside the plugin's `documents/` folder. `template_media` is the media key of an uploaded
  `.docx`, read with the caller's rights on that file, as `media::read` does.
- `data` is any JSON object. **The plugin supplies the data; the command does not read the database.** The plugin
  has already read it as the calling person under record and field rules ([Access](../architecture/access.md)), so documents add no
  second path around those rules. This is also how `report::export` works.
- `format` defaults from the template: `.typ` produces `pdf`, `.docx` produces `docx`.
- `files` maps names a template may load (for example `logo.png`) to media keys. The **kernel** reads them from
  storage with the caller's rights; the renderer never touches storage.
- The result is not stored. A plugin that wants to keep or send it uses `media::store`. Archiving the exact file
  that was sent is part of [Print](print.md).

## Plugin layout

```
my_plugin/
  documents/
    aether.typ                 # helpers shipped by the kernel: money, date, table-of (not a plugin file)
    invoices/standard.typ
    invoices/logo.png          # a file next to a template may be loaded by it
    contracts/offer.docx
    fonts/                     # optional extra .ttf / .otf for this plugin's templates
```

A template may read only its plugin's `documents/` folder and the `files` passed in the request. There is no
network access and no other disk access. Typst package imports (`@preview/…`) are refused; packages Aether needs
(QR codes, barcodes) will be bundled.

Fonts are the ones bundled with the binary plus the plugin's `documents/fonts/`. System fonts are never used, so a
document looks the same on every server.

## Isolation and limits

A Typst template is a small program: it can loop forever or use all the memory it can get. Rendering also parses
files that come from outside, such as uploaded `.docx` files. So rendering **never runs in the server process**:

- The server starts a child of the same binary, `aether __render` (a hidden subcommand). It sends the job on stdin
  and reads the file from stdout. It's still one binary with no extra service, unlike the OCR bridges.
- The child is killed when `document.timeout_secs` (default 20) passes, and its output is refused above
  `document.max_output_mb` (default 25). Its memory is capped by `document.max_memory_mb` (default 512) where the
  platform allows it.
- The child has no database connection, no storage handle and no network. Everything it may read is in the job.

This is how the page fits the roadmap rule "no feature adds a place where a plugin runs unchecked code in the
server". A Typst template does run plugin-supplied code, but in a separate, limited process that can only return
bytes.

## Licenses

Aether is AGPL-3.0. The engines' libraries must be permissively licensed (MIT, Apache-2.0 or similar), so the facet
is also usable in Aether Enterprise. Typst is Apache-2.0.

## Where it is used

- `report::export` (PDF through a built-in table template).
- The sales, purchase and payroll documents of the ERP and HR plugins, which today print through `report::export`
  with no letterhead.
- [Print](print.md): print buttons, batches, archiving and organization overrides.
- Email attachments in `communication::send`, which are not offered yet.

## Build order

1. The facet with the Typst engine; `document::render`; the child process and its limits.
2. Word templates (`.docx` → `.docx`).
3. `report::export` PDF through the facet.
4. Email attachments in `communication::send`.
5. The HTML and CSS library: `.html` → PDF and DOCX, and `.docx` → PDF.
6. Bundled Typst packages (QR codes, barcodes); PDF/A-3 with embedded invoice XML for e-invoicing.

## Not in scope

A visual template designer, XLSX templates (add them when a customer asks), and filling templates in the browser.

## Decide

| # | Question | Proposal |
|---|---|---|
| 1 | One facet for all generated documents, or one per format? | **One facet**, `facets/document`, with the engine chosen by template type. |
| 2 | Which PDF engine first? | **Typst**: in the binary, fast, full Unicode, PDF/A. HTML and CSS follow with Aether's own library. |
| 3 | Who reads the data? | **The plugin**, as the calling person; the command does not read the database. |
| 4 | Where does rendering run? | **A child process of the same binary** with a time, memory and output limit. |
| 5 | Is the file stored? | **No**; the result is returned. Archiving belongs to [Print](print.md). |
