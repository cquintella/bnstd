// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The threads all live queues of the program share. Without a bound, a
//! program that creates queues takes every thread of the machine.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::DispatchFailure;

static IN_USE: AtomicUsize = AtomicUsize::new(0);

/// The right to one worker thread, given back when dropped.
#[derive(Debug)]
pub(crate) struct ThreadPermit(());

impl ThreadPermit {
    /// `count` permits, or none.
    pub(crate) fn reserve(count: usize) -> Result<Vec<Self>, DispatchFailure> {
        let max = bn_limits::dispatch_limits().queue_threads_max;
        IN_USE
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(count).filter(|total| *total <= max)
            })
            .map_err(|_| DispatchFailure::ThreadLimit { max })?;
        Ok((0..count).map(|_| Self(())).collect())
    }
}

impl Drop for ThreadPermit {
    fn drop(&mut self) {
        IN_USE.fetch_sub(1, Ordering::AcqRel);
    }
}
