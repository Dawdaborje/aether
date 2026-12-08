---
title: "Chapter 0: Set up"
description: "Install the aether binary, start a database, create the first administrator and open the dev server."
section: plugin
status: stable
order: 12
---
# Chapter 0: Set up

**Goal:** a running Aether you can sign in to. Everything later happens in this folder.

## 1. What you need

- The `aether` program: one binary that is both the command line and the server.

See [Prerequisite](../../prerequisite.md) for the details. Check that it is on your path (it should print something rather than "command not found"):

```sh
aether --help
```

## 2. Make a working folder

```sh
mkdir tasks-tutorial && cd tasks-tutorial
```

Aether keeps its database inside its own process, in a folder next to you, so there is nothing else to install or start.
To use an external SurrealDB instead, see [Using an external SurrealDB](#using-an-external-surrealdb) at the end.

## 3. Write the configuration

In the same folder:

```sh
aether -q aether.toml
```

This writes `aether.toml` with sensible defaults. For this tutorial the only change is to turn on development mode,
so the server reloads plugins when files change. Open the file, find this setting under `[configuration]` and change
`false` to `true` (do not add a second `[configuration]` table; a file may have each table only once):

```toml
is_development_mode = true
```

Now make Aether use its own database. Under `[database]`, delete the `host`, `port`, `user` and `password` lines and add a
`path`:

```toml
[database]
path = "data/db"
```

The folder is created on first start. The web server listens on port `7890`. (`--db-path` sets the same thing from
the command line.)

## 4. Create the first administrator

```sh
aether -c aether.toml --init --admin-username admin --admin-password 'choose-a-password'
```

`--init` prepares the database, adds the standard settings and creates your administrator. A fresh install has **one
organization**, called `main`, which `--init` creates for you. Everything in this tutorial happens in it. (See
[Organizations](../../architecture/organizations.md).)

## 5. Start the server

```sh
aether -c aether.toml --serve --watch
```

`--watch` reloads a plugin when you change one of its files. The server answers the API and the documentation: open
<http://localhost:7890/docs> to check that it is up.

## 6. The web app

The screens you will use from chapter 3 on (the Apps screen, lists, forms) are drawn by the web app. It is a separate
project, the `web/` folder of the Aether repository, that talks to the server:

```sh
cd web
npm install
npm run dev
```

Open the address it prints (<http://localhost:7856>) and sign in as `admin`. It forwards `/api` to the server on port
`7890`; if your server listens elsewhere, set `PUBLIC_API_BASE_URL` to its address before `npm run dev`. You should see the
Apps screen, empty or with a few built-in tiles. This is where Tasks will appear. Chapters 0 to 2 need only the command
line, so you can leave this until chapter 3.

> **Stuck?**
> - *the embedded database ... is in use by a running Aether*: only one Aether can open the data folder. Stop the running
>   server before running other `aether` commands (`plugin ...`, `--init`, ...), or use an external SurrealDB.
> - *connection refused* when running `--init`: you are using an external SurrealDB that is not running, or not on port 8000 (check `[database]` in
>   `aether.toml`).
> - *`/docs` does not load*: look at the terminal where the server runs; it prints the address it listens on.
> - *the web app shows a network error*: it cannot reach the server; check `PUBLIC_API_BASE_URL` and that the server is running.
> - *forgot the password*: `aether -c aether.toml --change-password admin --password new-secret`.

## Using an external SurrealDB

Install [SurrealDB](https://surrealdb.com/docs/running/installation) and start it:

```sh
surreal start rocksdb://surrealdb --user root --pass root
```

Leave `[database]` as `aether -q` wrote it (`host`, `port`, `user`, `password`, `namespace`), changed to match your
server. Do not set `path` as well: setting both is an error. Choose this for production with `aether_manager`, standby
servers, or when other tools need to reach the database.

Embedded limits: one process per data folder (no second Aether, no Surrealist or `surreal sql` on a live database), and the
database and Aether share memory and crash together.

Next: [Chapter 1, Hello, plugin](01-hello.md).
