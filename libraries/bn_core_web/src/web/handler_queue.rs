// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The port to the queue of the program that runs handlers (`Server.UseQueue`).

/// The queue is full or closed and did not take the job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueRefused;

/// A queue of tasks of the program.
pub trait HandlerQueue: std::fmt::Debug + Send + Sync {
    /// Runs `job` as the task `name`, or drops it unrun when the queue ends.
    ///
    /// # Errors
    ///
    /// [`QueueRefused`] when the queue does not take the job.
    fn submit(&self, name: &str, job: Box<dyn FnOnce() + Send>) -> Result<(), QueueRefused>;
}
