// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A value built once per process by work that nothing can interrupt, such as
//! the read of the platform's trust store. The work runs on its own thread, so
//! a request that needs the value waits no longer than its own deadline; the
//! work goes on, and a later request finds the value ready.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Why [`BoundedLoad::get`] gave no value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum LoadFailure {
    /// The wait ended first. The load goes on.
    TimedOut,
    /// The load failed. The next request starts another.
    Failed(String),
}

struct State<T> {
    value: Option<Arc<T>>,
    running: bool,
    /// The number of loads that ended: a waiter tells its own load by it.
    ended: u64,
    failure: String,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    ended: Condvar,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn finish(&self, outcome: Result<T, String>) {
        let mut state = self.lock();
        match outcome {
            Ok(value) => state.value = Some(Arc::new(value)),
            Err(failure) => state.failure = failure,
        }
        state.running = false;
        state.ended += 1;
        drop(state);
        self.ended.notify_all();
    }
}

pub(crate) struct BoundedLoad<T>(Arc<Shared<T>>);

impl<T: Send + Sync + 'static> BoundedLoad<T> {
    pub(crate) fn new() -> Self {
        Self(Arc::new(Shared {
            state: Mutex::new(State {
                value: None,
                running: false,
                ended: 0,
                failure: String::new(),
            }),
            ended: Condvar::new(),
        }))
    }

    /// The value, waiting at most `wait` for it. The first caller starts
    /// `load`; the callers that come while it runs wait for the same one.
    pub(crate) fn get(
        &self,
        wait: Duration,
        load: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<Arc<T>, LoadFailure> {
        let mut state = self.0.lock();
        if let Some(value) = &state.value {
            return Ok(Arc::clone(value));
        }
        if !state.running {
            let shared = Arc::clone(&self.0);
            std::thread::Builder::new()
                .spawn(move || {
                    // A panic must not leave every later request waiting.
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(load))
                        .unwrap_or_else(|_| {
                            Err(crate::catalog::text("tls.load_panicked.cause").into())
                        });
                    shared.finish(outcome);
                })
                .map_err(|error| LoadFailure::Failed(error.to_string()))?;
            state.running = true;
        }
        let mine = state.ended;
        let (state, _) = self
            .0
            .ended
            .wait_timeout_while(state, wait, |state| state.ended == mine)
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(value) = &state.value {
            Ok(Arc::clone(value))
        } else if state.ended == mine {
            Err(LoadFailure::TimedOut)
        } else {
            Err(LoadFailure::Failed(state.failure.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BoundedLoad, LoadFailure};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// Longer than any step of these tests takes.
    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn a_wait_ends_before_the_load_and_a_later_request_uses_its_value() {
        let value = BoundedLoad::<u32>::new();
        let (release, held) = mpsc::channel::<()>();
        let started = Instant::now();
        let first = value.get(Duration::from_millis(50), move || {
            held.recv().map_err(|error| error.to_string())?;
            Ok(7)
        });
        assert_eq!(first, Err(LoadFailure::TimedOut));
        assert!(
            started.elapsed() < LONG,
            "the load is held, the wait is not"
        );
        // The same load is still the one that runs: a second never starts.
        let second = value.get(Duration::from_millis(50), || Ok(8));
        assert_eq!(second, Err(LoadFailure::TimedOut));
        release.send(()).expect("the load waits");
        assert_eq!(value.get(LONG, || Ok(9)).as_deref(), Ok(&7));
        // Ready: no wait is needed.
        assert_eq!(value.get(Duration::ZERO, || Ok(9)).as_deref(), Ok(&7));
    }

    #[test]
    fn a_failure_is_not_kept_and_a_panic_is_a_failure() {
        let value = BoundedLoad::<u32>::new();
        assert_eq!(
            value.get(LONG, || Err("no store".into())),
            Err(LoadFailure::Failed("no store".into()))
        );
        assert!(matches!(
            value.get(LONG, || panic!("a load that breaks")),
            Err(LoadFailure::Failed(_))
        ));
        assert_eq!(value.get(LONG, || Ok(3)).as_deref(), Ok(&3));
    }
}
