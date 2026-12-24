// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Connections a server cannot serve, or that ask for nothing, do not keep it
//! from the others (`bnweb.md`, "Server lifecycle"), in the three execution
//! modes.

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against loopback servers"
)]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// Bounds the wait for a server that says nothing.
const PATIENCE: Duration = Duration::from_secs(20);

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    listener.local_addr().expect("local address").port()
}

fn connect(port: u16) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(PATIENCE))
        .expect("bound the wait");
    stream
}

/// Answers every request of the program with what `attack` tells about the
/// server at `port`.
fn answer_with(attack: fn(u16) -> String, port: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let asker = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accept");
            let mut head = [0_u8; 1024];
            let _ = stream.read(&mut head).expect("read the request");
            let told = attack(port);
            let reply = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{told}",
                told.len()
            );
            stream.write_all(reply.as_bytes()).expect("answer");
        }
    });
    asker
}

/// Runs `body`, the end of `Start`, with a running `server` at `place`.
fn assert_served(label: &str, attack: fn(u16) -> String, body: &str, expected: &str) {
    let port = free_port();
    let asker = answer_with(attack, port);
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Take(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error OR resp.Write("served") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Ask(port AS INTEGER) AS STRING
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:" + STR(port) + "/", 1000)
    IF reply IS Error THEN
        RETURN reply.Message
    END IF
    LET text AS STRING OR Error = reply.BodyText(1000)
    IF text IS Error THEN
        RETURN text.Message
    END IF
    RETURN text
END FUNCTION

FUNCTION Fill(place AS Net.Endpoint, count AS INTEGER) AS VOID
    IF count = 0 THEN
        PRINT Ask({asker})
        RETURN
    END IF
    LET held AS Net.UDPSocket OR Error = Net.UDPBind(place)
    IF held IS Error THEN
        PRINT held.Message
        RETURN
    END IF
    Fill(place, count - 1)
    held.Close()
END FUNCTION

FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
    PRINT server.Route("GET", "/", Take) IS Error
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {port})
    LET other AS Net.Endpoint OR Error = Net.Endpoint.Create(address, 0)
    IF place IS Error OR other IS Error THEN
        RETURN
    END IF
    PRINT server.Start(place) IS Error
{body}    PRINT Ask({port}), server.Status()
    PRINT server.Stop(5000) IS Error
END FUNCTION
"#
    );
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        &format!("FALSE\nFALSE\n{expected}\nserved Accepting\nFALSE\n"),
    );
}

/// Connects while no socket is left: the server ends the connection.
fn without_a_place(port: u16) -> String {
    match connect(port).read(&mut [0_u8; 1]) {
        Ok(0) => "ended".to_owned(),
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => "ended".to_owned(),
        other => format!("{other:?}"),
    }
}

/// The listener, the program's client and 254 sockets take the 256 places.
#[test]
fn a_server_goes_on_after_a_connection_no_socket_was_left_for() {
    assert_served(
        "web-connections-quota",
        without_a_place,
        "    Fill(other, 254)\n",
        "ended",
    );
}
