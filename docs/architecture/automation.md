---
title: "Automation: rules that act, assignment, repeats, notifications, approvals"
description: "A business wants to say \"when a deal is won, notify finance and create an invoice draft\", \"assign new tickets in turn to the support team\", \"repeat this invoice every month\", \"a purchase over 5 000…"
section: architecture
status: stable
order: 70
---
# Automation: rules that act, assignment, repeats, notifications, approvals

**Status: partly built.** Build steps 1 to 3 (triggers, `set`, `notify`, `call`, `assign`, schedules, the run log,
dry run, saving at run time, per-company data, message templates in-app and by email), step 4 ([approvals](approvals.md)) and step 5 (repeat) work. To write automations,
follow [the plugin guide](../plugin/automations.md): it describes what exists. The examples below are the design and
use some parts that do not (`create`, `event` and `transition` triggers, `$record.team.lead`). The open
choices were decided on 2026-12-08; see the last section.

A business wants to say "when a deal is won, notify finance and create an invoice draft", "assign new tickets in turn
to the support team", "repeat this invoice every month", "a purchase over 5 000 needs two approvals". Today each
plugin writes this in code with [events](events.md) and the [scheduler](scheduler.md). This page makes it **data an
administrator can read, change, test and switch off**, with the same safety as the rest of the kernel.

## One file per model

`automations/<model>.json` in the plugin (organizations can add their own through [Customization](customization.md)):

```json
{
  "model": "ticket",
  "automations": [
    { "name": "assign_round_robin",
      "on": { "create": true },
      "when": { "assignee": { "null": true } },
      "do": [ { "assign": { "field": "assignee", "from": "role:helpdesk.agent", "strategy": "round_robin" } } ] },
    { "name": "escalate_overdue",
      "on": { "schedule": { "every": "15m" } },
      "when": { "status": { "ne": "closed" }, "due": { "lt": "$now" } },
      "do": [ { "notify": { "to": "$record.team.lead", "template": "overdue" } },
              { "set": { "priority": "high" } } ] }
  ]
}
```

## Triggers (`on`)

`create`, `update` (optionally `fields: [..]` or `to: { state: "won" }`), `delete`, a workflow `transition`, an
`event` from another plugin (`crm.lead_won`), `schedule` (cron or `every`, evaluated over matching records), and
`manual` (a button). Triggers come from the write transaction's outbox, not from polling, so none is missed and none
runs twice.

## Conditions (`when`)

The filter language of [Queries](queries.md), with `$record`, `$old` (value before the change), `$now`, `$actor`. One
language for rules, queries, automations and views.

## Actions (`do`)

