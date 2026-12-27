// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A loopback port for a server a test starts in another program.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};

/// Where a port is chosen: below the ports the system assigns to a connection or
/// to a listener that asks for any, which begin at 32768 on Linux and at 49152 on
/// macOS and Windows. A port from there may go to another program between the
/// test that chose it and the server that opens it.
const PORTS: Range<u32> = 20_000..32_000;

/// Separates the ports of test programs that run at the same time.
const PROCESS_STEP: u32 = 211;

/// How many ports are tried before the host is taken to be broken.
const TRIES: usize = 100;

/// The ports this process took.
static TAKEN: AtomicU32 = AtomicU32::new(0);

/// A loopback port nobody listens on, another one at each call.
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
    match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::PermissionDenied => return None,
        Err(error) => panic!("bind a loopback port: {error}"),
    }
    for _ in 0..TRIES {
        let port = next_port();
        // Another program may listen there, or the system may keep it.
        let Ok(probe) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) else {
            continue;
        };
        drop(probe);
        if !still_listening(port) {
            return Some(port);
        }
    }
    panic!("{TRIES} loopback ports in a row are in use");
}

/// The next port of this process: no two calls give the same one before the
/// range ends.
fn next_port() -> u16 {
    let first = std::process::id().wrapping_mul(PROCESS_STEP);
    let at = first.wrapping_add(TAKEN.fetch_add(1, Ordering::Relaxed)) % (PORTS.end - PORTS.start);
    u16::try_from(PORTS.start + at).unwrap_or_else(|_| unreachable!("the range holds ports only"))
}

/// Whether a program inherited the closed probe of `port`. A program another
/// thread starts holds a copy of every socket until it runs its own code; on
/// Apple systems, which mark a socket close-on-exec after they create it, it may
/// keep the copy while it lives. The copy exists before the probe is closed: one
/// try tells. Windows inherits no such copy, and takes two seconds to refuse a
/// connection.
fn still_listening(port: u16) -> bool {
    cfg!(unix) && TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
}
