// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A cache that loads each key at most once at a time and keeps what it
//! loaded for the life of the process (`bnffi.md`, section 2: a library is
//! loaded once per process and never unloaded).

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

enum Slot<V> {
    /// A thread is loading the value outside the lock.
    Loading,
    Loaded(Arc<V>),
}

pub(crate) struct LoadOnce<K, V> {
    slots: Mutex<HashMap<K, Slot<V>>>,
    settled: Condvar,
}

impl<K, V> Default for LoadOnce<K, V> {
    fn default() -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
            settled: Condvar::new(),
        }
    }
}

impl<K: Clone + Eq + Hash, V> LoadOnce<K, V> {
    /// The value of `key`, loaded with `load` when no thread has loaded it.
    /// Threads that ask for a key being loaded wait for that load; another
    /// key never waits. A failed load leaves no entry, so a later call tries
    /// again.
    ///
    /// # Errors
    ///
    /// The error of `load`, to the caller that ran it.
    pub(crate) fn get_or_load<E>(
        &self,
        key: &K,
        load: impl FnOnce() -> Result<V, E>,
    ) -> Result<Arc<V>, E> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            match slots.get(key) {
                Some(Slot::Loaded(value)) => return Ok(Arc::clone(value)),
                Some(Slot::Loading) => {
                    slots = self
                        .settled
                        .wait(slots)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                None => break,
            }
        }
        slots.insert(key.clone(), Slot::Loading);
        drop(slots);

        let mut claim = Claim {
            cache: self,
            key,
            loaded: None,
        };
        let value = Arc::new(load()?);
        claim.loaded = Some(Arc::clone(&value));
        Ok(value)
    }
}

/// The right to load one key; dropping it settles the slot, also when the
/// load failed or panicked, so no waiter is left behind.
struct Claim<'a, K: Clone + Eq + Hash, V> {
    cache: &'a LoadOnce<K, V>,
    key: &'a K,
    loaded: Option<Arc<V>>,
}

impl<K: Clone + Eq + Hash, V> Drop for Claim<'_, K, V> {
    fn drop(&mut self) {
        let mut slots = self
            .cache
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match self.loaded.take() {
            Some(value) => slots.insert(self.key.clone(), Slot::Loaded(value)),
            None => slots.remove(self.key),
        };
        drop(slots);
        self.cache.settled.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    use super::LoadOnce;

    const THREADS: usize = 8;

    #[test]
    fn concurrent_misses_of_one_key_load_it_once() {
        let cache = LoadOnce::<&str, usize>::default();
        let loads = AtomicUsize::new(0);
        let start = Barrier::new(THREADS);
        let values: Vec<Arc<usize>> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        cache
                            .get_or_load(&"m", || {
                                let load = loads.fetch_add(1, Ordering::SeqCst);
                                std::thread::yield_now();
                                Ok::<_, ()>(load)
                            })
                            .expect("the load succeeds")
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().expect("the thread ends"))
                .collect()
        });
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert!(values.iter().all(|value| Arc::ptr_eq(value, &values[0])));
    }

    #[test]
    fn a_failed_or_panicking_load_is_tried_again() {
        let cache = LoadOnce::<&str, usize>::default();
        assert_eq!(cache.get_or_load(&"m", || Err("absent")), Err("absent"));
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cache.get_or_load(&"m", || -> Result<usize, ()> { panic!("load") })
        }));
        assert!(panicked.is_err());
        assert_eq!(cache.get_or_load(&"m", || Ok::<_, ()>(7)), Ok(Arc::new(7)));
    }
}
