---
title: "Aether Database design"
description: "As I am deciding to make aether database driven archietecture and try as much as possible to store the entire application state in the database."
section: architecture
status: stable
order: 130
---
# Aether Database design
As I am deciding to make aether database driven archietecture and try as much as possible to store the entire application state in the database.
The database in choice here is **surrealdb**, and the reason why is that surrealdb has 3 types of database baked into 1, and it makes it easy to keep kernel data and the organization's data in separate databases.

## Core Table Design
These are the core tables that store the application state. They are always in the main (core) database rather than the organization's database.

### Organization Table
This table stores the details of the installation's organization. (Several organizations in one installation are part of Aether Enterprise.)

### Settings Tables
This setting is to store settings values for configuration and it is designed to be flexible to add new settings.
The settings is divided into 2:

- Global Settings : Settings for the whole installation, which the organization can override. (table name: gl_settings)
- Organization Settings : This is a settings that is specific to an organization. (table name: settings)
