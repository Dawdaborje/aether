---
title: "Automations"
description: "Rules in a plugin that act on their own when a record is written, on a schedule, or when a person presses a button: set fields, notify people, assign work and call plugin functions."
section: plugin
status: stable
order: 65
---
# Automations

A file in `automations/` says what happens to a model's records without anyone calling code: when a record is
written, on a schedule, or by hand. The kernel runs it, checks it like any other write, and keeps a run log. The
design and its limits are in [Automation](../architecture/automation.md).

## An example

A ticket is given to the helpdesk in turn, a ticket left open past its due time is raised, and the person who
reported it hears when it is solved.

`plugin.toml`:

```toml
[plugin]
name = "helpdesk"
label = "Helpdesk"
version = "0.1.0"
script = "main.rhai"
capabilities = ["db::query", "db::mutate"]
access_models = [{ name = "ticket", permissions = ["read", "write"] }]

[[roles]]
name = "agent"
label = "Agent"

[[roles]]
name = "lead"
label = "Lead"

[[roles]]
name = "robot"
label = "Automations"
```

`models/ticket.json`:

```json
{ "model_id": "mdl_1f9c2b7a40", "name": "ticket", "fields": [
  { "id": "fld_3a81d0c5e2", "name": "title", "type": "string" },
  { "id": "fld_9b64f2a7d1", "name": "status", "type": "string" },
  { "id": "fld_c07e5b3f98", "name": "priority", "type": "string" },
  { "id": "fld_52d9a1e6b4", "name": "due", "type": "datetime" },
  { "id": "fld_e8403c9a17", "name": "assignee", "type": "string" },
  { "id": "fld_6b1f7d2c85", "name": "reporter", "type": "string" }
] }
```

`automations/ticket.json`:

```json
{
  "model": "ticket",
  "automations": [
    { "name": "take_turns", "act_as": "robot",
      "on": { "create": true },
      "when": { "assignee": { "null": true } },
      "do": [ { "assign": { "field": "assignee", "from": "role:agent", "strategy": "round_robin" } } ] },
    { "name": "escalate", "act_as": "robot", "owner_role": "lead",
      "on": { "schedule": { "every": "15m" } },
      "when": { "status": { "ne": "solved" }, "priority": { "ne": "high" }, "due": { "lt": "$now" } },
      "do": [ { "set": { "priority": "high" } },
              { "notify": { "to": "role:lead", "title": "Overdue: {{title}}", "body": "Nobody solved it in time." } } ] },
    { "name": "tell_reporter", "act_as": "robot",
      "on": { "update": { "fields": ["status"] } },
      "when": { "status": "solved" },
      "do": [ { "notify": { "to": "$record.reporter", "title": "Solved: {{title}}", "body": "Your ticket is solved." } } ] }
  ]
}
```

## The file

| Key | What it is |
|---|---|
| `name` | unique in the plugin |
| `act_as` | the role of the plugin the run acts under; it is not a person, so nobody is given it |
| `owner_role` | told when a run has failed for the last time |
| `on` | `create`, `update` (`true`, or `{ "fields": [...] }`), `delete`, `schedule` (`cron` or `every`), `manual` |
| `when` | a filter as in [Queries](../architecture/queries.md), with `$record.<field>`, `$old.<field>`, `$now`, `$actor` |
| `do` | the actions, in order |

