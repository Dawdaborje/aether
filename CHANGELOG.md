# Changelog

Notable changes to Aether. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versions follow [Semantic Versioning](https://semver.org/) once 1.0 ships.

## [Unreleased]

### Changed

- The web app keeps one component set, its own `ui/*` components on `bits-ui`. IBM Carbon is
  now only the built-in default theme (tokens and CSS); `carbon-components-svelte` and
  `@carbon/charts-svelte` were removed.
- Components read their look from theme tokens (role radii such as `rounded-button` and
  `rounded-field`) instead of fixed classes. The default theme looks the same.

### Added

- Styling hooks for themes: every `ui/*` element has `data-part="ui.<component>[.<piece>]"`,
  and buttons, badges, alerts and sidebar buttons expose `data-variant` / `data-size`. See
  "Component styling hooks" in `docs/architecture/themes.md`.

### Fixed

- On the dev server a theme's colour, radius and font tokens lost to the app's own CSS;
  the theme's styles now stay last in `<head>`.

### Removed

- The unused `phosphor-svelte` and `@iconify/svelte` dependencies.

## [0.1.0] - 2026-11-07

### Added

- Initial open-source release: the single-organization edition of the kernel, facets,
  bridges and web app.

### Changed

- Host payroll moved to Aether Enterprise.

### Removed

- The remaining multi-organization code (organization hierarchy, organization switcher,
  organization selection in the header).
