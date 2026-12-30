//! Figures about every HTTP request, for the desk's Requests page: how many, how long they took, how much of that
//! was the database, who made them, and what failed and why.
//!
//! Kept in memory for this process and saved to one file (see [`keep_in`]), so a restart does not lose them. No
//! request is stored on its own, except the slowest of each period and the latest failures.
//!
//! `aether_core::request_log` opens a request with [`begin`] and closes it with [`InFlight::finish`]. Whatever runs
//! in between adds what it knows by request id: [`caller`], [`database`], [`failed`].

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Two sizes of slot: short ones for the last day, hourly ones for the last week.
const SHORT: i64 = 300;
const SHORT_KEPT: i64 = 24 * 3600;
const HOUR: i64 = 3600;
const HOURS_KEPT: i64 = 7 * 24 * 3600;

/// Different addresses, users… counted apart in one slot; the rest is counted together as [`OTHERS`].
const MAX_NAMES: usize = 150;
pub const OTHERS: &str = "(others)";
/// Callers with no user behind them.
pub const VISITOR: &str = "(visitor)";
pub const NOBODY: &str = "(none)";
pub const NO_ADDRESS: &str = "(no such address)";
const SLOWEST_KEPT: usize = 10;
const FAILURES_KEPT: usize = 200;
const CAUSE_CHARS: usize = 400;
const SAVE_EVERY: Duration = Duration::from_secs(300);

/// Upper ends, in ms, of the groups the times are counted in; the last group is everything slower.
const STEPS: [u32; 15] = [2, 5, 10, 25, 50, 75, 100, 150, 250, 500, 1000, 2500, 5000, 10_000, 30_000];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Figures {
    pub count: u64,
    /// Answers `400` to `499`.
    pub refused: u64,
    /// Answers from `500`; for database commands, the ones that failed.
    pub errors: u64,
    total_ms: f64,
    max_ms: f64,
    db_ms: f64,
    db_calls: u64,
    steps: [u64; 16],
}

impl Figures {
    fn add(&mut self, ms: f64, status: u16, db_ms: f64, db_calls: u64) {
        self.count += 1;
        self.refused += u64::from((400..500).contains(&status));
        self.errors += u64::from(status >= 500);
        self.total_ms += ms;
        self.max_ms = self.max_ms.max(ms);
        self.db_ms += db_ms;
        self.db_calls += db_calls;
        self.steps[STEPS.partition_point(|end| f64::from(*end) < ms)] += 1;
    }

    fn merge(&mut self, other: &Self) {
        self.count += other.count;
        self.refused += other.refused;
        self.errors += other.errors;
        self.total_ms += other.total_ms;
        self.max_ms = self.max_ms.max(other.max_ms);
        self.db_ms += other.db_ms;
        self.db_calls += other.db_calls;
        for (mine, theirs) in self.steps.iter_mut().zip(other.steps) {
            *mine += theirs;
        }
    }

    /// The time that `share` of the requests stayed under, estimated inside its group. `None` without requests.
    fn percentile(&self, share: f64) -> Option<f64> {
        let wanted = self.count as f64 * share;
        let mut seen = 0.0;
        for (group, count) in self.steps.iter().enumerate().filter(|(_, count)| **count > 0) {
            let count = *count as f64;
            if seen + count >= wanted {
                let from = if group == 0 { 0.0 } else { f64::from(STEPS[group - 1]) };
                let to = STEPS.get(group).map_or(self.max_ms, |end| f64::from(*end));
                return Some((from + (to - from) * ((wanted - seen) / count)).min(self.max_ms));
            }
            seen += count;
        }
        None
    }

    fn per_request(&self, sum: f64) -> Option<f64> {
        (self.count > 0).then(|| sum / self.count as f64)
    }
}

/// [`Figures`] worked out for a reader.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub count: u64,
    pub refused: u64,
    pub errors: u64,
    pub average_ms: Option<f64>,
    /// Half of the requests were faster.
    pub median_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub max_ms: f64,
    /// Database time in one request, on average.
    pub database_ms: Option<f64>,
    pub database_calls: Option<f64>,
}

