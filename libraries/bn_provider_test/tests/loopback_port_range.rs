// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A port a test chose stays its own until the server of the test opens it: the
//! system gives it to no other program, and no other test of the process gets it.

#![allow(clippy::expect_used, clippy::panic, reason = "integration test")]

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, TcpListener};

use bn_provider_test::loopback::free_port;

const PORTS: usize = 200;
/// Listeners that take the port the system gives them.
const OTHERS: usize = 100;
/// Where the systems of the test hosts begin to assign ports: Linux at 32768,
/// macOS and Windows at 49152.
const FIRST_ASSIGNED: u16 = 32_768;

#[test]
fn the_system_gives_a_chosen_port_to_nobody_else() {
    let chosen: Vec<u16> = (0..PORTS).map(|_| free_port()).collect();
    let others: Vec<TcpListener> = (0..OTHERS)
        .map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port of the system"))
        .collect();
    let assigned: BTreeSet<u16> = others
        .iter()
        .map(|other| other.local_addr().expect("its address").port())
        .collect();
    assert!(
        assigned.iter().all(|port| *port >= FIRST_ASSIGNED),
        "this host assigns ports below {FIRST_ASSIGNED}: {assigned:?}"
    );
    let within: Vec<_> = chosen
        .iter()
        .filter(|port| **port >= FIRST_ASSIGNED)
        .collect();
    assert_eq!(
        within,
        Vec::<&u16>::new(),
        "chosen where the system assigns"
    );
    for port in &chosen {
        TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).expect("open a chosen port");
    }
}

#[test]
fn two_calls_never_choose_the_same_port() {
    let chosen: Vec<u16> = std::thread::scope(|scope| {
        let callers: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| (0..PORTS).map(|_| free_port()).collect::<Vec<_>>()))
            .collect();
        callers
            .into_iter()
            .flat_map(|caller| caller.join().expect("a caller"))
            .collect()
    });
    let different: BTreeSet<_> = chosen.iter().collect();
    assert_eq!(different.len(), chosen.len());
}