| Action | Does |
|---|---|
| `set` | change fields on the record (goes through the normal write: checks, rules, workflow) |
| `create` | create a record in any model the plugin may write |
| `call` | run an [action a plugin offers](#actions-plugins-offer): `{ "call": "<plugin>.<action>", "with": { .. } }` |
| `notify` | in-app, email or SMS using a [template](#templates) |
| `assign` | pick a user: `round_robin`, `least_loaded` (fewest open records matching a filter), `by_field` |
| `webhook` | send a [webhook](api_and_webhooks.md) |
| `approve` | not built: a transition with [`approval`](approvals.md) replaces it |
| `repeat` | schedule a copy of this record (below) |

Each action runs as a scheduler job under the **plugin's grants and the automation's declared acting role**, never
silently as an administrator. Every run is recorded.

## Actions plugins offer

A plugin lists the functions automations may call as `[[automation_action]]` entries in `plugin.toml`, the way
`[[ai_tool]]` offers functions to the assistant:

```toml
[[automation_action]]
name = "create_invoice_draft"
function = "create_invoice_draft"
input = "schemas/invoice_draft_input.json"   # JSON Schema of `with`
capability = "invoice::create"
effects = ["money"]                          # "money" | "message"; feeds cost caps and change control
```

- Only listed functions can be called; `with` is checked against `input` when the plugin loads (values such as
  `$record.customer` are checked by the type of the field they name).
- An automation may call another plugin's action only if that plugin is in its `dependencies` (as `plugins::call`
  requires) and its automation identity holds the action's `capability`.
- The built-in actions (`set`, `notify`, `assign`, ...) are the kernel's own entries in the same list, so a future
  editor shows one catalogue.
- An author who wants a different workflow ships their own automations over the same actions; an administrator
  switches the original ones off per organization. There is no overriding another plugin's automations.
- Steps do not pass results to each other yet (no `$steps.<name>.result`); that is added when a real plugin needs it.

## Assignment

`round_robin` and `least_loaded` keep a small counter per (automation, pool) so concurrent creates are fair; a pool
can respect availability (a user's out-of-office flag or a [calendar](../plugin/pages.md) entry). If nobody
qualifies the record is left unassigned and an alert is raised, not skipped.

## Repeats (auto-repeat)

```json
{ "repeat": { "every": "1 month", "on_day": 1, "until": "2027-12-31", "copy": ["customer","lines"], "reset": { "status": "draft" } } }
```

Creates the next record from the current one on schedule, through the same write path, with a `repeat_of` link. Pausing
or ending is one flag; a missed run is caught up or skipped by a setting (`catch_up`, as the scheduler does).

**Built 2026-12-24**; the keys are in [the plugin guide](../plugin/automations.md#repeats). How it works:

- The action starts a **series** (`repeat_series`) for the record. `repeat_records` says which series a record belongs
  to, so a copy, which often matches the same `when`, goes on with the series instead of starting one.
- Dates are days in the organization's time zone, counted in whole steps from the day the series started: a bill of
  31 January comes on 28 February and again on 31 March.
- When the day comes, the scheduler's sweep puts the newest record of the series in the outbox under a key made of the
  series and the day, and then moves the series on. A crash between the two, or a second server, makes no second copy.
- The copy is made by an ordinary run of the automation: its role, its record rules, the run log and the retries. It
  does not count toward `automation.max_per_hour`, because a refused copy would be missing for good.

## Approvals

**Built 2026-12-18, on its own page: [Approvals](approvals.md).** The summary below is the first sketch; where they
differ, that page is right.

Approvals extend [workflow](rules.md#workflow-states-and-the-moves-between-them) instead of replacing it. A transition may
require an approval step:

```json
{ "name": "approve", "from": ["submitted"], "to": "approved",
  "approval": { "approvers": [ { "role": "finance.manager" }, { "field": "owner.manager" } ],
                "mode": "all", "min": 2, "timeout": "3d", "on_timeout": "escalate" } }
```

The record stays in `submitted` with an open **approval request** until the quorum answers; the last approval performs the
transition inside its own transaction, with all the usual guards. Approvers get a notification and a task list; they
can approve, reject (with a reason) or delegate. Everything is in the record's chatter and the audit. Conditions
choose the chain (`when: { amount: { gt: 5000 } }` adds a second step). An approver cannot approve what they created
(separation of duties, on by default).

## Templates

**Built 2026-12-17.** A template is two keys in the plugin's own
[translation catalogs](localization.md), not a file of its own, so its text is translated, overridden and checked like
the rest of the plugin's text:

```json
{ "notify": { "to": "$record.team.lead", "via": ["app", "email"], "template": "overdue" } }
```

```json
{ "overdue.subject": "Overdue: {title}",
  "overdue.body": "{title} was due {due} and is still {status}." }
```

- `template: "<name>"` reads `<name>.subject` and `<name>.body`. It replaces the inline `title` and `body`; a step has
  one or the other. Inline text keeps its `{{field}}` placeholders and works as before.
- Parameters are the record's fields the automation's role can read, named as in the record (`{title}`), with the ICU
  `plural` and `select` of the catalogs.
- `via` lists the channels: `app` (in-app [notification](notifications.md), the default) and `email`. In-app, the
  subject is the title. Email goes through `communication::send` as plain text, to the address on each recipient's
  account; a recipient without one gets no email, and when nobody has one the email part is refused (`no email`).
- The text is written once, in the server's language (`[i18n] default_locale`), falling back to the plugin's base
  language. Accounts have no language of their own yet; when they do, the same keys are written per recipient.
- Email needs the plugin to hold `communication::send` and `email::send`, and an email provider to be set up; each
  email counts one against `automation.max_messages_per_hour`, as each in-app notice does.
- When the plugin loads (or an automation is saved), a template whose keys are missing from the plugin's base-language
  catalog is refused, and so is `via: ["sms"]`. A dry run shows the subject, the body and who would get it on each
  channel, and sends nothing.
- Not in this step: SMS (accounts have no phone number), a language per recipient, HTML email, attachments, a screen
  to edit templates, and [print templates](../roadmap/print.md). Separate `templates/<name>.json` files were considered
  and dropped: they would keep translations in two places.

## Safety and testing

- **Loops**: an automation's own write can trigger others up to a depth of 4 (as events do); a run that would repeat
  the same (automation, record, state) in one chain is stopped and logged.
- **Limits**: records per run, actions per hour per organization, per-run time.
- **Dry run**: `automation::simulate { name, record_or_filter }` shows which records match and what each action would do,
  and executes nothing. [Verification](../roadmap/verification.md) uses it for change previews.
- **Static checks**: a condition naming a missing field, a `set` that the workflow forbids, or an unreachable
  automation is refused when the plugin loads.
- **Run log**: `automation_runs` with trigger, record, outcome, duration; failures retry like jobs and then notify the owner.
- Administrators can switch an automation off per organization without editing the plugin.

## Commands

| Command | Capability | Does |
|---|---|---|
| `automation::list` / `runs` | `automation::read` | definitions and recent runs |
| `automation::run { name, record }` | `automation::run` | trigger a `manual` one |
| `automation::simulate` | `automation::read` | dry run |
| `automation::enable` / `disable` | `automation::manage` | per organization |
| `approval::*` | `approval::answer` | see [Approvals](approvals.md#commands) |

## Settings and tables

Settings: `automation.max_depth`, `automation.max_per_hour`, `automation.run_keep_days`. Tables: `automation_state`
(enabled, counters), `automation_runs`, `approval_requests`, `approval_answers`, `repeat_series`, `repeat_records`.

## Not in scope

A drag-and-drop flow designer (the JSON is the model; a designer can be a Studio page over it later), arbitrary loops
or variables (this is not a programming language; use a plugin function via `call`), cross-organization automation
([Federation](../roadmap/federation.md)).

## Build order

1. Outbox for triggers, `set`, `notify`, `call`, run log, dry run.
2. Schedule triggers and `assign`.
3. Templates (built; email only, SMS waits for phone numbers on accounts).
4. Approvals (built).
5. Repeat (built).

## Decisions

Agreed 2026-12-08. The system is meant for companies whose controls must hold up in an audit, so each answer goes past
the first proposal where that matters.

| # | Question | Decision |
|---|---|---|
| 1 | Who do actions act as? | **An automation identity per plugin and organization, under a declared role.** Its rights are the plugin's grants narrowed by that role; an organization administrator may narrow them further, never widen them. Never the triggering person (a sales rep who wins a deal still gets the invoice draft without the right to create invoices) and never an implicit administrator. Every write is audited with the automation, its definition version, and the person or event that triggered it. |
| 2 | Are approvals a separate engine? | **No, an extension of workflow transitions, with a real approval request.** It holds the steps, a quorum (N of M approvers), amount thresholds, delegation with an end date, and escalation when it waits too long. An approval is bound to the record version ([History](history.md)): a change after approval voids it and asks again. |
| 3 | Triggers: events or polling? | **Write outbox**, written in the same transaction as the record: a rolled-back write leaves no trigger, a crash loses none. Delivery is at least once; each run carries an idempotency key (automation, record, record version) so a retry never acts twice. |
| 4 | Can an approver approve their own record? | **No, enforced by the kernel (segregation of duties).** The requester, the record's creator and its last editor cannot approve it; delegation to oneself or in a circle is refused; administrators get no bypass. An organization may relax this only through an audited setting, and every approval made under it is flagged in the audit log. |
| 5 | Visual designer in the first release | **No; JSON first**, with load-time checks, `simulate`, the run log, and a read-only diagram of each automation in the admin screen. An editor can come later as a Studio page over the same JSON. |
| 6 | How does `call` reach plugin code? (2026-12-08, later) | **Through declared actions only.** Plugins list `[[automation_action]]` entries with an input schema, a capability and their effects; `call` may name one of the plugin's own or one of a dependency's. No loops, branches or variables between steps; complex logic stays inside one plugin function. |
| 7 | Who builds automations? (2026-12-14) | **The kernel is a generic engine.** Plugins ship automation files or save definitions at run time; editing screens belong to plugins, not the kernel. |
| 8 | What may a saved automation do? (2026-12-14) | **Never more than its creator.** It runs under the automation's identity with the creator's roles and rules as they are at each run, so a lost role is lost here too. This changes decision 1 for saved automations only. |
| 9 | What does `call` require? (2026-12-14) | An action's `capability` is optional and names a kernel capability. Record rules bind what the called function writes. |

Also decided:

- **Definition versions**: each run records the version of the automation it ran; old versions stay readable.
- **Change control**: enabling, disabling or changing an automation is audited; for automations that move money it can
  itself require an approval.
- **Time zones**: schedules run in the organization's time zone, with defined behaviour across daylight-saving changes.
- **Failures**: a run that keeps failing goes to a dead-letter list, its owner is notified, and an administrator can
  retry it by hand.
- **Cost caps**: per-organization limits on actions that cost money or send messages (SMS, email, payments), on top of
  `automation.max_per_hour`.
