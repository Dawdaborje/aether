---
title: "Approvals: moves that wait for people to agree"
description: "A workflow move can require approval: the record waits with an open request until the approvers agree, and the last approval makes the move. Steps, quorum, delegation, deadlines, separation of duties, and a change voids the approval."
section: architecture
status: stable
order: 71
---
# Approvals: moves that wait for people to agree

**Status: built 2026-12-18.** Part of [Automation](automation.md) (build step 4). To use it in a plugin, follow
[the plugin guide](../plugin/approvals.md).

A business wants "a purchase needs the requester's manager, and above 5 000 also two of the three finance
managers", and it wants that to hold up in an audit: nobody approves their own request, an administrator cannot skip
it, an approval given for 4 000 does not count once the amount says 9 000, and every answer can be shown later.

Today a plugin writes this as plain [workflow](rules.md#workflow-states-and-the-moves-between-them) moves with
`roles` and a `when`, which says who *may* approve but not that enough people *did*, and an administrator is exempt.
This page adds approvals to the workflow, in the kernel, for every plugin, with the approver's screens in the kernel's
own web app.

## Goals

- A transition can require approval. The record waits in its state with an open **approval request**; when the last
  required approval arrives the kernel makes the move, with the usual checks.
- Steps in order, each with its approvers and a quorum (`min` of them); a step can apply only above a condition
  (`amount > 5000`).
- Approve, reject with a reason, or delegate. Standing delegation while away, with an end date.
- A deadline per step that reminds, escalates or rejects.
- Separation of duties enforced by the kernel, with no administrator bypass.
- Bound to the record as it was when asked: a change voids the answers and asks again.
- Every request, answer, delegation, escalation and void is in the audit log and, when the model has
  [chatter](chatter.md), in the record's thread. Approvers are notified.
- Approvers work in one place: **My approvals** beside notifications, and an approval panel on the record's page.

## Not goals (and anti-goals)

- Not a separate workflow engine: approvals belong to transitions. No approvals on records without a workflow.
- No org chart in the kernel. "The requester's manager" is a field on the record that the plugin fills (from its own
  employee data); the approval names the field.
- No parallel branches or loops between steps; steps run one after another.
- Not the automation `approve` action listed in the automation design: a transition with `approval` replaces it.
- Change control (an approval to switch on an automation that moves money) comes later, built on this.
- **Anti-goals:** an approval that can be given by the person who asked, counted twice, given for a record that has
  changed since, or skipped by anyone, including an administrator or a plugin's own code.

## In the rule file

The `approval` of a transition. A single step can be written without `steps`:

```json
{ "name": "approve", "label": "Approve", "from": ["submitted"], "to": "approved",
  "approval": {
    "steps": [
      { "name": "manager", "approvers": [{ "field": "manager" }], "min": 1 },
      { "name": "finance", "when": { "amount": { "gt": 5000 } },
        "approvers": [{ "role": "finance_manager" }], "min": 2 }
    ],
    "timeout": "3d",
    "on_timeout": { "escalate": [{ "role": "finance_director" }] },
    "on_reject": "reject"
  } }
```

| Key | Meaning |
|---|---|
| `steps[].approvers` | who may answer: `{ "role": "<name>" }` (holders of a role of this plugin), `{ "field": "<f>" }` (the user id in a `string` field of the record), `{ "user": "<id>" }` |
| `steps[].min` | how many approvals the step needs; default 1. More than the approvers there are at the time: the step is refused when the request opens, and the request says so |
| `steps[].when` | the step applies only when the record matches (same filter language and `$variables` as `when` in rules); checked when the request opens |
| `timeout` | per step, from when it starts: `30m`, `8h`, `3d` |
| `on_timeout` | `{ "remind": true }` (notify again, default), `{ "escalate": [approvers] }` (these are added to the step's approvers and told), or `"reject"` |
| `on_reject` | a transition of the same workflow the kernel makes when someone rejects (`reject` → `rejected`); none: the request closes and the record stays where it is |

Checked when the plugin loads: roles exist, fields are `string` fields of the model, `when` names real fields,
`on_reject` names a transition out of the same `from` states, `min ≥ 1`, durations parse.

## How a request runs

1. **It opens** when a record arrives in (or is created in) a `from` state of a transition with `approval`, and that
   transition's own `when` holds. The write leaves a line in the automation outbox in its own transaction; the worker
   opens the request from it a moment later.
   It records the **requester** (who made that write), the record's **version** (below), and the steps that apply.
2. **A step starts**: its approvers are worked out *now* (role holders, the user in the field, standing delegations
   applied, people barred by separation of duties left out, only people let into the record's company), each is
   notified, and its deadline is set. A step with fewer possible approvers than `min` cannot be met: the request
   is **stuck** and the requester and the plugin's administrators are told (it waits; an administrator can fix the
   roles and press **Recheck**, or the requester can withdraw it).
3. **An answer**: `approve` or `reject` (a reason is required to reject). One answer per person per step; changing
   one's mind is not possible, withdraw and ask again instead. The kernel checks the version first (below).
4. **Enough approvals** (`min`): the next step starts. After the last step the kernel makes the move as the
   **approval** (an actor of its own, named in the audit with the approvers), so field rules, checks and the
   workflow's `when` still apply. If the move is refused at that moment the request closes as `failed`, saying why.
5. **A rejection**: one rejection by an approver of the current step ends the whole request, even when the step
   needs several approvals: it closes `rejected`, and with `on_reject` the kernel makes that move. Without
   `on_reject` the record stays where it is, and a new request is opened with `approval::request`.
6. **Withdraw**: the requester (or an administrator) closes it `withdrawn`; moving the record out of the `from` state
   by another transition withdraws it too.

A request is one of `open`, `stuck`, `approved`, `rejected`, `withdrawn`, `failed`. (A change to the record voids
answers, not the request: it starts again.) At most one request is
open per record and transition.

**The move cannot be made any other way.** A write that sets the state to the `to` of a transition with `approval`
is refused for everyone, administrators and the kernel's other jobs included; only the request makes it.
`db::transitions` does not list such a move. Where a request is not yet open (the record reached the state before the
plugin added `approval`, or the last request ended), `approval::of` names the move under `askable` and the panel shows
**Ask for approval** to people who could have brought the record there.

## Bound to the record: changes void the answers

The request keeps the record's **version**: the latest [History](history.md) version id when the model keeps history,
otherwise a hash of the record's stored field values. A write to the record while a request is open that changes
its stored values (other than the kernel's own approval writes; writing the same values again is not a change) is a
change: the answers so far are **voided** (kept, marked void), the request
starts again at its first step, and the approvers are told why. An answer that arrives for an older version is
refused ("the record changed; look again").

## Separation of duties

- These people can never approve a request: the **requester**, the record's **creator**, and its **last editor**
  before the request opened or was last voided. Records do not store who made or changed them, so the kernel takes
  both from the [audit log](audit_chain.md), which has every write with its actor. Nobody approves twice in one
  request, across steps too.
- Delegating to oneself, to someone barred above, or into a circle is refused.
- **No administrator bypass.** An administrator can withdraw a request, press Recheck, and see everything; they
  cannot answer unless they are an approver like anyone else.
- An organization can relax the first rule with the setting `approval.allow_self` (default off). Changing it is
  audited, and every approval given under it is flagged `self_approved` in the request and in the audit log.

## Delegation

- **One request**: an approver hands their place in the current step to someone else (`approval::delegate`). The
  delegate must be let into the record's company and not barred. The handover is recorded.
- **While away**: a person delegates all their approvals to someone until a date (`approval::away { to, until }`).
  Steps that start while it lasts ask the delegate; requests already waiting on the person move to the delegate when
  it is set. It ends on its own at `until` or when withdrawn. A chain (A away to B, B away to C) is followed, a circle
  is refused when it is set.

## Deadlines

A worker sweep (as automation schedules do) finds steps past their deadline: `remind` notifies the approvers again
(at most once per deadline period), `escalate` adds the listed approvers to the step and tells them, `reject` closes
the request as rejected by the deadline (no person), making `on_reject`. Deadlines count wall-clock time.

## Where approvers answer (kernel web app)

- **My approvals**: a page and a count beside the notifications bell: the requests waiting on me, across every
  plugin, with the record's title, the requester, the step, how long it has waited and its deadline; Approve and
  Reject in place, and a link to the record. A second tab: requests I asked for, and their state.
- **Approval panel on the record's page**, shown to anyone who may read the record when it has a request: the steps,
  who answered what and when (with reasons), who is still to answer, the deadline, and for an approver Approve /
  Reject / Delegate; for the requester Withdraw; for an administrator Withdraw and Recheck.
- **Away**: in the person's own settings, "Approve for me while I am away": who, until when.

## Commands

| Command | Who | Does |
|---|---|---|
| `approval::pending` | the person | the requests waiting on them (and, with `mine: true`, the ones they asked for) |
| `approval::of` `{ model, id }` | anyone who may read the record | the record's requests with steps and answers |
| `approval::answer` `{ request, decision, reason }` | an approver of the current step | approve or reject |
| `approval::delegate` `{ request, to }` | an approver of the current step | hand over their place |
| `approval::withdraw` `{ request }` | the requester or an administrator | close it |
| `approval::recheck` `{ request }` | an administrator | work the current step's approvers out again (after roles changed) |
| `approval::request` `{ model, id, transition }` | who could have moved the record into the state | open a request for a record that reached the state before `approval` existed |
| `approval::away` `{ to, until }` / `approval::back` | the person | standing delegation |

A plugin's functions call them with capability `approval::answer` (and act for the person calling them, never as
the plugin). The web app reaches them through kernel routes.

## Notifications, history, audit

- In-app [notifications](notifications.md) to each approver when a step starts, on a reminder, escalation, void or
  delegation to them; to the requester when the request ends. Email as well when the organization turns on
  `approval.email` and email is set up, with the kernel's own text in the person's language as the server's.
- The record's [chatter](chatter.md) (when on) gets a `system` line for each event: requested, approved by, rejected
  by (with reason), delegated, escalated, voided (what changed), approved/moved, withdrawn.
- The [audit chain](audit_chain.md) gets every event with the request id, the record version, the step and the person.

## Tables and settings

Organization database: `approval_requests` (record, model, plugin, transition, requester, version, steps as they
applied, current step, deadline, state, company scope), `approval_answers` (request, step, person, decision, reason,
version, delegated_from, self_approved, void), `approval_away` (person, to, until). Settings: `approval.allow_self`
(off), `approval.email` (off).

## Known limits

- The move is made only if the record still holds the values that were approved, checked in the write itself. An edit
  that lands between the last answer and the move closes the request as `failed`; ask again.
- The request closes as approved before the kernel makes the move. If the server stops between the two, the record
  stays where it was; ask again with **Ask for approval**.
- Notices are written in English, not in each person's language.
- An API token cannot answer an approval, nor use any other route of this page: an approval is a person's own.

## Decisions

From the automation design (2026-12-08, decisions 2 and 4), and 2026-12-18:

| # | Question | Decision |
|---|---|---|
| 1 | A separate engine? | No: an extension of workflow transitions, with a real request record. |
| 2 | Own approval? | Never, enforced by the kernel; requester, creator and last editor are barred; no administrator bypass; relaxing is an audited setting and flags every such approval. |
| 3 | First version small or whole? | Whole: steps, quorum, conditions, delegation (one request and while away), deadlines, voiding on change. Tested on a purchase approval, the hardest common case. |
| 4 | Where do approvers answer? | In the kernel's web app (My approvals and a panel on the record page), for every plugin; not a plugin's screen. |
| 5 | Manager of the requester? | A field on the record that the plugin fills; the kernel has no org chart. |
| 6 | Version for models without history? | A hash of the record's stored field values when the request opened. |
