use std::collections::BTreeSet;
use std::sync::Arc;

use super::{Route, RouteOutcome, dispatch_route, valid_method, valid_route_pattern};
use crate::web_error::WebFailure;

#[derive(Debug)]
struct Bucket {
    tokens: usize,
    /// Last instant accounted for refill; fractional elapsed time remains
    /// available for the next calculation.
    updated: std::time::Instant,
}

#[derive(Debug)]
struct RateLimiter {
    burst: usize,
    refill_per_second: usize,
    max_keys: usize,
    buckets: std::collections::HashMap<Arc<str>, Bucket>,
    /// The buckets by age, so a full limiter finds the oldest without a scan
    /// under the lock of the server.
    by_age: BTreeSet<(std::time::Instant, Arc<str>)>,
}

impl RateLimiter {
    fn new(options: &ServerOptions) -> Self {
        Self {
            burst: options.rate_limit_burst,
            refill_per_second: options.rate_limit_refill_per_second,
            max_keys: options.rate_limit_key_capacity,
            buckets: std::collections::HashMap::new(),
            by_age: BTreeSet::new(),
        }
    }

    fn allow(&mut self, key: &str, now: std::time::Instant) -> u64 {
        if let Some((key, _)) = self.buckets.get_key_value(key) {
            let key = Arc::clone(key);
            let Some(bucket) = self.buckets.get_mut(&key) else {
                return 1;
            };
            let elapsed_ms = now.saturating_duration_since(bucket.updated).as_millis();
            let refill =
                usize::try_from(elapsed_ms.saturating_mul(self.refill_per_second as u128) / 1_000)
                    .unwrap_or(usize::MAX);
            bucket.tokens = bucket.tokens.saturating_add(refill).min(self.burst);
            if refill > 0 {
                let converted_ms = refill as u128 * 1_000 / self.refill_per_second as u128;
                let converted = std::time::Duration::from_millis(
                    u64::try_from(converted_ms).unwrap_or(u64::MAX),
                );
                let updated = bucket.updated.checked_add(converted).unwrap_or(now);
                self.by_age.remove(&(bucket.updated, Arc::clone(&key)));
                self.by_age.insert((updated, key));
                bucket.updated = updated;
            }
            if bucket.tokens > 0 {
                bucket.tokens -= 1;
                return 0;
            }
            return 1;
        }
        if self.buckets.len() >= self.max_keys
            && let Some((_, oldest)) = self.by_age.pop_first()
        {
            self.buckets.remove(&oldest);
        }
        let key: Arc<str> = Arc::from(key);
        self.by_age.insert((now, Arc::clone(&key)));
        self.buckets.insert(
            key,
            Bucket {
                tokens: self.burst.saturating_sub(1),
                updated: now,
            },
        );
        0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServerOptions {
    pub active_connections: usize,
    pub backlog: usize,
    pub pending_work: usize,
    pub worker_count: usize,
    pub max_header_bytes: usize,
    pub max_header_fields: usize,
    pub max_target_bytes: usize,
    pub max_body_bytes: usize,
    pub trusted_proxy: bool,
    pub tls_handshake_ms: u64,
    pub header_read_ms: u64,
    pub body_read_ms: u64,
    pub idle_keep_alive_ms: u64,
    pub connection_total_ms: u64,
    pub stop_drain_ms: u64,
    pub rate_limit_burst: usize,
    pub rate_limit_refill_per_second: usize,
    pub rate_limit_key_capacity: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerStatus {
    Starting,
    Accepting,
    Draining,
    Stopped,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ServerStats {
    pub accepted: u64,
    pub active: u64,
    pub rejected: u64,
    pub timed_out: u64,
    pub completed: u64,
    pub failed: u64,
    pub rate_limited: u64,
    pub duration_total_ms: u64,
    pub duration_max_ms: u64,
}

impl ServerStats {
    fn increment(value: &mut u64) {
        *value = value.saturating_add(1);
    }
}

impl Default for ServerOptions {
    fn default() -> Self {
        let limits = crate::web_limits();
        Self {
            active_connections: limits.active_connections,
            backlog: limits.backlog,
            pending_work: limits.pending_work,
            worker_count: limits.worker_count,
            max_header_bytes: limits.max_header_bytes,
            max_header_fields: limits.max_header_fields,
            max_target_bytes: limits.max_target_bytes,
            max_body_bytes: limits.max_body_bytes,
            trusted_proxy: limits.trusted_proxy,
            tls_handshake_ms: limits.tls_handshake_ms,
            header_read_ms: limits.header_read_ms,
            body_read_ms: limits.body_read_ms,
            idle_keep_alive_ms: limits.idle_keep_alive_ms,
            connection_total_ms: limits.connection_total_ms,
            stop_drain_ms: limits.stop_drain_ms,
            rate_limit_burst: limits.rate_limit_burst,
            rate_limit_refill_per_second: limits.rate_limit_refill_per_second,
            rate_limit_key_capacity: limits.rate_limit_key_capacity,
        }
    }
}

/// The `INTEGER` parameters of `NEW ServerOptions(...)` and
/// `ServerOptions.New(...)`, before the final `trustedProxy` (bnweb.md,
/// "Server options").
pub const SERVER_OPTION_INTEGERS: usize = 17;

impl ServerOptions {
    /// The options as declared, in parameter order; stores any values and
    /// cannot fail. A negative value is stored as zero, which [`Self::validate`]
    /// refuses like any other value outside the bounds. Both backends build
    /// options here so they agree on what `NEW` stores.
    #[must_use]
    pub fn from_declared(values: &[i64; SERVER_OPTION_INTEGERS], trusted_proxy: bool) -> Self {
        let count = |index: usize| usize::try_from(values[index]).unwrap_or(0);
        let millis = |index: usize| u64::try_from(values[index]).unwrap_or(0);
        Self {
            active_connections: count(0),
            backlog: count(1),
            pending_work: count(2),
            worker_count: count(3),
            max_header_bytes: count(4),
            max_header_fields: count(5),
            max_target_bytes: count(6),
            max_body_bytes: count(7),
            trusted_proxy,
            tls_handshake_ms: millis(8),
            header_read_ms: millis(9),
            body_read_ms: millis(10),
            idle_keep_alive_ms: millis(11),
            connection_total_ms: millis(12),
            stop_drain_ms: millis(13),
            rate_limit_burst: count(14),
            rate_limit_refill_per_second: count(15),
            rate_limit_key_capacity: count(16),
        }
    }

    pub fn validate(&self) -> Result<(), WebFailure> {
        let limits = crate::web_limits();
        if self.active_connections == 0
            || self.active_connections > limits.active_connections_max
            || self.backlog == 0
            || self.backlog > limits.backlog_max
            || self.pending_work == 0
            || self.pending_work > limits.pending_work_max
            || self.worker_count == 0
            || self.worker_count > limits.worker_count_max
            || self.max_header_bytes == 0
            || self.max_header_bytes > limits.max_header_bytes
            || self.max_header_fields == 0
            || self.max_header_fields > limits.max_header_fields
            || self.max_target_bytes == 0
            || self.max_target_bytes > limits.max_target_bytes
            || self.max_body_bytes == 0
            || self.max_body_bytes > limits.max_body_bytes
            || self.max_body_bytes > limits.max_response_body_bytes
            || self.tls_handshake_ms == 0
            || self.tls_handshake_ms > limits.tls_handshake_max_ms
            || self.header_read_ms == 0
            || self.header_read_ms > limits.header_read_max_ms
            || self.body_read_ms == 0
            || self.body_read_ms > limits.body_read_max_ms
            || self.idle_keep_alive_ms == 0
            || self.idle_keep_alive_ms > limits.idle_keep_alive_max_ms
            || self.connection_total_ms == 0
            || self.connection_total_ms > limits.connection_total_max_ms
            || self.stop_drain_ms == 0
            || self.stop_drain_ms > limits.stop_drain_max_ms
            || self.rate_limit_burst == 0
            || self.rate_limit_burst > limits.rate_limit_burst_max
            || self.rate_limit_refill_per_second == 0
            || self.rate_limit_refill_per_second > limits.rate_limit_refill_per_second_max
            || self.rate_limit_key_capacity == 0
            || self.rate_limit_key_capacity > limits.rate_limit_key_capacity
        {
            return Err(WebFailure::InvalidArgument(
                crate::catalog::text("server.options_bounds").into(),
            ));
        }
        Ok(())
    }
}

pub struct ServerState {
    routes: Vec<Route>,
    started: bool,
    stopping: bool,
    closed: bool,
    failed: Option<()>,
    pending: usize,
    active_connections: usize,
    /// The place of each connection the listener took.
    seats: super::seats::Seats,
    /// Tells each connection how far `Stop` has gone.
    stop_phase: tokio::sync::watch::Sender<super::StopPhase>,
    listener: Option<std::thread::JoinHandle<()>>,
    /// Serves the connections, from the start to the end of the drain.
    runtime: Option<super::listener::ServerRuntime>,
    /// The bytes of the request bodies this server holds.
    bodies: bn_provider_abi::budget::SharedBytes,
    /// The most bytes of answers this server holds until its clients take them.
    pub(super) answers_limit: usize,
    /// One permit: without a queue, handlers run one at a time
    /// (`bnweb.md`, "Server lifecycle").
    serial_gate: std::sync::Arc<tokio::sync::Semaphore>,
    active_handler_tasks: std::sync::Arc<super::HandlerTasks>,
    drain_signal: std::sync::Arc<super::DrainSignal>,
    options: ServerOptions,
    rate_limiter: RateLimiter,
    stats: ServerStats,
    /// The `BNDispatch` queue that runs the handlers (`Server.UseQueue`).
    queue: Option<bn_provider_abi::shared_queue::SharedQueueHandle>,
    /// The server sessions (`Server.UseSessions`).
    sessions: Option<std::sync::Arc<super::sessions::SessionTable>>,
    /// Optional access log queue paired with a BN-owned `BNLog.Logger` slot (`Web.Server.New(logger)`).
    access_logs: super::AccessLogQueue,
    /// Registered static file mounts (`Server.Static`).
    /// each with what reads its files.
    static_mounts: Vec<(super::static_files::StaticMount, super::SharedOpener)>,
}

impl std::fmt::Debug for ServerState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerState")
            .field("routes", &self.routes)
            .field("started", &self.started)
            .field("stopping", &self.stopping)
            .field("closed", &self.closed)
            .field("active_connections", &self.active_connections)
            .field("options", &self.options)
            .field("stats", &self.stats)
            .field("has_logger", &(self.access_logs.slot() > 0))
            .field("static_mounts", &self.static_mounts.len())
            .finish_non_exhaustive()
    }
}

impl Default for ServerState {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerState {
    #[must_use]
    pub fn new() -> Self {
        let drain_signal = std::sync::Arc::new(super::DrainSignal::default());
        Self {
            routes: Vec::new(),
            started: false,
            stopping: false,
            closed: false,
            failed: None,
            pending: 0,
            active_connections: 0,
            seats: super::seats::Seats::default(),
            stop_phase: tokio::sync::watch::Sender::default(),
            listener: None,
            runtime: None,
            bodies: bn_provider_abi::budget::SharedBytes::new(
                crate::web_limits().bodies_in_flight_bytes,
            ),
            answers_limit: crate::web_limits().answers_in_flight_bytes,
            serial_gate: std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
            active_handler_tasks: std::sync::Arc::new(super::HandlerTasks::new(
                std::sync::Arc::clone(&drain_signal),
            )),
            drain_signal,
            options: ServerOptions::default(),
            rate_limiter: RateLimiter::new(&ServerOptions::default()),
            stats: ServerStats::default(),
            queue: None,
            sessions: None,
            access_logs: super::AccessLogQueue::default(),
            static_mounts: Vec::new(),
        }
    }
    /// Registers a static file mount point (before `Start`), whose files `opener`
    /// reads.
    pub fn add_static(
        &mut self,
        prefix: &str,
        directory: &str,
        opener: super::SharedOpener,
    ) -> Result<(), WebFailure> {
        self.before_start()?;
        let mount = super::static_files::StaticMount::new(prefix, directory)
            .map_err(|reason| WebFailure::InvalidArgument(reason.into()))?;
        self.static_mounts.push((mount, opener));
        self.static_mounts
            .sort_by_key(|(mount, _)| std::cmp::Reverse(mount.prefix.len()));
        Ok(())
    }
    /// Finds the static mount of a path: the mount, the path under it, and what
    /// reads its files.
    #[must_use]
    pub fn match_static_mount<'a>(
        &'a self,
        path: &'a str,
    ) -> Option<(
        &'a super::static_files::StaticMount,
        &'a str,
        &'a super::SharedOpener,
    )> {
        for (mount, opener) in &self.static_mounts {
            if let Some(subpath) = mount.match_path(path) {
                return Some((mount, subpath, opener));
            }
        }
        None
    }
    /// Attaches a BN-side `BNLog.Logger` registry slot for access records.
    pub fn attach_logger_slot(&mut self, slot: i32) {
        self.access_logs.attach_slot(slot);
    }
    /// Returns the attached BN-side logger slot, or `-1` if none.
    #[must_use]
    pub fn logger_slot(&self) -> i32 {
        self.access_logs.slot()
    }
    /// Returns whether queued access records are waiting to be flushed.
    #[must_use]
    pub fn has_access_log(&self) -> bool {
        self.access_logs.has_records()
    }
    /// Pops the oldest queued access record, if any.
    pub fn take_access_log(&mut self) -> Option<super::AccessLogRecord> {
        self.access_logs.pop()
    }
    /// Enqueues the access record of a served request if a logger is
    /// configured; the path is kept without its query.
    pub fn log_access(&mut self, record: super::AccessLogRecord) {
        let path = super::sanitized_path(&record.path);
        self.access_logs
            .push(super::AccessLogRecord { path, ..record });
    }
    /// Runs every handler as a task of `queue` (before `Start`).
    pub fn use_queue(
        &mut self,
        queue: bn_provider_abi::shared_queue::SharedQueueHandle,
    ) -> Result<(), WebFailure> {
        self.before_start()?;
        self.queue = Some(queue);
        Ok(())
    }
    /// Keeps server sessions (before `Start`).
    pub fn use_sessions(&mut self, capacity: i128, idle_ms: i128) -> Result<(), WebFailure> {
        self.before_start()?;
        self.sessions = Some(super::sessions::SessionTable::new(capacity, idle_ms)?);
        Ok(())
    }
    fn before_start(&self) -> Result<(), WebFailure> {
        if self.closed || self.stopping {
            return Err(WebFailure::ServerStoppingOrClosed);
        }
        if self.started {
            return Err(WebFailure::ServerAlreadyStarted);
        }
        Ok(())
    }
    #[must_use]
    pub fn queue(&self) -> Option<bn_provider_abi::shared_queue::SharedQueueHandle> {
        self.queue.clone()
    }
    #[must_use]
    pub fn sessions(&self) -> Option<std::sync::Arc<super::sessions::SessionTable>> {
        self.sessions.clone()
    }
    pub fn add_route(&mut self, method: String, pattern: String) -> Result<(), WebFailure> {
        if self.closed || self.stopping {
            return Err(WebFailure::ServerStoppingOrClosed);
        }
        if !valid_method(&method) || !valid_route_pattern(&pattern) {
            return Err(WebFailure::InvalidRoute(
                crate::catalog::text("route.invalid").into(),
            ));
        }
        self.routes.push(Route {
            method,
            pattern,
            order: self.routes.len(),
        });
        Ok(())
    }
    #[must_use]
    /// The method and the pattern of the route that serves a request: the method is
    /// `GET` for a `HEAD` request without a route of its own.
    pub fn matched_route(&self, method: &str, path: &str) -> Option<(String, String)> {
        super::route_for_request(&self.routes, method, path)
            .map(|(route, _)| (route.method.clone(), route.pattern().to_owned()))
    }
    #[cfg(test)]
    pub(crate) fn start(&mut self) -> Result<(), WebFailure> {
        self.start_with_options(ServerOptions::default())
    }
    pub fn start_with_options(&mut self, options: ServerOptions) -> Result<(), WebFailure> {
        if self.closed || self.stopping {
            return Err(WebFailure::ServerStoppingOrClosed);
        }
        if self.started {
            return Err(WebFailure::ServerAlreadyStarted);
        }
        options.validate()?;
        self.options = options;
        self.rate_limiter = RateLimiter::new(&self.options);
        self.started = true;
        Ok(())
    }
    pub(super) fn install_runtime(&mut self, runtime: super::listener::ServerRuntime) {
        self.runtime = Some(runtime);
    }
    /// The runtime of a server that drained, to end it without the state lock.
    pub(super) fn take_runtime(&mut self) -> Option<super::listener::ServerRuntime> {
        self.runtime.take()
    }
    /// The share of one request in the bodies this server holds.
    pub(crate) fn body_share(&self) -> bn_provider_abi::budget::Share {
        self.bodies.share()
    }
    pub(crate) fn serial_gate(&self) -> std::sync::Arc<tokio::sync::Semaphore> {
        std::sync::Arc::clone(&self.serial_gate)
    }
    pub(crate) fn active_handler_tasks(&self) -> std::sync::Arc<super::HandlerTasks> {
        std::sync::Arc::clone(&self.active_handler_tasks)
    }
    /// What `Server.Stop` waits on: it is notified when a connection, handler
    /// task or listener ends.
    #[must_use]
    pub fn drain_signal(&self) -> std::sync::Arc<super::DrainSignal> {
        std::sync::Arc::clone(&self.drain_signal)
    }
    #[cfg(test)]
    pub(crate) fn begin_handler_task(&self) {
        self.active_handler_tasks.begin();
    }
    pub(crate) fn try_begin_handler(&mut self) -> Result<(), &'static str> {
        if self.pending >= self.options.pending_work {
            return Err(crate::catalog::text("server.queue_full"));
        }
        self.pending += 1;
        Ok(())
    }
    pub(crate) fn finish_handler(&mut self) {
        self.pending = self.pending.saturating_sub(1);
        self.drain_signal.notify();
    }
    #[cfg(test)]
    pub(crate) fn finish_handler_task(&self) {
        self.active_handler_tasks.end();
    }
    pub(crate) fn accepts_requests(&self) -> Result<(), &'static str> {
        if !self.started || self.stopping || self.closed {
            return Err(crate::catalog::text("server.not_accepting_requests"));
        }
        Ok(())
    }
    /// Counts one more request, unless the server is full of work.
    fn accept_request(&mut self) -> Result<(), &'static str> {
        self.accepts_requests()?;
        if self.pending >= self.options.pending_work {
            ServerStats::increment(&mut self.stats.rejected);
            return Err(crate::catalog::text("server.queue_full"));
        }
        ServerStats::increment(&mut self.stats.accepted);
        ServerStats::increment(&mut self.stats.active);
        Ok(())
    }
    /// Counts an accepted request whose answer took `duration`.
    pub(super) fn end_request(&mut self, duration: std::time::Duration) {
        self.stats.active = self.stats.active.saturating_sub(1);
        ServerStats::increment(&mut self.stats.completed);
        self.record_duration(duration);
    }
    #[cfg(test)]
    pub(crate) fn begin_request(&mut self) -> Result<(), &'static str> {
        self.accept_request()?;
        self.pending += 1;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn finish_request(&mut self) {
        self.pending = self.pending.saturating_sub(1);
        self.end_request(std::time::Duration::ZERO);
    }
    /// A place for the next connection. A full server takes that of the
    /// connection that waits longest for its client; `None` when there is none,
    /// or when the server takes no more connections.
    pub(super) fn take_seat(&mut self) -> Option<std::sync::Arc<super::seats::Seat>> {
        let is_full = self.active_connections >= self.options.active_connections;
        if is_full && self.is_ready() && self.seats.close_longest_waiting() {
            self.release_connection();
        }
        self.admit_connection().ok()?;
        Some(self.seats.add())
    }
    /// Holds an answer of `bytes` for the client of `seat` until it is sent. Past
    /// the limit, connections with several answers waiting are closed; `None` when
    /// that of `seat` is closed.
    pub(crate) fn hold_answer(
        &mut self,
        seat: &std::sync::Arc<super::seats::Seat>,
        bytes: usize,
    ) -> Option<super::seats::Unsent> {
        let held = seat.hold(bytes)?;
        while self.seats.unsent_bytes() > self.answers_limit && self.seats.close_most_stalled() {
            self.release_connection();
        }
        (!seat.is_closed()).then_some(held)
    }
    /// Gives a place back, unless another connection already has it.
    pub(super) fn leave_seat(&mut self, seat: &std::sync::Arc<super::seats::Seat>) {
        if self.seats.remove(seat) {
            self.release_connection();
        }
    }
    pub fn admit_connection(&mut self) -> Result<(), &'static str> {
        if !self.started || self.stopping || self.closed {
            return Err(crate::catalog::text("server.not_accepting"));
        }
        if self.active_connections >= self.options.active_connections {
            return Err(crate::catalog::text("server.connection_limit"));
        }
        self.active_connections += 1;
        Ok(())
    }
    pub fn release_connection(&mut self) {
        self.active_connections = self.active_connections.saturating_sub(1);
        self.drain_signal.notify();
    }
    /// How a connection learns that `Stop` began or ran out of time.
    pub(crate) fn stop_notice(&self) -> super::StopNotice {
        super::StopNotice::new(self.stop_phase.subscribe())
    }
    #[must_use]
    pub fn active_connections(&self) -> usize {
        self.active_connections
    }
    #[must_use]
    pub fn pending_requests(&self) -> usize {
        self.pending
    }
    #[must_use]
    pub fn stats(&self) -> ServerStats {
        self.stats
    }
    pub(crate) fn record_request_failure(&mut self, timed_out: bool) {
        if timed_out {
            ServerStats::increment(&mut self.stats.timed_out);
        } else {
            ServerStats::increment(&mut self.stats.failed);
        }
    }
    pub fn record_connection_error(&mut self, timed_out: bool) {
        self.record_request_failure(timed_out);
    }
    fn record_duration(&mut self, duration: std::time::Duration) {
        let milliseconds = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        self.stats.duration_total_ms = self.stats.duration_total_ms.saturating_add(milliseconds);
        self.stats.duration_max_ms = self.stats.duration_max_ms.max(milliseconds);
    }
    #[must_use]
    pub fn status(&self) -> ServerStatus {
        if self.failed.is_some() {
            ServerStatus::Failed
        } else if self.closed {
            ServerStatus::Stopped
        } else if self.stopping {
            ServerStatus::Draining
        } else if self.started {
            ServerStatus::Accepting
        } else {
            ServerStatus::Starting
        }
    }
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.status() == ServerStatus::Accepting
    }
    pub(crate) fn mark_failed(&mut self) {
        self.failed = Some(());
        self.started = false;
        self.stopping = true;
    }
    pub(crate) fn options(&self) -> ServerOptions {
        self.options.clone()
    }
    pub(crate) fn cut_connections(&self) {
        self.stop_phase.send_replace(super::StopPhase::Cutting);
    }
    /// Ends a start whose transport failed: `Start` may be called again.
    pub(super) fn undo_start(&mut self) {
        self.started = false;
    }
    pub(super) fn has_listener(&self) -> bool {
        self.listener.is_some()
    }
    pub(crate) fn install_listener(&mut self, listener: std::thread::JoinHandle<()>) {
        self.listener = Some(listener);
    }
    pub(crate) fn begin_stop(&mut self, timeout_ms: i128) -> Result<(), WebFailure> {
        if !(1..=60_000).contains(&timeout_ms) {
            return Err(stop_timeout_outside_bounds());
        }
        if self.closed {
            return Ok(());
        }
        self.stopping = true;
        self.pending = 0;
        // Requests still waiting for their turn answer 503.
        self.serial_gate.close();
        self.stop_phase.send_replace(super::StopPhase::Draining);
        self.started = false;
        Ok(())
    }
    pub(crate) fn finish_stop(&mut self) -> Result<(), StopPending> {
        if self.closed {
            return Ok(());
        }
        if self.active_handler_tasks.running() != 0 {
            return Err(StopPending::Handlers);
        }
        if self.active_connections != 0 {
            return Err(StopPending::Connections);
        }
        Ok(())
    }
    pub(crate) fn take_listener(&mut self) -> Option<std::thread::JoinHandle<()>> {
        self.listener.take()
    }
    pub(crate) fn mark_closed(&mut self) {
        self.closed = true;
    }
    #[cfg(test)]
    pub(crate) fn stop(&mut self, timeout_ms: i128) -> Result<(), WebFailure> {
        self.begin_stop(timeout_ms)?;
        self.finish_stop().map_err(StopPending::failure)
    }
    #[cfg(test)]
    pub(crate) fn close(&mut self, timeout_ms: i128) -> Result<(), WebFailure> {
        self.stop(timeout_ms)?;
        self.closed = true;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn routes(&self) -> &[Route] {
        &self.routes
    }
    #[must_use]
    pub fn is_stopping(&self) -> bool {
        self.stopping
    }
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }
    #[cfg(test)]
    pub(crate) fn dispatch<F>(
        &mut self,
        method: &str,
        path: &str,
        handler: F,
    ) -> Result<(), &'static str>
    where
        F: FnOnce(RouteOutcome<'_>),
    {
        self.dispatch_with_key(method, path, path, handler)
    }
    #[cfg(test)]
    pub(crate) fn dispatch_with_key<F>(
        &mut self,
        method: &str,
        path: &str,
        key: &str,
        handler: F,
    ) -> Result<(), &'static str>
    where
        F: FnOnce(RouteOutcome<'_>),
    {
        self.dispatch_with_key_at(method, path, key, std::time::Instant::now(), handler)
    }
    #[cfg(test)]
    pub(crate) fn dispatch_with_key_at<F>(
        &mut self,
        method: &str,
        path: &str,
        key: &str,
        now: std::time::Instant,
        handler: F,
    ) -> Result<(), &'static str>
    where
        F: FnOnce(RouteOutcome<'_>),
    {
        self.accepts_requests()?;
        if !self.admit(key, now) {
            return Err(crate::catalog::text("server.rate_limited"));
        }
        let started = std::time::Instant::now();
        self.dispatch_admitted(method, path, handler)?;
        self.end_request(started.elapsed());
        Ok(())
    }
    /// Counts a request of `client` against the rate limit; `false` refuses it.
    pub(crate) fn admit_client(&mut self, client: std::net::IpAddr) -> bool {
        self.admit(&client.to_string(), std::time::Instant::now())
    }
    fn admit(&mut self, key: &str, now: std::time::Instant) -> bool {
        let admitted = self.rate_limiter.allow(key, now) == 0;
        if !admitted {
            ServerStats::increment(&mut self.stats.rejected);
            ServerStats::increment(&mut self.stats.rate_limited);
        }
        admitted
    }
    /// Accepts and routes a request the rate limit already admitted; the caller
    /// ends it.
    pub(super) fn dispatch_admitted<F>(
        &mut self,
        method: &str,
        path: &str,
        handler: F,
    ) -> Result<(), &'static str>
    where
        F: FnOnce(RouteOutcome<'_>),
    {
        self.accept_request()?;
        handler(dispatch_route(&self.routes, method, path));
        Ok(())
    }
}

/// What still runs when a server is asked to finish stopping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StopPending {
    Handlers,
    Connections,
}

impl StopPending {
    /// The failure a program sees when the drain deadline passes with this
    /// work still running.
    pub(crate) fn failure(self) -> WebFailure {
        match self {
            Self::Handlers => {
                WebFailure::Timeout(crate::catalog::text("server.drain_timeout").into())
            }
            Self::Connections => WebFailure::WorkerDrainTimeout,
        }
    }
}

/// `Server.Stop` and `Close` take a timeout in `1..60000` ms.
/// The state of a server. A panic of another holder leaves it usable: each change
/// is one field or counter, and a server must still count, answer and stop.
pub(crate) fn locked(
    server: &std::sync::Mutex<ServerState>,
) -> std::sync::MutexGuard<'_, ServerState> {
    server
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn stop_timeout_outside_bounds() -> WebFailure {
    WebFailure::Timeout(crate::catalog::text("server.stop_bounds").into())
}
