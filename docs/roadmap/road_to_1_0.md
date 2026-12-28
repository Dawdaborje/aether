---
title: "Road to 1.0"
description: "The releases from 0.6.0 to 1.0.0: what each one adds, when it counts as done, what 1.0 promises, and what waits until after it."
section: roadmap
status: proposal
order: 11
---
# Road to 1.0

**Status: proposal.** This page says which release each piece of unbuilt work belongs to. The
[Build plan](build_plan.md) has the size and exit test of each item, and each feature keeps its design in its own page.

There are no dates. A release goes out when everything under *Done when* is true.

## What 1.0 promises

1. **Nothing breaks without warning.** Page format, manifest, models, kernel commands and HTTP API stay compatible until 2.0.
2. **An upgrade is safe.** It is checked before it runs, and can be put back if it fails.
3. **A restore has been tried**, not only documented.
4. **The books work end to end**, from quotation to paid invoice to balance sheet, in more than one currency.
5. **The safety claims are proven by tests**: plugins cannot leave their sandbox, organizations cannot see each other, and a changed audit row is found.

1.0 does not mean "has every app". It means a company can depend on what is there.

## What makes Aether different

Work that strengthens this table comes before work that only adds one more app.

| Strength | State |
|---|---|
| Every plugin runs in a sandbox and may only do what its manifest asks for, checked on every call | Built |
| The whole audit trail, reads included, is sealed and can be checked with a public key ([Audit chain](../architecture/audit_chain.md)) | Built |
| Any record that keeps history can be read as it was on a past date, and put back ([History](../architecture/history.md)) | Built |
| Each organization has its own database, and the kernel decides whose records a call can reach ([Data isolation](../architecture/data_isolation.md)) | Built |
| The assistant may only use functions a plugin offers, with the person's own rights, and can run on a local model ([AI](../architecture/ai.md)) | Built |
| Plugins describe their setup questions and app pages as data; the web and the native app draw them | Built, app pages in part |
| **Preview**: see what any action would change before doing it | 0.8.0. The kernel can already run a whole plugin call and take every write back ([the dry run of a function](../architecture/import_export.md)), but only imports use it |
| **Paid or custom plugins extend a free one without a copy of it**, through points the owner promises to keep | Adding fields to another plugin's model is built; extending functions and pages safely is 0.8.0 |
| **Safe upgrades**: rehearse an upgrade on a copy of the real data ([Verification](verification.md)) | 0.8.0 |
| **Customer-held keys**: the customer can make a field unreadable to everyone, the host included ([Field encryption](field_encryption.md)) | After 1.0 |
| **Signed exchange between organizations** ([Federation](federation.md)) | After 1.0 |

## 0.6.0: finish what is open

| Work | State |
|---|---|
| Approvals, setup contract, sign-up, global settings, super users and developers apart | Built, not released |
| Themes and home cards for the native app, served by Aether | Built, not released |
| Repeats ([Automation](../architecture/automation.md)) | Built, not released |
| Second factor: the known gaps left after the first version | Built, not released |
| A review of sign-in and sign-up | Done by its author (it closed a way for an owner to take over an account); one by somebody who did not write it is still to do |
| Full-text ranking, lists and pickers ([page](fulltext_search.md)); [vector index](vector_search.md); [count index](count_index.md) | Built, not released |
| Inbound hooks that queue and answer `202` ([API and webhooks](../architecture/api_and_webhooks.md)) | Built, not released |

The index pages each list things to measure first: the write cost of the counter and of part-word search, and that SurrealDB uses the index together with the
kernel's own conditions. If a measurement fails, that index moves to a later release instead of holding 0.6.0.

**Done when:** the known failing tests are fixed, sign-up has had a security review, and a 0.5 installation has been upgraded to 0.6.0.

The upgrade was tried on 2026-12-24: a 0.5.0 instance with data opened under a 0.6.0 build, kept every record, and its scripts still passed.

