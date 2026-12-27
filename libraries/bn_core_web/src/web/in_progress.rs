// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The time a server works on one request, for its counters.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::{RouteOutcome, ServerState, locked};

/// A request the server accepted, until its answer is made. It locks the server
/// when it ends, so it never ends under that lock.
#[derive(Debug)]
pub struct InProgress {
    server: Arc<Mutex<ServerState>>,
    accepted_at: Instant,
}

impl InProgress {
    /// Accepts a request the rate limit admitted, and tells `outcome` its route.
    pub fn begin(
        server: &Arc<Mutex<ServerState>>,
        method: &str,
        path: &str,
        outcome: impl FnOnce(RouteOutcome<'_>),
    ) -> Option<Self> {
        let accepted_at = Instant::now();
        let mut state = locked(server);
        if state.dispatch_admitted(method, path, outcome).is_err() {
            state.record_request_failure(false);
            return None;
        }
        drop(state);
        Some(Self {
            server: Arc::clone(server),
            accepted_at,
        })
    }
}

impl Drop for InProgress {
    fn drop(&mut self) {
        locked(&self.server).end_request(self.accepted_at.elapsed());
    }
}
