// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Resource limits for `BNWeb`, parsed once from the embedded
//! `config/0.4-bnweb-limits.toml` registry.

use std::sync::OnceLock;

const LIMITS_REGISTRY: &str = include_str!("../config/0.4-bnweb-limits.toml");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WebLimits {
    pub active_connections: usize,
    pub active_connections_max: usize,
    pub backlog: usize,
    pub backlog_max: usize,
    pub pending_work: usize,
    pub pending_work_max: usize,
    pub worker_count: usize,
    pub worker_count_max: usize,
    pub socket_handles_max: usize,
    pub max_header_bytes: usize,
    pub max_header_fields: usize,
    pub max_target_bytes: usize,
    pub max_body_bytes: usize,
    pub max_response_body_bytes: usize,
    /// Bytes of request bodies one server holds at a time.
    pub bodies_in_flight_bytes: usize,
    /// Bytes of answer bodies one server holds until its clients take them.
    pub answers_in_flight_bytes: usize,
    /// Fields, parameters, cookies or entries of one input.
    pub input_items: usize,
    /// Levels of nested elements in one document.
    pub input_nesting: usize,
    /// Cookies a jar keeps for one domain.
    pub cookies_per_domain: usize,
    /// Cookies a jar keeps.
    pub cookies_per_jar: usize,
    /// The longest a cookie lasts.
    pub cookie_age_seconds: u64,
    pub tls_handshake_ms: u64,
    pub tls_handshake_max_ms: u64,
    pub header_read_ms: u64,
    pub header_read_max_ms: u64,
    pub body_read_ms: u64,
    pub body_read_max_ms: u64,
    pub idle_keep_alive_ms: u64,
    pub idle_keep_alive_max_ms: u64,
    pub connection_total_ms: u64,
    pub connection_total_max_ms: u64,
    pub stop_drain_ms: u64,
    pub stop_drain_max_ms: u64,
    pub resolved_addresses_max: usize,
    pub datagram_max_bytes: usize,
    pub redirects: usize,
    pub redirects_max: usize,
    pub egress_list_max: usize,
    pub trusted_proxy: bool,
    pub rate_limit_key_capacity: usize,
    pub rate_limit_key_capacity_max: usize,
    pub rate_limit_burst: usize,
    pub rate_limit_burst_max: usize,
    pub rate_limit_refill_per_second: usize,
    pub rate_limit_refill_per_second_max: usize,
    pub request_id_bytes: usize,
    pub session_id_min_bytes: usize,
}

/// The BNWeb limits, parsed once from the registry built into the library.
///
/// # Panics
///
/// Only when the built-in registry is malformed, a defect of the build that
/// every BNWeb test catches (each server and client call reads it); no
/// program input reaches it.
pub fn web_limits() -> &'static WebLimits {
    static LIMITS: OnceLock<WebLimits> = OnceLock::new();
    LIMITS.get_or_init(|| parse_registry(LIMITS_REGISTRY).expect("invalid embedded BNWeb limits"))
}

