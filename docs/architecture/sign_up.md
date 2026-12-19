---
title: "Sign-up and starting something new"
description: "Letting people create their own accounts, invitations, the start screen an administrator designs, and the [setup] contract with which plugins ask their own questions when a business is started."
section: architecture
status: stable
order: 245
---
# Sign-up and starting something new

People can create their own account, join with an invitation and, where a server holds many organizations, start an
organization of their own. Everything is **off on a new server and stays off after an update**. An administrator decides
under *Administration > Sign-up*: the one organization's owner and administrators, or super users where there are many.

| Setting | Default | Effect |
|---|---|---|
| `auth.sign_up.mode` | `off` | `off`, `invited` (only with an invitation), `approval` (an administrator accepts each person) or `open` |
| `auth.sign_up.join` | on | offer joining with an invitation |
| `auth.sign_up.business` | off | offer starting an organization. Aether Enterprise only |
| `auth.sign_up.confirm_email` | on | the person types a code sent to their address |
| `auth.sign_up.max_businesses` | 1 | how many organizations one person may start |
| `auth.sign_up.limit` | on | slow down repeated sign-ups from one address or network |
| `auth.sign_up.shop` | off | does nothing yet: shops are not built |
| `auth.sign_up.ways` | see below | the cards of the start screen |

Rules the server keeps, whatever the screen shows:

- The answer to a sign-up never says whether the address already has an account.
- Attempts are limited per address and per network. A code works once, expires and allows five tries.
- A new account has no role. An invitation expires after seven days, works once, is tied to its address when it names one,
  and gives only a role its sender could give a member, checked again when it is used.
- People can delete their own account, except an organization's owner and the last super user.

Administrators are not told when somebody asks to be let in; the requests wait on the *Sign-up* page. With
`confirm_email` off, nothing proves that an address belongs to the person who typed it.

## The start screen

After signing in, a person in no organization sees cards. A card is data in `auth.sign_up.ways`, made on the *Sign-up*
page. Neither the web nor the app knows what "a business" is:

```json
[{
  "id": "business", "to": "organization", "label": "Run a business", "words": "Set up your company or team",
  "icon": "<svg …>", "title": "Your business", "name_label": "Business name", "types_label": "What kind?",
  "types": [{ "id": "shop", "label": "Shop", "words": "", "icon": "<svg …>", "apps": ["gl", "crm"] }],
  "ask_apps": true
}, { "id": "join", "to": "join", "label": "Join with an invitation" }]
```

- `to` is what the card does: `join`, or `organization` (make one, with the person as owner). There is exactly one `join` card.
- A type's `apps` are where its answers go: those apps are installed, ask their own questions and get the answers. A card
  without types has `apps` itself.
- `ask_apps: false` gives people exactly those apps, without the screen to change them. An app that is not loaded on the
  server, or needs one that is not, is left out.
- An icon is picked from the list or is the administrator's own SVG. Only plain shapes are kept (no pictures, links, text,
  styles or scripts, 32 KB at most), names such as `class` are dropped, and they are drawn in one colour.

## What a plugin asks

A plugin takes part with `[setup]` in `plugin.toml`:

```toml
[setup]
offered = true                  # people may pick it; without it, only its questions count
label = "Accounting"            # the plugin's own label when left out
words = "Invoices and books"
icon = "assets/setup.svg"       # rules as above
owner_roles = ["books_admin"]   # roles of this plugin for the person who starts the business

[[setup.step]]
id = "company"
title = "Where is your business?"
words = "You can change it later."
send = "start_company"          # this plugin's function that gets the answers

[[setup.step.field]]
id = "country"
label = "Country"
type = "choice"
options_file = "setup/countries.json"   # [{ "id": "GM", "label": "The Gambia" }, …], read when the plugin is loaded
required = true
```

| Field key | Meaning |
|---|---|
| `type` | `text` (default), `long_text`, `number`, `switch`, `choice` (one) or `choices` (several) |
| `options` or `options_file` | for `choice` and `choices`: `id`, `label`, and optionally `words` and `icon`; 500 at most |
| `help`, `default`, `required` | as they say |
| `when` | `{ field = "other", any = ["a", "b"] }`: asked only when an earlier question of this plugin has one of these answers |

A step is shown when the plugin comes along: picked itself, or needed by one that was. So `company` asks for the country
whether somebody picked accounting or HR. A mistake in `[setup]` refuses the plugin when it is loaded.

When the person is done, the server checks every answer again, makes the organization and installs the apps one at a
time, those that others need first. Each runs its `on_install` functions, gives the owner its `owner_roles`, and gets that
step's answers as one object in its `send` function, `{ "country": "GM" }`, before the next is installed. So accounting starts
its books in the currency `company` was told. Questions that were not asked are not in it.

- **The function runs as the system.** People can call the same function like any other, so it must check its caller
  itself: let the system through, and ask for the usual role otherwise.
- It must be safe to run on an organization that is already in use, because an administrator may call it later.
- Without `owner_roles` the owner sees an app they picked only after giving themselves a role under *Members*.
- If an app or a function fails, the organization still exists and its owner is told that not everything could be set up.

`[setup]` is used when somebody starts an organization themselves. An organization an administrator creates does not ask
these questions yet, nor does the first run of a server.

## Addresses

| Address | Answer |
|---|---|
| `GET /api/auth/start` | `{ ways: [{ id, label, words, icon, to }], invitations }` |
| `POST /api/auth/start/join` | `{ code }` or `{ invitation }` |
| `GET /api/auth/start/ways/{id}` | `{ submit, steps: [{ id, title, words, when, fields }] }`. Enterprise only |
| `POST /api/auth/start/ways/{id}` | takes `{ answers: { "name": "Kora", "type": "shop", "apps": ["gl"], "company.country": "GM" } }`. Enterprise only |

The app uses the same below `/api/nexus/v1`. A field is like the one above, its id `<plugin>.<field>` for a plugin's
question; `sets` says which other answers choosing an option fills in. A client shows a step or field when its `when`
holds, leaves out kinds of question it does not know, and sends only the answers to questions it showed. It decides nothing.
