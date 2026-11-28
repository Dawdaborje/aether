# Security policy

## Supported versions

Aether is pre-1.0. Only the latest commit on `main` gets security fixes; there are no
maintained release branches yet.

| Version | Supported |
|---|---|
| `main` (0.1.x) | Yes |
| Anything older | No |

## Reporting a vulnerability

Please do not open a public issue, pull request or discussion for a security problem.

Report it privately through GitHub: open the repository's **Security** tab and choose
**Report a vulnerability** (<https://github.com/Dawdaborje/aether/security/advisories/new>).

Include what you can of:

- the component (kernel, a facet, the web app, a bridge, the plugin runtime);
- the version or commit you tested;
- steps to reproduce, or a proof of concept;
- what an attacker gains (data read or changed, a capability bypassed, code run, …).

You will get a reply in the advisory thread. Once a fix is ready we agree on a disclosure
date with you, publish the advisory and credit you unless you ask not to be named.

## Scope

In scope: this repository, in particular

- capability checks (a plugin calling a kernel command it did not declare);
- the plugin sandboxes (WebAssembly, Lua, Rhai) and anything that escapes them;
- tenant and organization isolation in the database;
- authentication, sessions and role checks;
- the theme validator (theme stylesheets, SVG sprites and screen definitions are meant to
  be unable to fetch or run anything; see `docs/architecture/themes.md`).

Out of scope: plugins and themes kept in other repositories (report those to their
authors), and problems that need an administrator to install a plugin or theme they
should not trust.
