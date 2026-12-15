---
title: "Inbound mail"
description: "The kernel sends mail (communication::send, Communication); it never receives it. Support tickets, leads and replies on a record all start as an email somewhere."
section: architecture
status: stable
order: 220
---
# Inbound mail

**Status: built.** The intake (`POST /api/mail/<org>/<provider>` with the generic and Postmark providers, the organization's secret, limits, duplicates, set-aside mail), the organization mailbox the server reads over IMAP or JMAP, `[[mail_routes]]` with plus-tags, reply tokens that put answers into a record's chatter, the unmatched queue, and `mail::thread`, `mail::reply`, `mail::unmatched`, `mail::routes` and `mail::assign` for plugins. A person's own mailbox is the `jmap` and `imap` [bridges](../bridges.md). Choices are marked *Decide* in the last section.

The kernel sends mail (`communication::send`, [Communication](communication.md)); it never receives it. Support
tickets, leads and replies on a record all start as an email somewhere. This page turns mail into records and
chatter messages without adding any mail code to plugins.

## Two ways in

1. **Provider webhook**: the mail provider posts each received message to `/api/mail/<org>/<provider>`. Fast, no
   polling, needs a provider that supports it.
2. **The organization's mailbox**: every minute the server looks for new mail in the inbox of one mailbox (such as
   `support@`) over IMAP or JMAP. Works with any mailbox, a minute or so late.

Both end in the same place: one normalized message and the **routing** step.

The server only reads the mailbox: nothing is marked, moved or deleted. Mail already there when a mailbox is first
looked at is left alone; so it is again when the server, login or (IMAP) the inbox's numbering changes. A message
over 25 MiB is delivered with its headers and a note. A login or connection that fails is tried again after 15
minutes, and `GET /api/ui/mail` shows why under `mailboxes`.

## Routing

An **alias** is an address (or a plus-tag) that belongs to one plugin function:

```toml
# plugin.toml
[[mail_routes]]
alias = "support"                   # support@<org mail domain>
function = "helpdesk.on_mail"
model = "ticket"                    # new records land here
thread = true                       # replies attach to the record they belong to
```

Order of matching: (1) a **reply**: `In-Reply-To`/`References` or the record token in the address
(`support+tk_8f3a@...`) finds the record and appends to its chatter; (2) an **alias**: calls the route's
function with the message, which creates or updates a record; (3) otherwise the message goes to the **unmatched
queue** for an administrator, never silently dropped and never guessed.

The function receives a clean structure, not raw MIME:

```json
{ "from": {"name","address"}, "to": [], "cc": [], "subject": "", "text": "", "html_sanitized": "",
  "attachments": [{"media_key","name","size","type"}], "message_id": "", "in_reply_to": "", "received_at": "" }
```

Attachments are stored through `storage::*` first (size and type limits apply); HTML is sanitized by the kernel.
The function runs **as the sender's matching user** when the address belongs to one, otherwise as the route's
service role, which is declared in the plugin and visible to administrators.

## Safety

- Loops: auto-replies, `Auto-Submitted`, `Precedence: bulk` and mailing-list headers are detected and not routed
  (or routed with a flag). A sender sending more than N per hour to one alias is throttled.
- Spoofing: SPF/DKIM results from the provider are passed on as `auth: { spf, dkim }`; a route can require a pass.
- Size and count limits per message; archives are never unpacked by the kernel.
- Duplicates: `message_id` is remembered per alias, so a provider retry creates nothing twice.

## Commands

| Command | Capability | Does |
|---|---|---|
| `mail::routes` | `mail::manage` | the plugin's own aliases: `{ receiving, routes: [{ alias, function, model, address, last_received_at }] }` |
| `mail::reply { model, record, to, subject, body, alias }` | `mail::reply` (built) | queue an email whose `Reply-To` is the record's address (`<alias>+<token>@<mail.inbound.domain>`), so the answer lands in its chatter; needs read access to the record and `mail.inbound.domain`; `{ sent }`. Thread headers other than `Reply-To` are not set |
| `mail::unmatched { limit? }` | `mail::unmatched` (built) | the unmatched queue, newest first: `{ messages: [{ key, message_id, sender, subject, reason, received_at, preview }] }` |
| `mail::assign { key, alias }` | `mail::manage` | hand a message of the unmatched queue to one of the plugin's **own** aliases; `{ assigned }`. The plugin then receives the whole message, so grant `mail::manage` accordingly |

Outbound replies reuse `communication::send`; this page only adds the thread headers.

## Settings

`mail.inbound.domain`, `mail.max_per_sender_hour`, `mail.keep_days`, `mail.unmatched_keep_days`.

The mailbox the server reads is set per organization (a global value is ignored):

| Setting | |
|---|---|
| `mail.inbox.type` | `imap` or `jmap`; empty reads none |
| `mail.inbox.username`, `mail.inbox.password` | the login; the password is a secret setting ([Communication](communication.md#secret-settings)) |
| `mail.inbox.auth_server` | the name your mail server writes at the start of `Authentication-Results`. Only such headers are believed; without it SPF and DKIM are `none` |

The server's address is the mailbox bridge's (`bridge.imap.host`, `port`, `security`, or `bridge.jmap.session_url`),
so switch that bridge on first. Aliases are matched on the part before the `@`, so with `support@acme.example` and
`mail.inbound.domain` = `acme.example`, the mail for a plugin's `support` alias arrives there.

## Tables

`inbound_messages` (message id, route, status, error, record link, kept per `mail.keep_days`), `inbound_cursors`
(how far each mailbox was read, and the last error).

## Not in scope

Sending as a user from their own mailbox, calendar invitations, an in-app mail client, spam filtering beyond
header checks (the provider's job).

## Build order

1. The trait, normalization and the webhook route with one provider bridge.
2. Routing, alias declaration, unmatched queue, chatter append.
3. Reading a mailbox over IMAP or JMAP.
4. Loop and spoof protection, throttles.

## Decide

| # | Question | Proposal |
|---|---|---|
| 1 | Webhook or IMAP first? | **Webhook first**; IMAP follows for self-hosters. |
| 2 | Run the route as the sender or as a service role? | **Sender when known**, otherwise a declared service role. |
| 3 | Unroutable mail | **Unmatched queue**, never dropped. |
| 4 | Where is HTML cleaned? | **In the kernel**, once, before any plugin sees it. |
