---
title: "Data isolation"
description: "Who a plugin's records belong to: the organization, one scope such as a company, one person, or every organization. Where each kind is stored and how the kernel keeps them apart."
section: architecture
status: stable
order: 135
---
# Data isolation

A plugin declares in its manifest who its records belong to. The kernel then decides where the records are stored,
which ones a call can reach, and how jobs and caches treat them. The plugin never chooses a database itself and
cannot reach records outside its isolation.

```toml
[data]
isolation = "organization"      # organization (default) | user | platform | "<plugin>.<scope>"
applies_to_models = "all"       # or a list of model names
see_all_roles = ["reviewer"]    # only with isolation = "user"
```

Isolation decides **where records live and whose they are**. Who may see and change which of them, within that, is
decided by roles and [record rules](rules.md), the same as for any model.

## Choosing one

| Isolation | Belongs to | Use it for | Who sees a record |
|---|---|---|---|
| `organization` (default) | the organization | business data shared by the staff: customers, invoices, products, tickets | whoever the roles and record rules allow |
| `<plugin>.<scope>` | one key of a scope, such as one company | business data that each company keeps apart: its ledger, its tickets, its stock | people working in that company, then roles and rules |
| `user` | one person | data that is private by nature: personal notes, drafts, saved searches, a personal dashboard | the person who made it (plus read-only `see_all_roles`) |
| `platform` | every organization | reference data no organization owns: currency or country lists, a shared template library | everyone the rules let read it; written only by the kernel |

**`user` is not for business records.** With `user`, a record created by A is invisible to B whatever B's role or
permissions, and admins see only their own records too. If B should see A's records when B has the right role, keep
the model at `organization` (or a company scope) and say it with a record rule. The model needs a field naming the
person (here `owner`, which the plugin fills in when it creates the record; there is no built-in one):

```json
"access": [
  { "name": "own", "operations": ["read", "write"], "when": { "owner": "$user" } },
  { "name": "managers", "roles": ["sales.manager"], "operations": ["read", "write"] }
]
```

`see_all_roles` is the one way into another person's `user` records: its holders read them and change none. If a plugin
needs more than that, its data is not personal and `user` is the wrong choice.

## Where records live

One SurrealDB server holds every database. Namespaces separate the platform from each organization.

```
namespace core                 namespace <org>
  main    kernel tables          core      the organization's records (organization isolation)
  shared  platform records       co_<key>  one company's records (a scope), one database per key
```

* **organization**: the organization's database, as every model was before isolation existed.
* **`<plugin>.<scope>`**: a database of its own for each key, `co_<key>` in the organization's namespace. The key comes
  from the scope's provider plugin (below). The kernel creates the database and its tables when the provider
  announces a key (`org::scope_database`), and gives it the models of every installed plugin kept in that scope.
* **user**: the organization's database. Each record carries the account that made it in a hidden `_owner` column, which
  the kernel adds when the plugin is installed or upgraded. It is never returned and a plugin cannot set it.
* **platform**: the `shared` database of the platform namespace, made the first time a plugin needs it. One copy serves
  every organization. (Several organizations in one installation are part of Aether Enterprise.)

## What a call can reach

The kernel applies isolation to every database command (`db::get`, `db::find`, counts, aggregates, writes, history,
links and reports), so a plugin cannot forget it.

* **organization**: the record rules only.
* **A scope**: the call goes to the database of the key the person is working in, and to no other. With no key
  selected, the call is refused.
* **user**: the rules, narrowed to `_owner = <the caller>`. A visitor who is not signed in has no records. A holder of
  one of `see_all_roles` reads without that narrowing. A new record gets the caller as its owner.
* **platform**: reads follow the rules, from any organization. Creating, changing or deleting is refused unless the call
  is the kernel's own (a seed, a job), whatever the caller's roles.

The kernel's own calls (background jobs, scheduled tasks, seeds) are not held to record rules. They see every person's
`user` records and write `platform` records. A job queued with `run_as` runs as that person and is held to everything
above.

## Scopes and their provider

A scope is provided by a plugin (the `company` plugin provides `company.company`). The kernel knows nothing about
companies: it asks the provider, through functions named after the scope.

| Function | Answers |
|---|---|
| `rule_scope_<scope>_current` | the key the caller works in |
| `rule_scope_<scope>_allowed` | the keys the caller may work in |
| `rule_scope_<scope>_default` | where a caller with no key of their own (a visitor) is served |
| `rule_scope_<scope>_keys` | every key, `[{ key, ... }]`, for jobs that run once per key |
| `rule_scope_<scope>_choices` | the keys a person may switch between, for the company switcher |

Answers are worked out once per request and shared by every plugin the request calls. The details of roles given for
one scope and the company switcher are on the [access page](access.md).

**Visitors.** Someone who is not signed in is served in the default key. The provider can send them into another key for
the rest of the request with `org::visit_scope` (a company's public pages at an address of its own). Only the provider
may call it, and never for a signed-in person, who works in the key they chose.

## Jobs

A job queued by a plugin that keeps its data in a scope is stamped with the key the request was working in, and runs
there. A recurring task is queued by no request, so the scheduler runs it once for every key the provider lists
(`rule_scope_<scope>_keys`), each in its own database. See [the scheduler](scheduler.md).

## Links between records

A link must point at a record its readers can reach:

* A model kept for the whole organization cannot link a model kept per scope (checked when the plugin is loaded). The
  other way round is fine: a company's ticket may point at an organization-wide customer.
* A `platform` model may link only to the same plugin's other `platform` models. Any model may link to a `platform`
  record.
* Links that cross databases are checked before the write, in each database the target may be in. Links within one
  database are checked inside the write's transaction.

## Caching

Cached reads ([Mantle](mantle.md)) are kept apart the same way: per organization, per key of a scope (`<org>#<key>`),
and one shared cache for `platform` records. Cached results of `user` models are kept per person, because the
caller's owner condition is part of the cache key. A write invalidates only its own partition. An organization-wide
invalidation also reaches that organization's company partitions.

## Changing a model's isolation

* **To a scope**: `aether --migrate-scopes --org <org> --layout-backup <dir> --default-company <key>` exports the
  organization, then copies each key's records into its database. The old rows stay until
  `aether --finish-scopes --org <org>`.
* **To `user`**: existing records have no owner, so only the kernel's jobs see them until a job gives them one.
* **To `platform`**: the tables are made in the shared database; records already in organizations are not moved.

## Limits

* One `db::transaction` cannot span two databases: two keys of a scope, a key and the organization, or the shared
  database and anything else.
* `platform` tables follow the newest version of the plugin installed or upgraded anywhere. Organizations on different
  versions share one table layout. Fields an organization adds to a model do not reach `platform` models.
* Only the kernel writes `platform` records. There is no screen for platform developers to edit them yet.
