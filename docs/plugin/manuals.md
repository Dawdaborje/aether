---
title: "Manuals and glossary"
description: "A plugin ships end-user manuals and glossary terms in a manuals/ folder. They open from the manual button on the pages they name and are listed on the /manuals page, for the people who may open those pages."
section: plugin
status: stable
order: 48
---
# Manuals and glossary

Plugins can ship help for the people who use them: **manuals** (markdown pages) and a **glossary** of the words the
plugin uses. A manual tied to a page opens from the manual button (the book icon) in the top bar of that page, or
with the `?` key. Every manual a person may read is listed on the `/manuals` page, with search and the glossary.

Manuals are for end users. Documentation for developers who build on a plugin is `[docs]` (see the plugin guide).

## The `manuals/` folder

A `manuals/` folder in the plugin means it has manuals. There is no `plugin.toml` key.

```text
my_plugin/
  plugin.toml
  pages/contacts.xml
  assets/screens/contacts-list.png
  manuals/
    README.md                # slug "index": a general manual
    contacts.md              # slug "contacts"
    importing/README.md      # slug "importing"
    importing/csv.md         # slug "importing/csv"
    glossary.toml
    fr/contacts.md           # French version of contacts.md
    fr/glossary.toml         # French terms, matched by id
```

`aether --gen plugin` (and the `scaffold_plugin` tool) creates `manuals/getting_started.md` to start from.

- **Slugs** are the path without `.md`. A `README.md` takes its folder's slug; the top-level one is `index`.
- **Translations.** A top-level folder named like a language (`fr`, `pt-BR`: `^[a-z]{2,3}(-[A-Z]{2})?$`) holds
  translations. A file there replaces the file at the same path for people using that language, and falls back to
  it otherwise. A translation with no default file is an error.

## A manual

```markdown
---
title: Working with contacts
summary: Create, find and merge contacts.
pages: /crm/contacts, /crm/contacts/{id}
order: 10
---
# Working with contacts

Click **New** to create a contact. See [importing from CSV](importing/csv.md).

![The contacts list](../assets/screens/contacts-list.png)
```

| Key | Meaning |
|---|---|
| `title` | Shown in lists and as the heading. Default: the first `#` heading, else the file name. |
| `summary` | One line under the title in lists. Optional. |
| `pages` | The pages the manual is for: comma-separated routes with the syntax of `<page route>` (`{name}` allowed). They may be this plugin's pages, another plugin's pages, or the kernel's screens (`/apps`, `/profile`, `/users`, `/roles`, `/desk/settings`, ...). Without `pages` the manual is **general**: listed on `/manuals`, never in a page's panel. |
| `order` | Sort key inside the plugin. Default: `index` first, then the files in order. |

- `pages` is read from the default file only. A translation that sets it is an error.
- **Links** to other manuals of the plugin are relative `.md` links. They are checked when the plugin loads; a
  broken one is an error. Links to other plugins' manuals are not supported.
- **Images** must be in the plugin's `assets/` folder (`../assets/...`). Any other image is an error.
- Web links (`https:`) open in a new tab.
- A numbered list (`1.`, `2.`, ...) at the top level of a manual is shown as **steps**: numbered circles joined
  by a line. When a step's first paragraph is followed by more text, that first paragraph is the step's title.
  Nested numbered lists stay plain.
- Raw HTML is shown as text. Everything is rendered and cleaned on the server.

## `glossary.toml`

```toml
[[term]]
id = "lead"                       # [a-z0-9_]+, unique in this plugin; translations match it
term = "Lead"
aliases = ["Prospect"]
definition = "A person or company that **might** buy, before any [opportunity](#opportunity) exists."
pages = ["/crm/leads", "/crm/leads/{id}"]   # optional, as in a manual
see = ["opportunity"]             # related terms of this plugin
manual = "leads"                  # optional: a manual of this plugin to "Read more"
```

- `definition` is one paragraph of markdown: bold, italic, code and links. `#id` links point to another term of
  the plugin. At most 1000 characters.
- A translation (`fr/glossary.toml`) may hold only `id`, `term`, `aliases` and `definition`, for ids that exist.
- Terms with `pages` are listed in the panel of those pages; every visible term is on `/manuals/glossary`.
- Two plugins may define the same word: both are shown, each with its app's name.

## Who sees what

A person sees a manual or term only if they may open at least one of the pages it names, by the same check the
page itself uses (its roles, the plugin being enabled in the organization). On a page's panel, they see the
manuals and terms that name that page. General manuals and terms (no `pages`) are for every signed-in member.
Anything else is answered as not found, so its existence is not revealed. People who are not signed in see no
manuals.

So a manual attached to another plugin's page shows only while both plugins are enabled, and only to people
who may open that page.

## Checks when the plugin loads

`aether --load-plugins --dry-run` and the `validate_plugin` tool check the manuals:

- **Errors** (the plugin does not load): a broken link, a translation with no default file, `pages` in a
  translation, an image outside `assets/`, an unknown term id in `see` or a translation, a manual named in
  `manual` that does not exist, a route that does not parse, and a route that looks like one of this plugin's
  (same first segment) but is none of its pages.
- **Warnings**: a route of another plugin or a kernel screen. It cannot be checked at load; it is checked when
  someone opens the page.

Limits: the same as `[docs]` (number of files and bytes, all languages together), and at most 500 terms.

## The kernel's manuals

The kernel ships manuals for its own screens in the same format (`facets/core/manuals/`), under the app name
"Aether". A plugin may add its own manuals to a kernel screen by naming its route in `pages`.

The design is in "Manuals and glossary" in the architecture documentation.
