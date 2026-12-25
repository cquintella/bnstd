// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A port a test chose is free even while other threads start programs: a
//! program holds a copy of the socket that found the port until it runs its own
//! code, and on Apple systems it may keep that copy listening.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::panic, reason = "integration test")]

use std::net::{Ipv4Addr, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use bn_provider_test::loopback::free_port;

const PORTS: usize = 400;
const STARTERS: usize = 4;
/// Programs each thread keeps alive, so an inherited socket lasts.
const ALIVE: usize = 12;

#[test]
fn a_chosen_port_has_no_listener_while_other_threads_start_programs() {
    let done = AtomicBool::new(false);
    let answered = std::thread::scope(|scope| {
        for _ in 0..STARTERS {
            scope.spawn(|| {
                let mut alive = std::collections::VecDeque::new();
                while !done.load(Ordering::Acquire) {
                    // `cat` waits for its input, held here.
                    let child = Command::new("cat")
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .spawn()
                        .expect("start cat");
                    alive.push_back(child);
                    if alive.len() > ALIVE {
                        end(alive.pop_front().expect("a program"));
                    }
                }
                alive.into_iter().for_each(end);
            });
        }
        let answered = (0..PORTS)
            .filter(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, free_port())).is_ok())
            .count();
        done.store(true, Ordering::Release);
        answered
    });
    assert_eq!(answered, 0, "of {PORTS} ports, this many had a listener");
}

/// Killed: a later `cat` may have inherited its input, which then never ends.
fn end(mut child: std::process::Child) {
    child.kill().expect("end cat");
    child.wait().expect("wait for cat");
}
