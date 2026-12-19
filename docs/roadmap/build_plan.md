---
title: "Build plan: closing what is not built"
description: "The order in which the unbuilt proposals and the gaps in built features are implemented: waves, dependencies, exit tests and what each wave unlocks."
section: roadmap
status: proposal
order: 72
---
# Build plan: closing what is not built

**Status: proposal.** This page sequences work that the other pages already design. It adds no design of its own: each
feature keeps its own *Build order* in its own page, and this page only says which feature goes when, and why.
Sizes are rough (S about a week, M a few weeks, L a quarter or more, for one developer) and are a judgement, not a
measurement; revise them after the first wave.

[Gaps roadmap](gaps_roadmap.md) is the index and says what is built. This page is the order of the rest.

**Which release an item belongs to is in [Road to 1.0](road_to_1_0.md), and that page wins where the two differ.** The waves below are kept for their
sizes, dependencies and exit tests:

| Wave | State | Release of what is left |
|---|---|---|
| 0 | Done except hooks that answer `202` and the docs sweep | 0.6.0 |
| 1 | Done | |
| 2 | Done except repeats | 0.6.0 |
| 3 | Not started | Sharing and Print in 0.7.0, Verification in 0.8.0 |
| 4 | Passkeys, OIDC and SCIM done | Guided tours in 0.9.0; Field encryption and Federation after 1.0 |
| 5 | Extending models done, streaming AI in part | Data migrations and own fields in 0.8.0, counting cancelled AI in 0.9.0, the rest after 1.0 |

## Rules for every item

1. **A feature is done when its page says so.** Flip the page's `status` and its *Status* line, add its commands to
   [Kernel commands](../plugin/commands.md) as `done`, and update the State column of the
   [Gaps roadmap](gaps_roadmap.md), in the same change as the code.
2. **Tests first for what can be wrong silently:** access rules, anything that writes in a transaction, anything that
   deletes. Each item below names its exit test.
3. **`aether/` first, then `enterprise/`** (the workspace rule): every change lands in both, with the same checks.
4. **One capability group per feature** (`automation::`, `print::`, ...), listed in the plugin's `plugin.toml`, as `ocr::` and
   `ai::` do.
5. **No item depends on a later wave.** If one seems to, the split is wrong; fix the split, not the order.

## What depends on what

```text
Wave 0  small gaps in built features   (no dependencies, can run beside anything)
Wave 1  Automation core ──┬──> Wave 2  Approvals, Repeat
        Views: pivot/graph/tree        Saved reports
        Auth: TOTP, step-up ───────────> API token step-up (closes a gap in API and webhooks)
Wave 3  Verification (uses Automation `simulate`, History as the baseline)
        Sharing        Print (shares the template placeholders with Automation)
Wave 4  Field encryption   Federation   Guided tours   (no dependency between these three)
Wave 5  Deduplication   Streaming AI   Gantt, map views   Model extend / inherit
```

## Wave 0: close the gaps in what is already built

Small, independent, and each one removes a "Not built" line from a page. Do them between the larger items.

| Item | Page | Size | Exit test |
|---|---|---|---|
| ~~`webhooks::subscribe`, `unsubscribe`, `list`, `deliveries`~~ **done** | [API and webhooks](../architecture/api_and_webhooks.md) | S | a plugin without `webhooks::manage` is refused; delivery rows come back for its own hooks only (done: tested on the in-memory engine) |
| ~~`Idempotency-Key` header~~ **done**; ~~per-token IP allow-list~~ **done** | API and webhooks | S | the same key twice makes one record (done: tested against SurrealDB; the HTTP path itself is not covered by a test yet); a call from outside the list is 403 (done: the list is unit-tested; the HTTP path is not) |
| Hooks that queue and answer `202` | API and webhooks | S | a slow plugin function does not hold the caller |
| ~~`mail::reply`, `mail::unmatched`, `mail::routes`, `mail::assign`, organization mailbox~~ **done** | [Inbound mail](../architecture/inbound_mail.md) | S | the reply address is the record's; the unmatched queue is listed (validation unit-tested; not run against a live mail provider) |
| ~~`aether import` on the command line~~ **done** | [Import and export](../architecture/import_export.md) | S | a dry run (the default; `--run` writes) writes nothing and prints the same report as `import::run` with a dry run (done: run by hand on a test instance) |
| ~~Locale-formatted export~~ **done** | Import and export | S | the same export in two locales differs only in formatting (done: `export_run.rs`) |
| ~~Audit check failure notifies an administrator~~ **done** | [Audit chain](../architecture/audit_chain.md) | S | a broken chain raises a [notification](../architecture/notifications.md) to each administrator (summary unit-tested, admin lookup tested against SurrealDB) |
| Stale-doc sweep: keep each page's status line true | all | S | `docs` crate tests pass; no page says "nothing built" for code that exists |

Left out here on purpose: the audit key in a KMS (waits for the KMS bridge in wave 4) and the empty bridge crates
(Mailgun, Postmark, Bravo, WhatsApp, Stripe, Flutterwave and the document, storage and identity bridges), which are added
one at a time as [Bridges](../bridges.md) says, when a customer needs one.

## Wave 1: the three that unlock the others

### Automation core (L)

Why first: [Verification](verification.md) previews automations, [Print](print.md) shares its template placeholders,
approvals and repeats are built on it, and plugins already write this by hand with events and the scheduler.

Built (2026-12-14). It followed the *Build order* in [Automation](../architecture/automation.md), steps 1 and 2 only:

1. Write outbox for triggers, `set`, `notify`, `call`, the run log, dry run (`automation::simulate`).
2. `schedule` triggers and `assign`.

