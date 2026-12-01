---
title: "Database"
description: "Aether keeps the whole application state in SurrealDB: kernel tables in the core database, the organization's records in its own database."
section: architecture
status: stable
order: 130
---
# Database

Aether stores its whole application state in **SurrealDB**. One SurrealDB server holds several databases,
which keeps kernel data and the organization's data apart.

## Core tables

These tables hold the application state. They always live in the core database, never in the organization's
database.

### Organization

The details of the installation's organization. (Several organizations in one installation are part of Aether
Enterprise.)

### Settings

Settings are stored as values, so new settings need no schema change. There are two tables:

- **Global settings** (`gl_settings`): settings for the whole installation, which the organization can override.
- **Organization settings** (`settings`): settings for the organization only.