After that, 0.6.0 takes no new features. Anything new goes to a later release.

## 0.7.0: paper, links and recovery

| Work | Why now |
|---|---|
| [Document generation](../architecture/document_generation.md) steps 1 to 4 (Typst, Word templates, email attachments), then [Print](print.md) steps 1 to 3 | No business can run without a proper invoice, payslip or delivery note. First decide whether print templates are XML or plain Typst and Word files: both pages leave it open |
| [Sharing](sharing.md) steps 1 to 3: with a person, a role, or by link with expiry | A customer opens their invoice without an account |
| Backup and restore as one command, with a tried restore | Today it is a list of manual steps ([Running](../architecture/running.md#backup-and-restore)) |
| Type lines straight into a table | Orders, invoices and journals are slow to enter without it. Needs a design |
| Payment connections that are still empty: Stripe and Flutterwave | Paystack and Modem Pay exist |

**Done when:** an invoice is printed, sent as a link, opened by somebody without an account, and is gone after the link expires; and a
backup is restored on an empty machine by following only the docs.

## 0.8.0: look before you leap

| Work | Why now |
|---|---|
| [Verification](verification.md): static checks, then upgrade check, rollback and preview on a copy | Needed before strangers' plugins and paid hosting |
| **Extension points**: a plugin names the functions and page places others may extend, with versions the kernel checks, also before an upgrade | Enterprise plugins stand on this, and it must exist before the plugin API is frozen in 1.0 |
| **Preview** for any action, shown before *Confirm* | Built on the dry run that exists. To design: how changes are shown, and actions that need their first write before the second |
| Data changes shipped by a plugin ([Models](../architecture/models.md)) | A plugin cannot change a field's type safely without it |
| Fields an organization adds itself ([Customization](../architecture/customization.md)) | The most common request when replacing another system |
| The assistant proposes, shows the preview, and acts only when confirmed | Uses Preview, so it comes last |

**Done when:** an upgrade that would lose data is refused before anything changes, and a payroll run and a ledger posting can be previewed and then
give exactly the previewed result.

## 0.9.0: open to others

| Work | Why now |
|---|---|
| Customers upload their own plugins (Enterprise) | Needs Verification |
| Publishing between organizations | Shops and a plugin store stand on it |
| Plans, limits and licence checks (Enterprise, behind a build option) | Hosting can be charged for |
| [Guided tours](guided_tours.md) | New people get started without a consultant |
| Counting what cancelled AI answers cost ([Streaming AI](ai-streaming.md) part 2) | Charging needs correct numbers |

**Done when:** a plugin from outside is checked, approved, installed and stopped again everywhere, and nothing it did reached another organization.

0.9.0 is also the last release that may break plugins. Every old form that will go, goes here.

## 1.0.0: no new features

- Freeze the plugin API, the page format and the HTTP API, and test that old plugins still load.
- An outside security review, with its findings fixed.
- Measure speed with realistic data (many organizations, large ledgers) and publish the numbers.
- Upgrade tests from 0.6, 0.7, 0.8 and 0.9.
- Every page in these docs matches the code.

**Done when:** at least one real company has used 0.9 for its daily work, including a month-end close, without a fix that needed a developer in its database.

## Other pages in this folder

[SurrealDB features](surrealdb_features.md) is a list to choose from; the full-text, vector and count indexes are built, nothing else there is planned. Splitting the kernel further
([Kernel improvements](kernel_improvements.md), step 1) has no release: do it when slow builds cost more than the work.

## After 1.0

Each of these only adds something, so it can wait without breaking a promise:
[Field encryption](field_encryption.md) and keys in a KMS; shops; [Federation](federation.md), inside one installation first, then between servers;
[Deduplication](deduplication.md); electronic invoicing networks; workflow exchange (BPMN); working offline; public websites; more streaming AI; empty connections, one at a time when a customer asks.
