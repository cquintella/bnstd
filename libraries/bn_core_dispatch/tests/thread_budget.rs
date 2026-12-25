// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The thread budget is one for the process, so its test has its own.

#![allow(clippy::expect_used, reason = "integration test")]

use std::sync::{Arc, Barrier};

use bn_core_dispatch::{DispatchFailure, Queue};

const MAX: usize = 256;

#[test]
fn live_queues_share_256_threads_and_give_them_back() {
    let full = || {
        (0..4)
            .map(|_| Queue::new(64))
            .collect::<Result<Vec<_>, _>>()
    };
    for _ in 0..50 {
        let queues = full().expect("256 threads");
        assert_eq!(
            Queue::new(1).err(),
            Some(DispatchFailure::ThreadLimit { max: MAX })
        );
        // `close` gives its threads back before it returns, and so does a drop.
        queues[0].close(10_000).expect("close");
        let again = Queue::new(64).expect("the closed queue's threads");
        assert!(Queue::new(1).is_err());
        drop((queues, again));
    }
    let creators = Arc::new(Barrier::new(16));
    let made: usize = (0..16)
        .map(|_| {
            let creators = Arc::clone(&creators);
            std::thread::spawn(move || {
                creators.wait();
                let queues: Vec<_> = (0..8).filter_map(|_| Queue::new(7).ok()).collect();
                creators.wait();
                queues.len()
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|creator| creator.join().expect("creator"))
        .sum();
    assert_eq!(made, MAX / 7);
}
