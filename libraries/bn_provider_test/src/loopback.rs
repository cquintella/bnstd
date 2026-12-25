// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A loopback port for a server a test starts in another program.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, TcpListener, TcpStream};

/// How many ports are tried before the host is taken to be broken.
const TRIES: usize = 100;

/// A loopback port nobody listens on.
///
/// # Panics
///
/// When this host gives no loopback port.
#[must_use]
pub fn free_port() -> u16 {
    free_port_if_allowed().unwrap_or_else(|| panic!("this host forbids listening on loopback"))
}

/// As [`free_port`]; `None` where the host forbids listening (a sandbox).
///
/// # Panics
///
/// When this host gives no loopback port for another reason.
#[must_use]
pub fn free_port_if_allowed() -> Option<u16> {
    for _ in 0..TRIES {
        let probe = match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) {
            Ok(probe) => probe,
            Err(error) if error.kind() == ErrorKind::PermissionDenied => return None,
            Err(error) => panic!("bind a loopback port: {error}"),
        };
        let port = probe
            .local_addr()
            .unwrap_or_else(|error| panic!("read the port of the probe: {error}"))
            .port();
        drop(probe);
        if !still_listening(port) {
            return Some(port);
        }
    }
    panic!("other programs inherited {TRIES} loopback ports in a row");
}

/// Whether a program inherited the closed probe of `port`. Apple systems mark a
/// socket close-on-exec after they create it, so a program another thread starts
/// between the two keeps the probe listening while it lives. That copy exists
/// before the probe is closed: one try tells. The other systems create the socket
/// already marked, and Windows takes two seconds to refuse a connection.
fn still_listening(port: u16) -> bool {
    cfg!(target_vendor = "apple") && TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
}
