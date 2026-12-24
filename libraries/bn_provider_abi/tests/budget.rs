// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Each limit of a budget at its bound and one past it.

use bn_provider_abi::budget::{Budget, Exceeded, Limits, SharedBytes};

const LIMITS: Limits = Limits {
    bytes: 10,
    items: 2,
    depth: 2,
};

#[test]
fn a_budget_admits_its_bound_and_refuses_one_more() {
    let mut budget = Budget::new(LIMITS);
    assert_eq!(budget.take_bytes(4), Ok(()));
    assert_eq!(budget.take_bytes(6), Ok(()));
    assert_eq!(budget.take_bytes(1), Err(Exceeded::Bytes(10)));
    assert_eq!(budget.take_bytes(usize::MAX), Err(Exceeded::Bytes(10)));
    assert_eq!(budget.take_item(), Ok(()));
    assert_eq!(budget.take_item(), Ok(()));
    assert_eq!(budget.take_item(), Err(Exceeded::Items(2)));
}

#[test]
fn depth_counts_the_open_levels_only() {
    let mut budget = Budget::new(LIMITS);
    for _ in 0..5 {
        assert_eq!(budget.enter(), Ok(()));
        assert_eq!(budget.enter(), Ok(()));
        assert_eq!(budget.enter(), Err(Exceeded::Depth(2)));
        budget.leave(2);
    }
}

#[test]
fn a_share_is_given_back_and_a_refusal_holds_nothing() {
    let whole = SharedBytes::new(10);
    let (mut first, mut second) = (whole.share(), whole.share());
    assert_eq!(first.grow(7), Ok(()));
    assert_eq!(second.grow(4), Err(Exceeded::Bytes(10)));
    assert_eq!(second.grow(3), Ok(()));
    assert_eq!(second.grow(1), Err(Exceeded::Bytes(10)));
    drop(first);
    assert_eq!(second.grow(7), Ok(()));
}

#[test]
fn threads_never_hold_more_than_the_limit() {
    let whole = SharedBytes::new(1_000);
    let held: usize = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let mut share = whole.share();
                scope.spawn(move || {
                    let taken = (0..500).filter(|_| share.grow(1).is_ok()).count();
                    (taken, share)
                })
            })
            .collect();
        let shares: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        shares.iter().map(|(taken, _)| taken).sum()
    });
    assert_eq!(held, 1_000);
    assert_eq!(whole.share().grow(1_000), Ok(()));
}