| Action | Does |
|---|---|
| `set` | changes fields of the record; needs `db::mutate` |
| `assign` | gives a `string` field to a holder of `from: "role:<name>"`, by `round_robin` or `least_loaded`; needs `db::mutate` |
| `notify` | `to` is `role:<name>`, `user:<id>` or `$record.<field>` (one or a list); `title` and `body`, or a `template`; `via` is `["app"]` (the default), `["email"]` or both; `title`, `body` and `link` take `{{field}}` |
| `call` | runs `<plugin>.<action>`, an `[[automation_action]]` of this plugin or a dependency, with `with` |
| `repeat` | makes the record again on the calendar ([below](#repeats)); needs `db::mutate` |

### Repeats

An invoice marked `monthly` comes back on the first of each month as a new draft:

```json
{ "name": "monthly", "act_as": "robot", "on": { "create": true, "update": true }, "when": { "monthly": true },
  "do": [ { "repeat": { "every": "1 month", "on_day": 1, "until": "2027-12-31",
                        "copy": ["customer", "monthly", "lines"], "reset": { "status": "draft", "date": "$today" } } } ] }
```

| Key | What it is |
|---|---|
| `every` | `1 day`, `2 weeks`, `1 month`, `1 year`: counted from the day the series starts |
| `on_day` | with months and years, the day of the month; a month without it uses its last day |
| `until` | the last day a copy may be made (optional) |
| `copy` | the fields taken over, child rows included; anything not named starts empty or with its default. Numbers from a sequence, calculated fields and `many2many` fields cannot be copied |
| `reset` | fields given a value of their own, as in `set`; `$today` is the day the copy is made. A workflow field must get a state new records may start in |
| `catch_up` | after the server was down: `once` (the default) makes one copy for all that was missed, `skip` none |

- The first copy comes on the first date after the day the automation ran. Each copy is made from the newest one, so a
  price changed in March is the price in April. If the newest was deleted, the first record is copied.
- A model with a `link` field named `repeat_of` to itself gets the record each copy was made from.
- A record starts one series per automation, and a copy starts none. When the day comes `when` is not asked again: stop
  a series with `automation::repeat { id, active: false }`, or switch the automation off to pause all of them.
- An automation has at most one `repeat`. Actions beside it run when the series starts, not for each copy.

### Message templates

A `notify` can name a template instead of writing its text. The template `late` is two keys of the plugin's
[translation catalogs](../architecture/localization.md), `late.subject` and `late.body`, so it is translated like the
rest of the plugin's text:

```json
{ "notify": { "to": "role:lead", "template": "late", "via": ["app", "email"] } }
```

```json
{ "late.subject": "Late: {title}", "late.body": "{title} is late" }
```

- Parameters are the record's fields the run may read, written `{title}`, with the catalogs' `plural` and `select`.
- The text is written in the server's language (`[i18n] default_locale`); a key missing there comes from the plugin's
  base language. A template whose keys are not in the base-language catalog is refused when the plugin loads.
- In-app, the subject is the title. Email is plain text, sent to the address on each person's account; someone with
  none gets no email. Email needs `communication::send` and `email::send` and an email provider set up; when it
  cannot be sent the step is traced `refused` (`capability`, `email is not set up`, `no email`) and the run goes on.
- Each person told on each channel counts one toward the hourly message cap.
- SMS is not available yet: accounts have no phone number.

A function offered to `call` is declared in `plugin.toml`; `input` is a JSON Schema file, `capability` (optional) is one
the automation's plugin must have, and `effects` (`money`, `message`) count the call toward the hourly message cap.

```toml
[[automation_action]]
name = "invoice_draft"
function = "invoice_draft"
input = "schemas/invoice_draft.json"
effects = ["money"]
```

The function receives the record as the automation may read it (`record`, `before`), `automation`, `run` and the
`with` values.

## What a run may do

A run has the rights of its role and no more: record rules, field rules, checks and workflow moves apply to its
writes, and a field its role may not read is empty in messages. A run whose action is refused stops and is not
retried; a run that fails (the database was busy) is retried like a job.

A model kept per company is handled in the company of the record, and only people let into that company are told or
assigned. Records shared by every organization can be watched, but only the kernel changes them, so `set` and
`assign` on them are refused.

## Automations saved while running

A plugin can offer its own editing screen and save definitions with `automation::save`
(see [Kernel commands](commands.md)). A saved automation has no `act_as`: it runs with the rights of the person who
saved it, as they are at each run, and only for records that person can read. It cannot use the `delete` trigger.

On a model kept per company it also belongs to the company the person was working in when saving: it runs only there,
and is listed only there. An administrator can save one for every company with `everywhere: true`. `label` is the name
people see; `name` must stay unique in the plugin.
