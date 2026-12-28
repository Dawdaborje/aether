---
title: "Document generation"
description: "One facet, facets/document, turns a Typst template and data into a PDF: one document with document::render, or a table of any length with export::run. Word and HTML templates are not built."
section: architecture
status: stable
order: 215
---
# Document generation

**Status: built for PDF.** Not built: Word templates, HTML and CSS, email attachments (see *Not built*).

`facets/document` makes every PDF Aether writes. A template is a [Typst](https://typst.app) file, compiled by a Rust
library inside the `aether` binary: no Chrome, no LibreOffice, no extra service.

| You want | Use |
|---|---|
| One document from data the plugin has: invoice, payslip, letter | `document::render` with a template |
| Many records: a list, labels, voucher tickets | `export::run` with `format: "pdf"`, with or without a template. Aether reads the rows |
| A plain table of rows the plugin has | `report::export` with `format: "pdf"` |

## Templates

Templates are `.typ` files in the plugin's `documents/` folder. The folder is installed with the plugin.

```
my_plugin/
  documents/
    invoices/standard.typ
    invoices/logo.png      # loaded with image("logo.png")
    fonts/Brand.ttf        # any .ttf, .otf or .ttc here can be used by its family name
```

The data is `sys.inputs.data`:

```typst
#let data = sys.inputs.data
#set page(paper: "a4", footer: context align(center)[Page #counter(page).display() of #counter(page).final().first()])
#image("logo.png", width: 3cm)
= Invoice #data.number
#data.customer

#table(columns: (1fr, auto, auto),
  table.header[*Item*][*Qty*][*Total*],
  ..data.lines.map(l => (l.item, str(l.qty), l.total)).flatten())
```

Texts, whole numbers, decimals, lists and objects arrive as Typst values; `null` is `none`. A mistake is answered with
its file, line and column.

A template may load only the files of its plugin's `documents/` folder and those passed in `files`. Typst packages
(`@preview/…`) are refused. System fonts are never used, so a document looks the same on every server. The binary brings
Libertinus Serif, New Computer Modern and DejaVu Sans Mono; for other scripts, such as Chinese, put a font in the folder.

## `document::render`

`document::render { template, data, files?, filename?, format? }`, capability `document::render`, answers
`{ filename, content_type, data }` with `data` in base64. A page button whose function returns that downloads the file.

- `template` is a path inside `documents/`.
- `files` maps names a template loads to media keys. They are read as `media::read` does, and need that capability.
- `format` is `pdf`, the default and the only one.

It does not read the database: the plugin has read the data as the person asking, under their record and field rules.
Nothing is stored; use `media::store` to keep the file.

## Large tables: `export::run`

```json
{ "model": "voucher", "filter": { "batch": "B7" }, "fields": ["code", "plan"], "format": "pdf", "template": "tickets.typ", "title": "Vouchers" }
```

The plugin names the model, the fields and the template; Aether reads the rows as the person asking and writes the
file, in the background for a large one, as described in [Import and export](import_export.md). Without `template` it is
a plain table.

Rows are rendered 2 000 at a time and the parts joined. The template is run once for each part, with:

| `data.` | |
|---|---|
| `title`, `columns` | the title, and `{ field, label }` of each field asked for |
| `rows` | the rows of this part |
| `first_row`, `first_page` | the number, from 1, of its first row and first page |

Put `#metadata(none)<row>` once in every row, and keep a row on one page (`breakable: false`). Aether then moves the
rows of a part's last, half-full page to the next part, so only the end of the file has a page that is not full.
A template without the marks still prints every row, but each part starts on a new page.

```typst
#let data = sys.inputs.data
#set page(paper: "a4", margin: 1cm)
#grid(columns: (1fr, 1fr, 1fr), gutter: 4mm,
  ..data.rows.map(row => block(breakable: false, width: 100%, stroke: 0.5pt, inset: 4mm)[
    #metadata(none)<row>
    #strong(row.code) \ #row.plan
  ]))
```

Measured on a laptop with an optimized build, 5 columns, without the time to read the rows from the database:

| Rows | Pages | File | Seconds |
|---:|---:|---:|---:|
| 200 | 5 | 34 KB | 0.1 |
| 10 000 | 218 | 847 KB | 3.8 |
| 50 000 | 1 087 | 4.2 MB | 19.1 |

No process used more than 160 MB. That is about 0.38 s for 1 000 rows. A background export has 105 seconds by default,
reading included, so on this machine a PDF of up to about 200 000 rows (some 4 300 pages) finishes. Above that, narrow
the filter, use csv or raise `lease_secs`.

## Isolation and limits

A template is a small program: it can loop forever or use all memory. So it never runs in the server process.

- The server starts a child of the same binary, `aether __render`, sends the job on stdin and reads the file from stdout.
- The child is stopped after 20 seconds, may use 1 GB of memory (not limited on Windows), and may write 25 MB. For a
  large table these apply to each part.
- It has no environment variables, no database, no storage and no network. Everything it may read is in the job.
- Two documents are rendered at once; others wait.

## Licenses

Aether is AGPL-3.0. The libraries here must be permissively licensed, so the facet is usable in Aether Enterprise.
Typst is Apache-2.0 and `lopdf`, which joins the parts, is MIT.

## Not built

- Word templates (`.docx` with `{tag}` placeholders) to DOCX.
- HTML and CSS to PDF and DOCX, with a library of Aether's own; then `.docx` to PDF.
- Attachments in `communication::send`.
- Bundled Typst packages (QR codes, barcodes), and PDF/A-3 with embedded invoice data.
- Print buttons, archiving and organization templates: see [Print](../roadmap/print.md).
