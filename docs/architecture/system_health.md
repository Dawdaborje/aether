---
title: "System health"
description: "The desk page and API that show whether the database, scheduler, plugin runtime and cache are working, and the page with the figures of every request."
section: architecture
status: stable
order: 265
---
# System health

Super users open **`/desk/health`** (desk nav, super users only) to see whether the server is
working, without reading logs. The page refreshes every 10 seconds while its tab is visible.

## What it checks

Each area gets a status, `ok`, `warn` or `error`, and a sentence saying why. The page headline
is the worst of them.

| Area | `error` when | `warn` when |
| --- | --- | --- |
| Database | the core database does not answer a trivial query | it takes 250 ms or more |
| Scheduler | no scheduler node has reported in during the last 30 seconds | the scheduler is paused |
| Plugin runtime | – | plugins have timed out waiting to compile, been turned away because the queue was full, or been refused, since start-up |
| Cache (Mantle) | – | 90% or more of the cache budget is in use |
| Mode | – | development mode is on (session cookies are sent without the `Secure` flag) |

The counters for the plugin runtime and the cache are since the process started, so a warning
that stays after a one-off burst clears when the server restarts. The cache and plugin
runtime details also appear on the [Mantle](mantle.md) page and in the runtime stats.

## API

`GET /api/desk/health` (a signed-in super user only) returns `status`, the list of `checks`
(`id`, `label`, `level`, `detail`), and the numbers behind them: `server` (version, uptime,
development mode), `database` (answering, response time, organization count), `scheduler`
(paused, the nodes that reported in), `plugins` (the runtime stats) and `cache`.

The call runs one trivial query and reads counters held in memory; it does not count jobs
across organizations, so it stays cheap on a platform with many of them.

## Requests

**`/desk/requests`** (super users only) shows how the server answers, for the last hour, 24 hours or 7 days:

- how many requests, the average time, the time half, 95% and 99% of them stayed within, and the slowest;
- how much of that time was the database, and how fast the database answers one call;
- errors (`5xx`) and refusals (`4xx`), over time and in total;
- the same figures for each address, user, organization, and app, model and database command;
- the slowest requests, and the last 200 failures with their cause: requests that broke, and background jobs too.

`GET /api/desk/requests?period=hour|day|week` returns the figures.

`aether_core::request_log` counts each request in `request_stats` (in `aether_core_base`), and whatever runs during the
request adds what it knows by the request id: who the caller is, the time of each database command, and why a plugin
call broke. The figures are totals, in slots of five minutes (kept a day) and an hour (kept a week). They are saved to
`request_stats.json` in `app_dir` every five minutes and when the server stops, so a restart keeps them; a crash loses at
most the last five minutes.

What to know when reading them:

- **Percentiles are estimates**, worked out from groups of times (up to 25 ms, 50 ms, 75 ms…).
- **Database time** is the `db::`, `report::` and `history::` commands of plugins, with their access checks. Queries the
  kernel makes for itself, such as reading a session, are not timed.
- An event stream is counted until it opens, not for as long as it stays open. A request whose caller hangs up before
  the answer is not counted, and neither are the web app's own files (`/web`).
- One slot counts at most 150 different names in each list; the rest is counted together as "others".
- Each process counts its own requests.

A page inside Aether cannot say that Aether is down: point an uptime service at `GET /api/health` for that.

## Not covered yet

The page does not show per-organization job backlogs, rate-limit blocks, media storage or
the audit trail. The scheduler and the limiters keep their counters per process, so a
multi-node installation would need each node to report its own.