impl From<&Figures> for Summary {
    fn from(figures: &Figures) -> Self {
        Self {
            count: figures.count,
            refused: figures.refused,
            errors: figures.errors,
            average_ms: figures.per_request(figures.total_ms),
            median_ms: figures.percentile(0.5),
            p95_ms: figures.percentile(0.95),
            p99_ms: figures.percentile(0.99),
            max_ms: figures.max_ms,
            database_ms: figures.per_request(figures.db_ms),
            database_calls: figures.per_request(figures.db_calls as f64),
        }
    }
}

/// One request worth showing on its own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    /// Unix seconds.
    pub at: i64,
    pub request_id: String,
    pub method: String,
    pub route: String,
    /// `0` for work outside a request, such as a scheduled job.
    pub status: u16,
    pub ms: f64,
    pub db_ms: f64,
    pub user: String,
    pub org: Option<String>,
    /// Why it failed, in the words of the log.
    pub cause: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Slot {
    all: Figures,
    routes: HashMap<String, Figures>,
    users: HashMap<String, Figures>,
    orgs: HashMap<String, Figures>,
    /// Every database command.
    database: Figures,
    /// The same by `plugin · model · command`.
    commands: HashMap<String, Figures>,
    slowest: Vec<Seen>,
}

fn named<'a>(names: &'a mut HashMap<String, Figures>, name: &str) -> &'a mut Figures {
    let name = if names.len() >= MAX_NAMES && !names.contains_key(name) { OTHERS } else { name };
    names.entry(name.to_string()).or_default()
}

