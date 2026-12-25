---
title: "Auth hardening: second factor, passkeys, OIDC"
description: "Sign-in today is a local password, a magic link, or an identity provider through an auth bridge (LDAP, Keycloak, Auth0, Authentik, Microsoft)."
section: architecture
status: stable
order: 60
---
# Auth hardening: second factor, passkeys, OIDC

**Status: built.** Built: TOTP and recovery codes (`access/mfa.rs`, `/api/auth/mfa/*`, a card on the
profile page), the policy `auth.mfa.policy` (`off`, `optional`, `required`, for the whole organization), and the step-up
where the native app gets its login (the connect page and device-code approval), and slice 1 below: a second factor
at every web sign-in (password, magic link, identity provider). Slice 2 is built too: the policy `required_for_roles`
(`auth.mfa.required_roles`, `org_admin` by default) and [step-up](#step-up-slice-2-built) before sensitive actions.
Trusted devices and grace days are built (see [Policy](#policy)). [Passkeys](#passkeys-built) and the [generic OIDC bridge and SCIM](#identity-providers) are built. Choices are marked *Decide* in the last section.

Sign-in today is a local password, a [magic link](magic_links.md), or an identity provider through an auth bridge
(LDAP, Keycloak, Auth0, Authentik, Microsoft). All three paths end in `create_session`
(`facets/orm/src/services/sessions.rs`). The second factor is decided one step before it, in `finish_sign_in`, so one
place covers every way in.

## Second factor at sign-in (slice 1, built)

**Why:** an organization can set `auth.mfa.policy = required` today, but signing in on the web never asks for the
factor, so the setting protects only the native app. A large customer's security review fails on that alone.

**Goal:** every web sign-in (password, magic link, identity provider) asks for the second factor when the policy says
so, and a person who has not given it can reach nothing but the factor screens. **Non-goals for this slice:**
`required_for_roles`, grace days, trusted devices, step-up before sensitive actions, passkeys, generic OIDC, SCIM (later
slices). **Anti-goal:** any path where a person who passed the password but not the factor holds a session.

### A challenge, not a pending session

Two ways were weighed:

| | Pending session (the earlier plan) | Sign-in challenge (**chosen**) |
|---|---|---|
| How | `create_session` writes `mfa_level = pending`; `AuthSession` refuses it | No session until the factor passes; a short-lived challenge holds the person in between |
| Failure mode | Fails **open**: any code that turns a cookie into a user without `AuthSession` (`session_from_token` is reachable directly) lets a half-signed-in person through, now or in future code | Fails **closed**: there is no session to leak |
| Cost | Smaller change | One new table, one new function, three callers changed |

The choke point stays single, one level up from `create_session`:

```
password / magic link / OAuth
        -> finish_sign_in(user, org, provider, provider_claims)
             -> nothing needed      -> create_session (as today)
             -> code or enrollment  -> sign_in_challenges row + challenge cookie
                                         -> /api/auth/mfa/challenge/verify -> create_session(mfa_at = now)
```

### `finish_sign_in`

One function (in `facets/authentication`) that `login`, `magic_link::consume` and `oauth_callback` call instead of
`create_session`. It decides with `mfa::step_up(policy, enrolled)`, extended as below, and then either creates the
session exactly as each caller does today or creates a challenge.

**Which policy.** The organization the sign-in is for (`org_from_headers`, or the sole membership, as `login` already
resolves it). When the organization is not known yet (several memberships, no organization on the request), the
**strictest** policy among the person's memberships applies: `required` > `optional` > `off`.

**Trusting the provider's factor.** A new per-organization setting `auth.mfa.trust_provider_mfa` (boolean, default
**false**). When it is true and the sign-in came through an identity provider whose claims (`ExternalIdentity.raw_claims`)
carry an `amr` list containing `mfa`, `otp`, `hwk`, `swk` or `fpt` (RFC 8176), no code is asked and the session is
stamped `mfa_at = now`. A missing or unreadable `amr` means "not done", so the default is to ask.

### The challenge

Table `sign_in_challenges` in the core database: `token_hash`, `user`, `org_database_id`, `provider`, `need`
(`code` or `enroll`), `attempts`, `created_at`, `expires_at` (5 minutes). The raw token goes to the browser in a cookie
`aether_mfa_challenge` (HttpOnly, Secure as the session cookie is, SameSite=Lax so the OAuth redirect carries it, path
`/api/auth/mfa/challenge`). No session cookie is set. A challenge is single use: it is deleted when it turns into a
session, after 5 wrong codes, or when it expires. Expired rows are removed when the next challenge is made.

Endpoints, all reached with the challenge cookie and no session:

| Endpoint | Does |
|---|---|
| `GET /api/auth/mfa/challenge` | what is needed (`code` or `enroll`), the sign-in method, seconds left |
| `POST /api/auth/mfa/challenge/verify { code }` | checks a TOTP or recovery code with the existing `mfa::verify` (its replay window and factor lockout apply); on success deletes the challenge, calls `create_session` with `mfa_at = now`, sets the session and CSRF cookies as the original sign-in would have |
| `POST /api/auth/mfa/challenge/enroll` | when `need = enroll` (policy `required`, no factor yet): starts TOTP enrollment, as `/api/auth/mfa/enroll` does |
| `POST /api/auth/mfa/challenge/confirm { code }` | confirms that enrollment, returns the recovery codes once, then creates the session as `verify` does |

Brute force: the challenge allows 5 attempts; the per-factor lockout in `mfa.rs` still applies across challenges;
challenge endpoints are rate limited per IP like `login`.

### What the browser sees

- **Password:** `POST /api/auth/login` answers `200 { "mfa": "code" }` or `{ "mfa": "enroll" }` with only the challenge
  cookie. The login page then shows the code step.
- **Magic link and identity provider:** the callback redirects to `/login/verify` (keeping the `next` target) instead
  of the app.
- `/login/verify` asks for the 6-digit code, has a "use a recovery code" switch, and for `enroll` shows the same QR and
  recovery-code steps as the profile card. An expired challenge sends the person back to sign in.

### Sessions

`sessions` gains `mfa_at` (datetime, none when no factor was given). It is the base the later step-up slice reads
(`ctx.require_recent_mfa`). `ValidSession` and the session cache carry it.

**Organizations that ask later.** `identify`, which every organization-scoped request passes (in enterprise the
organization may come from the address or a header, not only a switch), refuses a session without `mfa_at` when the
organization's policy asks this person for a code (`step_up` is not `Nothing`): `403 { "error": "...; sign in again",
"mfa": "sign_in_again" }`, and the web app signs out and goes to `/login?next=<path>`. The `mfa` field is added by one
router layer (`mark_mfa_refusal`), since each endpoint writes the refusal with its own helper. With policy `off` this
costs one cached settings read; otherwise one factor read. A policy that cannot be read refuses (500). Confirming a new
factor on the profile page stamps the current session's `mfa_at`, so setting one up does not sign the person out.

### Audit

Each challenge writes audit rows like the existing factor events: `mfa:challenge` (with the sign-in method),
`mfa:verify`, `mfa:refused`, `mfa:enroll` and `mfa:provider_trusted` when `amr` was accepted.

### Unchanged

The native app's device approval keeps its own check (`mfa_api::require`). API tokens never meet a second factor.
Sessions that exist when this ships get `mfa_at = none`; they are signed out only in an organization whose policy asks
that person for a code.

### Tests

- Each sign-in path with policy `required` and a factor: no session row and no session cookie until the code; the right
  code gives a session with `mfa_at`.
- `required` without a factor: enrollment through the challenge, then a session.
- `optional` with a factor: asked; `optional` without: not asked; `off`: never asked.
- Unknown organization: the strictest membership policy wins.
- Provider sign-in with `amr: ["pwd","mfa"]`: not asked only when `trust_provider_mfa` is true; asked when `amr` is
  missing.
- The challenge cookie gets nothing from any endpoint outside `/api/auth/mfa/challenge*`.
- Expired, reused and over-attempted challenges are refused; a code cannot be replayed.
- A session without `mfa_at` is refused once its organization's policy asks for a code; `off` never refuses; an
  unreadable policy refuses.

### My calls (not discussed; change any)

5-minute challenge, 5 attempts; strictest-membership rule; the four challenge endpoints and their paths; existing
sessions left alone at deploy; the `amr` values accepted; `mfa_at` added now so step-up can build on it.

## Factors

| Factor | Notes |
|---|---|
| **Passkey (WebAuthn)** | Phishing-resistant; first choice. Resident keys allow passwordless sign-in. |
| **TOTP** | Authenticator app; the secret is encrypted with `secrets.rs`, a 30 s step, one-use window to stop replay. |
| **Recovery codes** | Ten single-use codes shown once, stored hashed. |
| **Email/SMS code** | Via [Communication](communication.md); weakest, off by default. |

A user enrolls factors on their profile page; removing the last factor needs a fresh sign-in with a factor.
Enrollment, use, failure and removal each write an audit row.

## Passkeys (built)

A person adds passkeys on their profile page. A passkey is:

- **a second factor**, in place of a code at sign-in and at step-up. A person counts as enrolled with an authenticator app
  *or* a passkey. Someone with only passkeys gets recovery codes when they add the first one.
- **a way in by itself** ("Sign in with a passkey"): the authenticator must report that it checked the person (PIN or
  biometrics), and the session counts as having given a factor. Provider `passkey`.

Checks (`core_base/src/access/passkey.rs`): challenges are random, single use, five minutes, bound to what they are for;
the origin passes the same rule as CSRF; a passkey works only on the host it was made on; a counter that goes backwards
is refused. No attestation is asked for. ES256 and RS256. Adding or removing a passkey (or an authenticator app, when
the person already has a factor) needs a factor given in the last five minutes, and under `required` the last one stays.

Endpoints: `/api/auth/mfa/passkeys` (list, add, `options`, `remove`, `assert-options`, `step-up`),
`/api/auth/mfa/challenge/passkey/{options,verify}` and `/api/auth/passkey/{options,sign-in}`. Tables `passkeys` and
`passkey_challenges`. A passkey cannot yet be enrolled from inside the sign-in challenge; a person who must set up a
factor there sets up an authenticator app, and adds passkeys afterwards.

## Step-up (slice 2, built)

Some actions ask for the factor again, given in the last five minutes. `POST /api/auth/mfa/step-up { code }` takes a
code from the authenticator app or a recovery code and stamps the browser session; a refused action answers
`403 { "error": { "code": "step_up", "mfa": "step_up" | "enroll" } }`, and the web app asks and repeats the request once.

| Action | Who is asked |
|---|---|
| Making an API token | Everyone: a person without a factor sets one up first |
| Revoking a token or a device; changing, granting or removing roles; transferring ownership | People who have a factor |
| Downloading an export; setting a member's password or sending a reset link | People who have a factor |
| `export::run` (not its preview) and `history::restore` called by a plugin | People who have a factor |
| `auth::require_recent_mfa { max_age_secs? }` (capability `auth::step_up`, 1 to 3600 s, default 300) | Everyone |

Only a browser session can step up. Jobs, event handlers and API tokens have no factor to give: the kernel's own
rules let them by, and `auth::require_recent_mfa` refuses them.

Not covered: `history::undo`, and creating an account (which sets its first password).

## Policy

Per organization (and a global default), settings the organization owner can set:

- `auth.mfa.policy` (built): `off`, `optional` (default), `required_for_roles`, `required`.
- `auth.mfa.required_roles` (built): the roles `required_for_roles` asks, `["org_admin"]` by default. The organization
  owner counts as `org_admin`.
- `auth.mfa.trust_provider_mfa` (built): accept the identity provider's own second factor (its `amr` claim) at sign-in.
- `auth.mfa.remember_days` (built): 0 (off, default) to 90. The code screen offers "Don't ask on this browser"; the
  `aether_trusted` cookie holds a random token and the server only its hash, bound to the person and the user agent.
  Trust ends when the days are over, when the password or the factor changes, or when the person forgets their browsers
  on the profile page. A trusted sign-in records when the code was really given, so it never counts as a recent factor:
  step-up still asks.
- `auth.mfa.grace_days` (built): 0 (off, default) to 90. A member who must set a factor up and has none may postpone it
  ("Set up later") for that many days after joining the organization. Actions that need a factor still need one. With
  several organizations, the smallest value of each setting wins.
- [Step-up for sensitive actions](#step-up-slice-2-built) (built).

Brute force: attempts per user and per IP are limited (reusing the visitor rate limits of
[Access](access.md#rate-limits)); repeated failure locks the factor, not the account, and notifies the owner.

## Identity providers

**Generic OIDC (built):** `bridges/auth_and_identity/oidc` signs people in through any OpenID Connect provider. It reads
the discovery document at the issuer address, uses the authorization code flow with PKCE and a nonce, and accepts an ID
token only when its signature (RS, PS or ES), issuer, audience and expiry hold. The provider's addresses must be `https`
(`http` only on this machine) and redirects are not followed. SAML is not built: a customer whose provider only speaks
SAML puts Keycloak or Authentik in front of it. The `keycloak`, `auth0`, `authentik`, `ldap` and `microsoft` bridges
are still stubs that answer "not configured"; use this one for those providers.

**Setting it up:** enable the OpenID Connect bridge, add `oidc` to the organization's `auth.enabled_methods`, and set
under Settings:

| Setting `bridge.oidc.*` | Meaning |
|---|---|
| `issuer`, `client_id`, `client_secret` | the application registered at the provider; its redirect address is `https://<server>/api/auth/oauth/oidc/callback` |
| `scopes` | `email profile` by default; `openid` is always asked for |
| `groups_claim`, `group_roles` | the token field listing groups, and `group=role` pairs |
| `default_role` | for someone no pair matches: a role, `member`, or blank to refuse |

An organization that names an issuer uses all of its own provider settings, else all of the installation's, so a secret
is never sent to another's address.

**Who may sign in** (`facets/authentication/src/sso.rs`):

- A new person gets an account and joins the organization on first sign-in (just-in-time).
- An existing account is linked by email only when the provider says the address is verified, and the account is a plain
  member of this organization and no other (not its owner, not a super user).
- A provider the organization set up itself signs in only accounts that belong to this organization and no other, and
  takes over an existing one by its address only when the account was made for this organization (see
  [Organizations](organizations.md)).
- Someone removed from the organization is not put back.
- Roles named in `group_roles` follow the provider at every sign-in; other roles are left alone.

**SCIM provisioning (built).** The provider creates, disables and removes the organization's members. Give it the
address `https://<server>/api/auth/scim/<organization database name>/v2` and set the same random string, 32 characters
or more, there and in `bridge.oidc.scim_token`. SCIM 2.0 `Users` (create, read, `userName eq` filter, `PUT`, `PATCH`,
`DELETE`) and `ServiceProviderConfig` are served (`facets/authentication/src/api/scim.rs`).

- Creating a user with an address that already has an account adds that account to the organization; login details are
  never changed. A new account gets `default_role`, and may then sign in through the provider even when the provider
  does not mark the address as verified.
- Disabling or deleting ends the person's sessions, unless they also belong to another organization (they lose access
  to this one at once either way). The owner cannot be disabled or removed.
