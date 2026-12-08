-- ================================================
-- Jobs that belong to one key of a scope (see docs/architecture/scheduler.md)
--
-- `scope`: `<plugin>.<scope>:<key>` (`company.company:abc`), the key the request that queued the job was working in. The job
-- then runs in that key. A recurring task of a plugin that keeps its data per scope has none and runs once for every key.
-- ================================================
DEFINE FIELD IF NOT EXISTS scope ON TABLE jobs TYPE option<string | NONE>;