fn keep_slowest(slowest: &mut Vec<Seen>, seen: &Seen) {
    if slowest.len() >= SLOWEST_KEPT && slowest.last().is_some_and(|last| last.ms >= seen.ms) {
        return;
    }
    let place = slowest.partition_point(|one| one.ms >= seen.ms);
    slowest.insert(place, seen.clone());
    slowest.truncate(SLOWEST_KEPT);
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Store {
    /// By the Unix second each slot starts at.
    short: BTreeMap<i64, Slot>,
    hours: BTreeMap<i64, Slot>,
    failures: VecDeque<Seen>,
    #[serde(skip)]
    changed: bool,
}

/// What is known so far about a request being answered.
#[derive(Debug, Default)]
struct Trace {
    user: Option<String>,
    org: Option<String>,
    db_ms: f64,
    db_calls: u64,
    cause: Option<String>,
}

impl Store {
    fn slots(&mut self, now: i64) -> [&mut Slot; 2] {
        self.changed = true;
        let (short, hour) = (now - now.rem_euclid(SHORT), now - now.rem_euclid(HOUR));
        if !self.short.contains_key(&short) {
            self.short.retain(|at, _| *at > now - SHORT_KEPT);
        }
        if !self.hours.contains_key(&hour) {
            self.hours.retain(|at, _| *at > now - HOURS_KEPT);
        }
        [self.short.entry(short).or_default(), self.hours.entry(hour).or_default()]
    }

    fn request(&mut self, seen: Seen, db_calls: u64) {
        for slot in self.slots(seen.at) {
            slot.all.add(seen.ms, seen.status, seen.db_ms, db_calls);
            named(&mut slot.routes, &format!("{} {}", seen.method, seen.route)).add(seen.ms, seen.status, seen.db_ms, db_calls);
            named(&mut slot.users, &seen.user).add(seen.ms, seen.status, seen.db_ms, db_calls);
            if let Some(org) = &seen.org {
                named(&mut slot.orgs, org).add(seen.ms, seen.status, seen.db_ms, db_calls);
            }
            keep_slowest(&mut slot.slowest, &seen);
        }
        if seen.status >= 500 || seen.cause.is_some() {
            self.failure(seen);
        }
    }

    fn command(&mut self, now: i64, name: &str, ms: f64, ok: bool) {
        // Only the count, time and success matter here; a command has no HTTP status.
        let status = if ok { 200 } else { 500 };
        for slot in self.slots(now) {
            slot.database.add(ms, status, 0.0, 0);
            named(&mut slot.commands, name).add(ms, status, 0.0, 0);
        }
    }

    fn failure(&mut self, seen: Seen) {
        self.changed = true;
        self.failures.push_front(seen);
        self.failures.truncate(FAILURES_KEPT);
    }

    fn report(&self, now: i64, period: Period) -> Report {
        let (slots, size, points, step) = match period {
            Period::Hour => (&self.short, SHORT, 12, SHORT),
            Period::Day => (&self.hours, HOUR, 24, HOUR),
            Period::Week => (&self.hours, HOUR, 28, 6 * HOUR),
        };
        // The newest point ends with the slot being filled now.
        let end = now - now.rem_euclid(size) + size;
        let from = end - points * step;
        let mut sum = Slot::default();
        let mut series = Vec::new();
        for point in 0..points {
            let at = from + point * step;
            let (mut all, mut database) = (Figures::default(), Figures::default());
            for slot in slots.range(at..at + step).map(|(_, slot)| slot) {
                all.merge(&slot.all);
                database.merge(&slot.database);
                for (into, of) in [
                    (&mut sum.routes, &slot.routes),
                    (&mut sum.users, &slot.users),
                    (&mut sum.orgs, &slot.orgs),
                    (&mut sum.commands, &slot.commands),
                ] {
                    for (name, figures) in of {
                        into.entry(name.clone()).or_default().merge(figures);
                    }
                }
                sum.slowest.extend(slot.slowest.iter().cloned());
            }
            sum.all.merge(&all);
            sum.database.merge(&database);
            series.push(Point { at, requests: Summary::from(&all), database: Summary::from(&database) });
        }
        sum.slowest.sort_by(|a, b| b.ms.total_cmp(&a.ms));
        sum.slowest.truncate(20);
        let rows = |names: HashMap<String, Figures>| {
            let mut rows: Vec<Row> =
                names.into_iter().map(|(name, figures)| Row { name, label: None, figures: Summary::from(&figures) }).collect();
            rows.sort_by(|a, b| b.figures.count.cmp(&a.figures.count).then_with(|| a.name.cmp(&b.name)));
            rows
        };
        Report {
            from,
            // The first slot anything was counted in: figures before it are missing, not zero.
            counted_from: self.hours.keys().next().copied(),
            requests: Summary::from(&sum.all),
            database: Summary::from(&sum.database),
            people: sum.users.keys().filter(|name| !name.starts_with('(')).count(),
            points: series,
            routes: rows(sum.routes),
            users: rows(sum.users),
            orgs: rows(sum.orgs),
            commands: rows(sum.commands),
            slowest: sum.slowest,
            failures: self.failures.iter().filter(|failure| failure.at >= from).cloned().collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Hour,
    Day,
    Week,
}

#[derive(Debug, Clone, Serialize)]
pub struct Point {
    pub at: i64,
    pub requests: Summary,
    pub database: Summary,
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub name: String,
    /// The name to show, when `name` is an id.
    pub label: Option<String>,
    #[serde(flatten)]
    pub figures: Summary,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub from: i64,
    pub counted_from: Option<i64>,
    pub requests: Summary,
    pub database: Summary,
    /// Signed-in users who made a request.
    pub people: usize,
    pub points: Vec<Point>,
    pub routes: Vec<Row>,
    pub users: Vec<Row>,
    pub orgs: Vec<Row>,
    pub commands: Vec<Row>,
    pub slowest: Vec<Seen>,
    pub failures: Vec<Seen>,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(Mutex::default);
static OPEN: LazyLock<Mutex<HashMap<String, Trace>>> = LazyLock::new(Mutex::default);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn millis(time: Duration) -> f64 {
    // Three decimals are plenty, and keep the saved file small.
    (time.as_secs_f64() * 1_000_000.0).round() / 1000.0
}

/// A request being answered. Dropped without [`finish`](Self::finish) when the caller hangs up: not counted.
pub struct InFlight {
    request_id: String,
    started: Instant,
}

/// Start counting a request.
pub fn begin(request_id: &str) -> InFlight {
    lock(&OPEN).insert(request_id.to_string(), Trace::default());
    InFlight { request_id: request_id.to_string(), started: Instant::now() }
}

impl InFlight {
    /// The answer is ready. `pattern` is the route that matched, if any.
    pub fn finish(self, method: &str, pattern: Option<&str>, path: &str, status: u16) {
        let trace = lock(&OPEN).remove(&self.request_id).unwrap_or_default();
        let ms = millis(self.started.elapsed());
        let seen = Seen {
            at: now(),
            request_id: self.request_id.clone(),
            method: method.to_string(),
            route: route_name(pattern, path, status),
            status,
            ms,
            // Commands inside one another are both timed; the database cannot take longer than the request.
            db_ms: trace.db_ms.min(ms),
            user: trace.user.unwrap_or_else(|| NOBODY.to_string()),
            org: trace.org.or_else(|| hook_org(pattern, path, status)),
            cause: trace.cause,
        };
        lock(&STORE).request(seen, trace.db_calls);
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        lock(&OPEN).remove(&self.request_id);
    }
}

/// Who is making the request, once known. `user` is a record id, or [`VISITOR`].
pub fn caller(request_id: &str, user: &str, org: &str) {
    if let Some(trace) = lock(&OPEN).get_mut(request_id) {
        trace.user = Some(user.to_string());
        trace.org = Some(org.to_string());
    }
}

/// Whether a kernel command is work of the database.
pub fn is_database_command(command: &str) -> bool {
    ["db::", "report::", "history::"].iter().any(|family| command.starts_with(family))
}

/// A plugin's database command was answered, for a request or a background job.
pub fn database(request_id: &str, name: &str, time: Duration, ok: bool) {
    let ms = millis(time);
    if let Some(trace) = lock(&OPEN).get_mut(request_id) {
        trace.db_ms += ms;
        trace.db_calls += 1;
    }
    lock(&STORE).command(now(), name, ms, ok);
}

/// `what` (`plugin.function`) broke. In a request the cause is shown with it; anywhere else it is a failure of its own.
pub fn failed(request_id: &str, org: &str, what: &str, cause: &str) {
    let cause: String = format!("{what}: {cause}").chars().take(CAUSE_CHARS).collect();
    if let Some(trace) = lock(&OPEN).get_mut(request_id) {
        // The first is the innermost: the later ones only pass it on.
        trace.cause.get_or_insert(cause);
        return;
    }
    lock(&STORE).failure(Seen {
        at: now(),
        request_id: request_id.to_string(),
        route: what.to_string(),
        user: NOBODY.to_string(),
        org: Some(org.to_string()),
        cause: Some(cause),
        ..Seen::default()
    });
}

pub fn report(period: Period) -> Report {
    // Copied out, so requests do not wait while a week is added up.
    let store = lock(&STORE).clone();
    store.report(now(), period)
}

/// The name a request is counted under: its route, with the plugin, function or page filled in where the route alone
/// says nothing. Only for addresses that exist, so made-up ones cannot fill the list.
fn route_name(pattern: Option<&str>, path: &str, status: u16) -> String {
    let Some(pattern) = pattern else { return NO_ADDRESS.to_string() };
    let exists = status < 400 || status == 422 || status >= 500;
    if !exists {
        return pattern.to_string();
    }
    if pattern.starts_with("/api/plugins/") {
        return path.to_string();
    }
    if pattern.starts_with("/api/hooks/{org}/") {
        let rest = path.splitn(5, '/').nth(4).unwrap_or_default();
        return format!("/api/hooks/{{org}}/{rest}");
    }
    // `/api/ui/pages/{*slug}`: the first part is the app; the rest can hold record ids and codes.
    if let Some((before, _)) = pattern.split_once("{*")
        && !before.contains('{')
        && let Some(rest) = path.strip_prefix(before)
    {
        return match rest.split_once('/') {
            Some((first, _)) => format!("{before}{first}/…"),
            None => format!("{before}{rest}"),
        };
    }
    pattern.to_string()
}

/// A hook has no user, but its address says which organization it is for.
fn hook_org(pattern: Option<&str>, path: &str, status: u16) -> Option<String> {
    (pattern?.starts_with("/api/hooks/{org}/") && (status < 400 || status >= 500))
        .then(|| path.split('/').nth(3).map(str::to_string))
        .flatten()
}

/// Read what an earlier run saved in `folder`, and save there from now on. Only the server calls this.
pub fn keep_in(folder: &Path) -> tokio::task::JoinHandle<()> {
    let file = file_in(folder);
    match std::fs::read(&file) {
        Ok(bytes) => match serde_json::from_slice::<Store>(&bytes) {
            Ok(saved) => *lock(&STORE) = saved,
            Err(error) => log::warn!("the saved request figures cannot be read, starting again: {error}"),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => log::warn!("the saved request figures cannot be opened: {error}"),
    }
    let folder = folder.to_path_buf();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(SAVE_EVERY).await;
            let folder = folder.clone();
            let _ = tokio::task::spawn_blocking(move || save_in(&folder)).await;
        }
    })
}

fn file_in(folder: &Path) -> PathBuf {
    folder.join("request_stats.json")
}

/// Save now; the server calls this when it stops.
pub fn save_in(folder: &Path) {
    let store = {
        let mut store = lock(&STORE);
        if !std::mem::take(&mut store.changed) {
            return;
        }
        store.clone()
    };
    let file = file_in(folder);
    let unfinished = file.with_extension("json.new");
    // Written beside it first, so a crash never leaves half a file.
    let written = serde_json::to_vec(&store)
        .map_err(std::io::Error::other)
        .and_then(|bytes| std::fs::write(&unfinished, bytes))
        .and_then(|()| std::fs::rename(&unfinished, &file));
    if let Err(error) = written {
        log::warn!("the request figures could not be saved: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn seen(at: i64, route: &str, ms: f64, status: u16) -> Seen {
        Seen { at, method: "GET".into(), route: route.into(), ms, status, user: "users:ada".into(), org: Some("acme".into()), db_ms: ms / 2.0, ..Seen::default() }
    }

    #[test]
    fn the_figures_are_average_percentiles_and_database_time() {
        let mut store = Store::default();
        for _ in 0..95 {
            store.request(seen(NOW, "/a", 20.0, 200), 2);
        }
        for _ in 0..5 {
            store.request(seen(NOW, "/b", 2000.0, 500), 2);
        }
        let report = store.report(NOW, Period::Hour);
        let all = &report.requests;
        assert_eq!((all.count, all.errors, all.max_ms), (100, 5, 2000.0));
        assert_eq!(all.average_ms, Some(119.0));
        assert_eq!((all.database_ms, all.database_calls), (Some(59.5), Some(2.0)));
        assert!(all.median_ms.is_some_and(|ms| (10.0..=25.0).contains(&ms)), "{all:?}");
        assert!(all.p99_ms.is_some_and(|ms| (1000.0..=2000.0).contains(&ms)), "{all:?}");
        assert_eq!((report.people, report.routes[0].name.as_str(), report.routes[1].figures.errors), (1, "GET /a", 5));
        assert_eq!((report.failures.len(), report.slowest[0].route.as_str()), (5, "/b"));
        assert_eq!(Summary::from(&Figures::default()).average_ms, None);
    }

    #[test]
    fn each_period_has_its_own_points_and_old_slots_go() {
        let mut store = Store::default();
        for (ago, status) in [(8 * 24 * HOUR, 200), (3 * 24 * HOUR, 200), (2 * HOUR, 404), (0, 200)] {
            store.request(seen(NOW - ago, "/a", 5.0, status), 0);
        }
        let count = |period| store.report(NOW, period).requests.count;
        assert_eq!((count(Period::Hour), count(Period::Day), count(Period::Week)), (1, 2, 3));
        assert_eq!(store.report(NOW, Period::Day).requests.refused, 1);
        // A point of the week is six hours, so it has the request of two hours ago too.
        for (period, points, newest) in [(Period::Hour, 12, 1), (Period::Day, 24, 1), (Period::Week, 28, 2)] {
            let report = store.report(NOW, period);
            assert_eq!(report.points.len(), points);
            // The newest point is the one being filled.
            assert_eq!(report.points[points - 1].requests.count, newest, "{period:?}");
        }
        assert_eq!(store.hours.len(), 3);
    }

    #[test]
    fn a_list_does_not_grow_without_end() {
        let mut store = Store::default();
        for i in 0..1000 {
            store.request(seen(NOW, &format!("/{i}"), f64::from(i), 500), 0);
        }
        let slot = &store.hours[&(NOW - NOW.rem_euclid(HOUR))];
        assert_eq!((slot.routes.len(), slot.slowest.len(), store.failures.len()), (MAX_NAMES + 1, SLOWEST_KEPT, FAILURES_KEPT));
        assert_eq!(slot.slowest[0].ms, 999.0);
        assert_eq!(store.report(NOW, Period::Day).requests.count, 1000);
    }

    #[test]
    fn a_route_is_named_by_what_it_opens_and_never_by_a_made_up_address() {
        let name = |pattern, path, status| route_name(Some(pattern), path, status);
        assert_eq!(name("/api/plugins/{plugin}/{function}", "/api/plugins/netops/router_header", 200), "/api/plugins/netops/router_header");
        assert_eq!(name("/api/plugins/{plugin}/{function}", "/api/plugins/x/y", 404), "/api/plugins/{plugin}/{function}");
        assert_eq!(name("/api/hooks/{org}/{plugin}/{name}", "/api/hooks/acme/netops/enrol", 200), "/api/hooks/{org}/netops/enrol");
        assert_eq!(name("/api/ui/pages/{*slug}", "/api/ui/pages/portal/pay/secret-code", 200), "/api/ui/pages/portal/…");
        assert_eq!(name("/api/ui/pages/{*slug}", "/api/ui/pages/hr", 200), "/api/ui/pages/hr");
        assert_eq!(name("/api/ui/users", "/api/ui/users", 200), "/api/ui/users");
        assert_eq!(route_name(None, "/.env", 404), NO_ADDRESS);
        assert_eq!(hook_org(Some("/api/hooks/{org}/{plugin}/{name}"), "/api/hooks/acme/netops/enrol", 200).as_deref(), Some("acme"));
        assert_eq!(hook_org(Some("/api/hooks/{org}/{plugin}/{name}"), "/api/hooks/made-up/netops/enrol", 404), None);
    }

    /// The only test that uses the process-wide store.
    #[test]
    fn a_request_gathers_its_user_database_time_and_cause_and_survives_a_restart() -> Result<(), Box<dyn std::error::Error>> {
        let request = begin("r1");
        caller("r1", "users:ada", "acme");
        database("r1", "crm · deal · db::find", Duration::from_millis(3), true);
        failed("r1", "acme", "crm.save", "out of fuel");
        failed("r1", "acme", "crm.outer", "passed on");
        std::thread::sleep(Duration::from_millis(5));
        request.finish("POST", Some("/api/plugins/{plugin}/{function}"), "/api/plugins/crm/save", 502);
        drop(begin("hung-up"));
        // A job: no request is open.
        failed("job-1", "acme", "hr.nightly", "out of fuel");
        assert!(lock(&OPEN).is_empty());

        let folder = tempfile::tempdir()?;
        save_in(folder.path());
        let saved: Store = serde_json::from_slice(&std::fs::read(file_in(folder.path()))?)?;
        let report = saved.report(now(), Period::Hour);
        assert_eq!((report.requests.count, report.requests.errors, report.database.count), (1, 1, 1));
        assert_eq!(report.requests.database_ms, Some(3.0));
        assert_eq!((report.users[0].name.as_str(), report.orgs[0].name.as_str()), ("users:ada", "acme"));
        let [job, request] = &report.failures[..] else { panic!("{:?}", report.failures) };
        assert_eq!((job.route.as_str(), job.status), ("hr.nightly", 0));
        assert_eq!((request.status, request.cause.as_deref()), (502, Some("crm.save: out of fuel")));
        Ok(())
    }
}