- Not served: `Groups` (roles come from the groups claim at sign-in), changes to `userName` or email, and `externalId`.

When the provider already did a second factor (`amr` claim), the organization may accept it instead of asking again.

## API tokens and MFA

[Tokens](api_and_webhooks.md) are the answer for machines: they never go through a second factor, and creating or
raising one requires a recent factor.

## Commands and endpoints

Built browser endpoints: `/api/auth/mfa/{status,enroll,confirm,remove,step-up}` for a signed-in person, and
`/api/auth/mfa/challenge` (with `/verify`, `/enroll`, `/confirm`) during sign-in. Plugin-visible:
`auth::require_recent_mfa` (capability `auth::step_up`). Also built: `/api/auth/mfa/challenge/skip` and `/api/auth/mfa/forget-devices`.
Not built: `auth::mfa_state { user }`.

## Tables

`user_factors` (type, encrypted secret or credential id and public key, label, last used), `recovery_codes`
(hash, used_at), `trusted_devices` (token, user agent and credential hashes, `mfa_at`), session column `mfa_level` and `mfa_at`.

## Not in scope

Hardware token management for administrators, risk-based "impossible travel" scoring, passwordless-only mode in the first
version (passkeys are an additional way in).

## Build order

1. Sign-in challenge and `/mfa/challenge/*`, with TOTP and recovery codes (slice 1 above). **Built.**
2. Policy settings and step-up call. **Built.**
3. WebAuthn. **Built.**
4. Per-organization provider config, generic OIDC, role mapping. **Built.**
5. SCIM. **Built** (users, not groups).

## Decide

| # | Question | Proposal |
|---|---|---|
| 1 | Where is the second factor enforced? | **In `finish_sign_in`**, before any session exists (one place for all sign-in paths; a challenge, not a pending session). |
| 2 | Default policy for new organizations | **`optional`**, with `required_for_roles: [org_admin]` pre-filled. |
| 3 | Recommend SMS codes? | **No**, off by default. |
| 4 | Provider config scope | **Per organization**, falling back to the global provider. |
| 5 | SCIM in the first release? | **No**, after the OIDC bridge and role mapping. |
