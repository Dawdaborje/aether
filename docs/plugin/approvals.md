---
title: "Approvals"
description: "Make a workflow move wait until people agree: steps, how many approvals each needs, deadlines, and what people see."
section: plugin
status: stable
order: 66
---
# Approvals

A move of a [workflow](../architecture/rules.md#workflow-states-and-the-moves-between-them) can wait for people to
agree. You say who in the rule file; the kernel asks them, counts the answers and makes the move. You write no code
and no screens. The design and its limits are in [Approvals](../architecture/approvals.md).

## An example

A purchase needs its manager. Above 5 000 it also needs two finance managers.

`models/purchase.json` has `title`, `amount` (`int`), `manager` (`string`, the manager's user id) and `state` (a
`select` of `draft`, `submitted`, `approved`, `rejected`). `rules/purchase.json`:

```json
{
  "model": "purchase",
  "workflow": {
    "field": "state",
    "transitions": [
      { "name": "submit", "from": ["draft"], "to": "submitted" },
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
        } },
      { "name": "reject", "from": ["submitted"], "to": "rejected" },
      { "name": "reopen", "from": ["rejected"], "to": "draft" }
    ]
  }
}
```

The roles are roles of your `plugin.toml`. What happens:

1. Someone sets `state` to `submitted`. The kernel opens a request and tells the manager.
2. The manager approves. Below 5 000 that was the last step: the kernel sets `state` to `approved`.
3. Above it, the finance managers are asked, and the move waits for two of them.
4. One rejection ends the request. `on_reject` names the move made then; without it the record stays where it is.

## What to know

- **Your code cannot make the move.** `db::update("purchase", id, #{ state: "approved" })` is refused for everyone.
  React to it with an [automation](automations.md) on the write, as to any other.
- **Nobody approves their own.** The requester, the record's creator and its last editor are left out. If too few
  approvers remain the request is *stuck*, and the requester and administrators are told. An organization can allow it
  with the setting `approval.allow_self`; such approvals are marked.
- **A change starts it again.** Any change to the record while it waits voids the answers given so far.
- **The manager is a field.** The kernel has no org chart: fill `manager` yourself, with a user id (`users:...`).
- A single step needs no `steps`: `"approval": { "approvers": [{ "role": "lead" }] }`.

| Key | Values |
|---|---|
| `approvers` | `{ "role": "..." }`, `{ "field": "..." }`, `{ "user": "..." }` |
| `min` | approvals the step needs; 1 when left out |
| `when` | the step applies only when the record matches; checked when the request opens |
| `timeout` | per step: `30m`, `8h`, `3d` |
| `on_timeout` | `{ "remind": true }` (when left out), `{ "escalate": [approvers] }` or `"reject"` |
| `on_reject` | a transition from the same state |

A mistake in any of them is reported when the plugin loads.

## What people see

- **My approvals**, beside the bell: what waits on them, and what they asked for.
- On the record's page, under any form with the model, a panel with the steps, the answers and the buttons they may
  use. The link from My approvals needs a page whose route ends in `/{id}` and that names the `model`.
- In their profile, **Approve for me while I am away**.

To build your own screen, use the [`approval::*` commands](commands.md#approval).