fn parse_registry(text: &str) -> Option<WebLimits> {
    let mut section = String::new();
    let mut pairs = std::collections::BTreeMap::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let (key, value) = line.split_once('=')?;
        pairs.insert(
            format!("{section}.{}", key.trim()),
            value.trim().to_string(),
        );
    }

    let get_usize = |sec: &str, key: &str| -> Option<usize> {
        let full = format!("{sec}.{key}");
        pairs.get(&full)?.parse::<usize>().ok()
    };
    let get_u64 = |sec: &str, key: &str| -> Option<u64> {
        let full = format!("{sec}.{key}");
        pairs.get(&full)?.parse::<u64>().ok()
    };

    // A limit a host may lower and never raise.
    let lowered = |sec: &str, key: &str| -> Option<usize> {
        let value = get_usize(sec, &format!("{key}_default"))?;
        (value <= get_usize(sec, &format!("{key}_max"))?).then_some(value)
    };

    let limits = WebLimits {
        active_connections: get_usize("connections", "active_default")?,
        active_connections_max: get_usize("connections", "active_max")?,
        backlog: get_usize("connections", "backlog_default")?,
        backlog_max: get_usize("connections", "backlog_max")?,
        pending_work: get_usize("connections", "pending_work_default")?,
        pending_work_max: get_usize("connections", "pending_work_max")?,
        worker_count: get_usize("connections", "worker_count_default")?,
        worker_count_max: get_usize("connections", "worker_count_max")?,
        socket_handles_max: get_usize("connections", "socket_handles_max")?,
        max_header_bytes: get_usize("http", "max_header_bytes_default")?,
        max_header_fields: get_usize("http", "max_header_fields_default")?,
        max_target_bytes: get_usize("http", "max_target_bytes_default")?,
        max_body_bytes: get_usize("http", "max_body_bytes_default")?,
        max_response_body_bytes: get_usize("http", "max_response_body_bytes_default")?,
        bodies_in_flight_bytes: lowered("http", "bodies_in_flight_bytes")?,
        answers_in_flight_bytes: lowered("http", "answers_in_flight_bytes")?,
        input_items: lowered("input", "items")?,
        input_nesting: lowered("input", "nesting")?,
        cookies_per_domain: lowered("cookies", "per_domain")?,
        cookies_per_jar: lowered("cookies", "per_jar")?,
        cookie_age_seconds: get_u64("cookies", "age_seconds_max")?,
        tls_handshake_ms: get_u64("timeouts_ms", "tls_handshake_default")?,
        tls_handshake_max_ms: get_u64("timeouts_ms", "tls_handshake_max")?,
        header_read_ms: get_u64("timeouts_ms", "header_read_default")?,
        header_read_max_ms: get_u64("timeouts_ms", "header_read_max")?,
        body_read_ms: get_u64("timeouts_ms", "body_read_default")?,
        body_read_max_ms: get_u64("timeouts_ms", "body_read_max")?,
        idle_keep_alive_ms: get_u64("timeouts_ms", "idle_keep_alive_default")?,
        idle_keep_alive_max_ms: get_u64("timeouts_ms", "idle_keep_alive_max")?,
        connection_total_ms: get_u64("timeouts_ms", "connection_total_default")?,
        connection_total_max_ms: get_u64("timeouts_ms", "connection_total_max")?,
        stop_drain_ms: get_u64("timeouts_ms", "stop_drain_default")?,
        stop_drain_max_ms: get_u64("timeouts_ms", "stop_drain_max")?,
        resolved_addresses_max: get_usize("client", "resolved_addresses_max")?,
        datagram_max_bytes: get_usize("client", "datagram_max_bytes")?,
        redirects: get_usize("client", "redirects_default")?,
        redirects_max: get_usize("client", "redirects_max")?,
        egress_list_max: get_usize("client", "egress_list_max")?,
        trusted_proxy: get_usize("client", "trusted_proxy_default")? != 0,
        rate_limit_key_capacity: get_usize("rate_limit", "key_capacity_default")?,
        rate_limit_key_capacity_max: get_usize("rate_limit", "key_capacity_max")?,
        rate_limit_burst: get_usize("rate_limit", "burst_default")?,
        rate_limit_burst_max: get_usize("rate_limit", "burst_max")?,
        rate_limit_refill_per_second: get_usize("rate_limit", "refill_per_second_default")?,
        rate_limit_refill_per_second_max: get_usize("rate_limit", "refill_per_second_max")?,
        request_id_bytes: get_usize("identity", "request_id_bytes")?,
        session_id_min_bytes: get_usize("identity", "session_id_min_bytes")?,
    };

    if limits.active_connections > limits.active_connections_max
        || limits.backlog > limits.backlog_max
        || limits.pending_work > limits.pending_work_max
        || limits.worker_count > limits.worker_count_max
        || limits.socket_handles_max == 0
        || limits.datagram_max_bytes == 0
        || limits.max_body_bytes > limits.max_response_body_bytes
        || limits.redirects > limits.redirects_max
    {
        return None;
    }

    Some(limits)
}
