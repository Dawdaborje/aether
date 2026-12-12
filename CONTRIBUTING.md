# Contributing to Aether

## Branches: everything goes to `dev`

- `main` is the stable branch and the repository's default. `dev` is the integration branch: it is
  where work lands first and it is not guaranteed stable.
- **Every pull request targets `dev`**. GitHub proposes `main` because it is the default: change the
  base branch to `dev` when you open the pull request. A pull request into `main` that does not come
  from `dev` fails CI.
- Start a branch from `dev` (`feature/<name>`, `fix/<name>`, `docs/<name>`), push it to
  `Dawdaborje/aether`, and open the pull request into `dev`.
- A pull request is merged into `dev` only when CI is green (format, clippy, tests, the web checks).
- `main` only receives merges from `dev`, once everything on `dev` passes CI and the tests. Each
  release is a tag `vX.Y.Z` on `main`; the release workflow builds from the tag.
- Nobody pushes straight to `dev` or `main`.

## Versions follow Semantic Versioning

The version is `MAJOR.MINOR.PATCH`. Every pull request that changes behaviour bumps it, by the
biggest kind of change it contains:

| Change | Bump | Example |
|---|---|---|
| Breaking: a plugin API, config key, command, migration or stored format stops working as before | MAJOR (while the version is `0.x`: MINOR) | removing a manifest key |
| New capability, backwards compatible | MINOR | model `extends` and `inherits` |
| Fix, performance, docs that change what the software says, internal change with no new capability | PATCH | a wrong error message |
| Tests, CI, comments, formatting only | none | |

One number covers the whole workspace: bump `version` in the `[package]` of **every** crate
(`aether/Cargo.toml`, `facets/*`, `bridges/*`, ...), `Cargo.lock`, the "Version x.y.z" line in
`README.md`, and add the change under a new `## [x.y.z] - date` heading in `CHANGELOG.md`
(`Added`, `Changed`, `Fixed`, `Removed`). Bump from the version currently on `dev`, not on your
branch's starting point: if another pull request landed first, rebase and bump again.

## Before you open the pull request

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
cd web && pnpm install --frozen-lockfile && pnpm check && pnpm test   # when you touched web/
```

Tests that need a database skip themselves unless `AETHER_TEST_DB` is set; to run them:

```sh
surreal start memory --user root --pass root --bind 127.0.0.1:18000
AETHER_TEST_DB=127.0.0.1:18000 cargo test --workspace -- --ignored
```

A change comes with its tests. A new model, manifest or command behaviour also changes the page
under `docs/` that describes it.

## Where documentation goes

`docs/` is kernel documentation only; a plugin's own design goes in that plugin's repo. See
`CLAUDE.md`.
