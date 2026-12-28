// The table Aether prints when the caller gives no template: a title, a header repeated on every page, the rows.
#let data = sys.inputs.data
#let columns = data.columns
#set page(
  paper: "a4",
  flipped: columns.len() > 6,
  margin: (x: 14mm, top: 14mm, bottom: 16mm),
  footer: context align(right, text(size: 8pt, fill: luma(90))[#counter(page).get().first()]),
)
#set text(size: if columns.len() > 12 { 6pt } else { 9pt }, hyphenate: true)
#counter(page).update(data.first_page)
// A long word (an id, a link) may break anywhere instead of running into the next column.
#show regex("\S{18,}"): word => word.text.clusters().join(sym.zws)
#let shown(value) = if value == none { "" } else if type(value) == str { value } else if type(value) in (dictionary, array) { json.encode(value, pretty: false) } else { str(value) }

#if data.first_row == 1 { block(below: 5mm, text(size: 15pt, weight: "bold", data.title)) }
#table(
  columns: columns.map(_ => 1fr),
  stroke: (x: none, y: 0.4pt + luma(200)),
  inset: (x: 1.5mm, y: 1.6mm),
  table.header(..columns.map(c => table.cell(fill: luma(238), strong(c.label)))),
  ..data.rows.map(row => columns.enumerate().map(((i, c)) => {
    let value = row.at(c.field, default: none)
    table.cell(
      breakable: false,
      align: if type(value) in (int, float) { right } else { left },
      // The mark says which rows are on the last page (see `Parts`).
      if i == 0 [#metadata(none)<row>#shown(value)] else { shown(value) },
    )
  })).flatten(),
)
