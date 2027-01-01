---
title: "Get started"
description: "Configure the embedded database, initialize the installation and start the server."
section: guide
status: stable
order: 20
---
# Get started

Three steps from nothing to a running server. Install the [prerequisites](./prerequisite.md) first.

## 1. Generate a configuration file

Write a default `aether.toml` configuration file:

```sh
aether -q aether.toml
```

Edit the generated `[database]` section to use Aether's embedded database. Replace the sample `host`, `port`, `user`, and `password` fields with:

```toml
[database]
path = "data/db"
```

Aether creates this folder when it starts. Use `path = "memory"` instead if you want a temporary database that is discarded when Aether exits. You do not need to install or start a separate database server.

For a high-traffic production deployment, you can use an external SurrealDB server instead: remove `path` and configure the database connection fields (`host`, `port`, `user`, and `password`) in this section. This lets you manage database resources separately from the Aether process.

## 2. Initialize the database

Prepare the schema and initial administrator setup:

```sh
aether -c aether.toml --init
```

## 3. Start the server

Launch the Aether kernel:

```sh
aether -c aether.toml --serve
```

On a fresh installation, `aether --serve` also prepares the schema and serves a setup page at `/web/setup` if initialization has not been completed yet.

## Verify health

`GET /api/health` requires no authentication and returns `200 {"status":"ok"}` when the embedded database responds within 2 seconds:

```sh
curl http://127.0.0.1:7890/api/health
```

## Running with Docker

Each tagged release publishes a container image that reads `/etc/aether/aether.toml`, stores data in `/var/lib/aether`, and listens on port `7890`. For a persistent embedded database in Docker, set `path = "/var/lib/aether/db"` in the mounted configuration:

```sh
docker run -p 7890:7890 \
  -v ./aether.toml:/etc/aether/aether.toml:ro \
  -v aether-data:/var/lib/aether \
  ghcr.io/<owner>/<repo>:<version>
```

> **Production HTTPS.** Aether serves plain HTTP. In production, place a reverse proxy such as Caddy or nginx in front of port `7890` to terminate TLS and configure `trusted_proxies` under `[server]` in `aether.toml`.

## Write your first plugin

The server answers the API and these docs; the screens are drawn by the web app in `web/` (`npm install && npm run dev`).
The [plugin author tutorial](./plugin/tutorial/README.md) builds a small task list from an empty folder, one short
chapter at a time, and the first four chapters take about half an hour. Prefer to have an assistant write the plugin?
See [Build plugins with an LLM](./mcp.md). See also [Running Aether](./architecture/running.md).