Exit tests: a trigger is never lost or doubled when the write rolls back or retries; an automation's own write cannot
loop past depth 4; an action runs under the plugin's grants, never as an administrator; `simulate` executes nothing.

### Views: `pivot`, `graph`, `tree` (M), built

See [Views and reports](../architecture/views_reports.md); `gantt`, `map` and saved reports are built too.

### Auth hardening: TOTP and step-up (M), built

Why now: it closes the "recent second factor" gap in API and webhooks, and gives any later feature that needs a fresh
sign-in (destroying an encryption key, for one) a step-up to call.

Follow [Auth hardening](../architecture/auth_hardening.md) steps 1 and 2: session state, `/mfa/verify` with TOTP and recovery codes,
policy settings, and `auth::require_recent_mfa`.

Exit tests: a password alone never reaches a session that is marked verified; recovery codes work once; policy "required
for administrators" blocks an administrator who has not enrolled; a stolen session cookie cannot make an API token.

Passkeys, generic OIDC and SCIM (steps 3 to 5) are built.

## Wave 2: build on wave 1

| Item | Page | Size | Needs | Exit test |
|---|---|---|---|---|
| ~~Message templates~~ **done (email; SMS waits for phone numbers)**; ~~approvals as workflow steps~~ **done**; repeat | [Automation](../architecture/automation.md) steps 3 to 5 | L | automation core | a transition waits for its quorum; an approver cannot approve their own record; a missed repeat catches up or skips as configured |

## Wave 3: trust and output

| Item | Page | Size | Needs | Exit test |
|---|---|---|---|---|
| Verification: static checks and the access matrix | [Verification](verification.md) steps 1 and 2 | M | none (read-only, no database) | `aether check` finds a workflow state nobody can reach, and a role that can read what a rule hides |
| Verification: upgrade data check, rollback point, preview on a copy | Verification steps 3 and 4 | L | History, automation `simulate` | an upgrade that would block is refused before anything changes; rollback restores the version |
| Sharing | [Sharing](sharing.md) | M | none (extends the access rules) | a share expires on time; revoking is immediate; the list filter never leaks a shared record to a third person |
| Print: template format and render | [Print](print.md) steps 1 to 3 | L | automation placeholders | the same template renders in two locales; a person cannot print a record they cannot read |

Sharing changes who can read what, so it ships last in the wave and behind a setting that is off by default.

## Wave 4: reach and hardening

| Item | Page | Size | Needs | Exit test |
|---|---|---|---|---|
| Field encryption | [Field encryption](field_encryption.md) steps 1 to 3 | L | none; step 5 (loader checks) must land with it, or unsupported queries fail silently | a plaintext value never reaches the log, history, export or search index; `destroy_key` makes the data unreadable |
| KMS and passphrase bridges; audit key in a KMS | Field encryption step 4, Audit chain | M | encryption | a rotated key reads old and new data |
| Passkeys, OIDC, SCIM | [Auth hardening](../architecture/auth_hardening.md) steps 3 to 5 | L | TOTP | an OIDC user maps to the roles the mapping names and no more |
| Federation: same-installation links, then across installations | [Federation](federation.md) | L | none for steps 1 and 2; signatures for step 3 | a message nobody consented to is refused; every exchange has evidence |
| Guided tours | [Guided tours](guided_tours.md) | M | none | a tour is shown once, resumes, can be turned off, and never names a field the person cannot see |

## Wave 5: the long tail

| Item | Page | Size | Notes |
|---|---|---|---|
| Deduplication, phases 1 to 3 | [Deduplication](deduplication.md) | L | Phase 1 and 2 are useful alone: they give "possible duplicate" on create. Embeddings and OpenSearch (phases 4 and 5) wait for a customer who needs them |
| Streaming AI, parts 2 to 6 | [Streaming AI](ai-streaming.md) | M | Part 2 is a correctness gap (spend that is not counted when a stream is cancelled): **do it in wave 0 if budgets matter to a customer** |
| Extending and inheriting models | [Models](../architecture/models.md) | L | Needs the dependency load order; decide the grant model before building |
| Data migrations shipped by a plugin | Models | M | Needed before type changes other than widening |
| Per-organization custom fields | [Customization](../architecture/customization.md) | L | Depends on extend |
| Video meetings: the rest of milestones 6 and 7 | [Meetings](../architecture/meet_sfu.md) | M | List what remains in that page first; it does not say |
| Offline sync | [History](../architecture/history.md) | L | An appendix today; only after a customer asks |

## Order of work

See [Road to 1.0](road_to_1_0.md).

## Risks

- **Rule and access changes (Sharing, Field encryption, Federation) can leak data silently.** Each gets a test that
  tries to read what it must not, written before the feature.
- **Automation can write at scale.** Limits (depth, actions per hour, per-run time) are part of step 1, not added later.
- **Two repos.** Anything that touches `aether/` must be mirrored in `enterprise/`; the two have drifted before, so
  carry the intent of a change over rather than copying a file.
- **Estimates.** They are a guess from the page sizes. Re-estimate after wave 1.

## Decide

| # | Question | Proposal |
|---|---|---|
| 1 | Automation before Verification? | **Yes.** Verification previews automations and uses `simulate`. |
| 2 | Is streaming AI part 2 (uncounted spend) a wave 0 item? | **Yes** if any customer sets an AI budget; otherwise wave 5. |
| 3 | Does Sharing ship before Field encryption? | **Yes**, and behind a setting that is off by default. |
| 4 | Do we build the empty bridge crates ahead of demand? | **No.** One at a time, when a customer asks. |
| 5 | Is offline sync in scope? | **No**, until a customer asks. |
