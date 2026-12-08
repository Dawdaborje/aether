---
title: "Auth hardening: second factor, passkeys, SAML"
description: "Sign-in today is a local password, a magic link, or an identity provider through an auth bridge (LDAP, Keycloak, Auth0, Authentik, Microsoft)."
section: architecture
status: proposal
order: 60
---
# Auth hardening: second factor, passkeys, SAML (proposal)

**Status: proposal; one slice is built.** Built: TOTP and recovery codes (`access/mfa.rs`, `/api/auth/mfa/*`, a card on the
profile page), the policy `auth.mfa.policy` (`off`, `optional`, `required`, for the whole organization), and the step-up
where the native app gets its login (the connect page and device-code approval), and slice 1 below: a second factor
at every web sign-in (password, magic link, identity provider). Not built: passkeys, `required_for_roles`, trusted devices,
step-up for other sensitive actions, SAML and SCIM. Choices are marked *Decide* in the last section.

Sign-in today is a local password, a [magic link](magic_links.md), or an identity provider through an auth bridge
(LDAP, Keycloak, Auth0, Authentik, Microsoft). All three paths end in `create_session`
(`facets/orm/src/services/sessions.rs`). The second factor is decided one step before it, in `finish_sign_in`, so one
place covers every way in.

## Second factor at sign-in (slice 1, built)

**Why:** an organization can set `auth.mfa.policy = required` today, but signing in on the web never asks for the
factor, so the setting protects only the native app. A large customer's security review fails on that alone.

**Goal:** every web sign-in (password, magic link, identity provider) asks for the second factor when the policy says
so, and a person who has not given it can reach nothing but the factor screens. **Non-goals for this slice:**
`required_for_roles`, grace days, trusted devices, step-up before sensitive actions, passkeys, SAML, SCIM (later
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

## Policy

Per organization (and a global default), settings the organization owner can set:

- `auth.mfa.policy`: `off`, `optional`, `required_for_roles` (e.g. `org_admin`, a role list), `required`.
- `auth.mfa.trust_provider_mfa`: accept the identity provider's own second factor (its `amr` claim) at sign-in.
- `auth.mfa.grace_days`: how long a new member may postpone.
- `auth.mfa.remember_days`: trusted-device cookie (hashed, bound to user agent), `0` disables.
- **Step-up for sensitive actions**: a plugin or the kernel can ask for a *recent* factor (within N minutes) before
  an action: changing a role, exporting data, restoring history, revoking keys. `ctx.require_recent_mfa(300)`.

Brute force: attempts per user and per IP are limited (reusing the visitor rate limits of
[Access](access.md#rate-limits)); repeated failure locks the factor, not the account, and notifies the owner.

## Identity providers

- **SAML 2.0** is added as an auth bridge under `bridges/auth_and_identity/saml`, implementing the `AuthBridge`
  trait like the existing ones. It supports SP-initiated sign-in, signed assertions, and attribute-to-role mapping.
- **Per-organization provider config.** `resolve_bridge` in `facets/authentication/src/bridges.rs` currently ignores its
  database argument, so providers are installation-wide. It will read the organization's `bridge.<name>.*` settings
  (the all-or-nothing rule of [Bridges](../bridges.md) applies), so each company can bring its own identity provider.
- **Group and role mapping**: provider groups map to organization roles by a rule table the owner edits; unmapped
  users get a default role or are refused (a setting).
- **Just-in-time accounts** and **SCIM provisioning** (create, disable, delete members from the provider) are
  supported by the same mapping; disabling at the provider ends sessions at the next check.
- When the provider already did a second factor (`amr` claim), the organization may accept it instead of asking again.

## API tokens and MFA

[Tokens](api_and_webhooks.md) are the answer for machines: they never go through a second factor, and creating or
raising one requires a recent factor.

## Commands and endpoints

Browser endpoints (`/api/auth/mfa/enroll`, `/verify`, `/recovery`, `/devices`). Plugin-visible: `auth::require_recent_mfa`
(capability `auth::step_up`), `auth::mfa_state { user }` (capability `auth::read`).

## Tables

`user_factors` (type, encrypted secret or credential id and public key, label, last used), `recovery_codes`
(hash, used_at), `trusted_devices`, session column `mfa_level` and `mfa_at`.

## Not in scope

Hardware token management for administrators, risk-based "impossible travel" scoring, passwordless-only mode in the first
version (passkeys are an additional way in).

## Build order

1. Sign-in challenge and `/mfa/challenge/*`, with TOTP and recovery codes (slice 1 above).
2. Policy settings and step-up call.
3. WebAuthn.
4. Per-organization provider config, SAML, role mapping.
5. SCIM.

## Decide

| # | Question | Proposal |
|---|---|---|
| 1 | Where is the second factor enforced? | **In `finish_sign_in`**, before any session exists (one place for all sign-in paths; a challenge, not a pending session). |
| 2 | Default policy for new organizations | **`optional`**, with `required_for_roles: [org_admin]` pre-filled. |
| 3 | Recommend SMS codes? | **No**, off by default. |
| 4 | Provider config scope | **Per organization**, falling back to the global provider. |
| 5 | SCIM in the first release? | **No**, after SAML. |
