// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Server.Dispatch` answers a request as the network server does (`bnweb.md`,
//! "Server lifecycle"), in the three execution modes: each request goes to a
//! server over the network, and to a second one that passes it to a server with
//! the same routes by `Dispatch`.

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

/// Not UTF-8: a text would change it.
const PICTURE: &[u8] = b"\x89PNG\xff\xfe\x00end";

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    listener.local_addr().expect("local address").port()
}

/// The status line, the headers a client acts on, and the body.
fn answer(port: u16, method: &str, path: &str, cookies: usize) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("bound the wait");
    let cookie = "a=b; ".repeat(cookies);
    let cookie = if cookies == 0 {
        String::new()
    } else {
        format!("Cookie: {cookie}\r\n")
    };
    let request =
        format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n{cookie}Connection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).expect("write");
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).expect("read the reply");
    let end = reply
        .windows(4)
        .position(|part| part == b"\r\n\r\n")
        .expect("a whole head");
    let head = String::from_utf8_lossy(&reply[..end]).to_lowercase();
    let mut told: Vec<&str> = head
        .lines()
        .filter(|line| {
            [
                "http/1.1 ",
                "allow: ",
                "content-length: ",
                "content-type: ",
                "retry-after: ",
            ]
            .iter()
            .any(|kept| line.starts_with(kept))
        })
        .collect();
    told[1..].sort_unstable();
    format!(
        "{} {:?}",
        told.join(", "),
        reply[end + 4..].escape_ascii().to_string()
    )
}

const REQUESTS: [(&str, &str, usize); 9] = [
    ("GET", "/item", 0),
    ("OPTIONS", "/item", 0),
    ("DELETE", "/item", 0),
    ("GET", "/none", 0),
    ("GET", "/files/picture.png", 0),
    ("HEAD", "/files/picture.png", 0),
    ("DELETE", "/files/picture.png", 0),
    ("GET", "/files/none", 0),
    ("GET", "/item", 1001),
];

/// Asks both servers for the same and tells the first difference.
fn compare(plain: u16, through: u16) -> String {
    for (method, path, cookies) in REQUESTS {
        let network = answer(plain, method, path, cookies);
        let dispatched = answer(through, method, path, cookies);
        if network != dispatched {
            return format!("{method} {path}: network {network}; dispatch {dispatched}");
        }
    }
    let picture = answer(plain, "GET", "/files/picture.png", 0);
    let whole = PICTURE.escape_ascii().to_string();
    if !picture.contains(&format!("{whole:?}")) {
        return picture;
    }
    "the same".to_owned()
}

/// Answers a request of the program with what `compare` tells.
fn comparer(plain: u16, through: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accept");
            let mut head = [0_u8; 1024];
            let _ = stream.read(&mut head).expect("read the request");
            let told = compare(plain, through);
            let length = told.len();
            let reply = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{told}"
            );
            stream.write_all(reply.as_bytes()).expect("answer");
        }
    });
    port
}

#[test]
fn a_dispatched_request_is_answered_as_one_from_the_network() {
    let (plain, through) = (free_port(), free_port());
    let asker = comparer(plain, through);
    let label = "web-dispatch-parity";
    let dir = ScratchDir::new(label);
    let files = dir.join("files");
    fs::create_dir_all(&files).expect("create the directory");
    fs::write(files.join("picture.png"), PICTURE).expect("write the picture");
    let files = files.display().to_string().replace('\\', "/");
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Item(request AS Web.Request, response AS Web.Response) AS VOID
    IF response.Write("item") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Limits(burst AS INTEGER) AS Web.ServerOptions
    RETURN NEW Web.ServerOptions(128, 128, 64, 4, 65536, 64, 2048, 1048576, 5000, 5000, 5000, 5000, 60000, 1000, burst, 1, 1024, FALSE)
END FUNCTION

FUNCTION Prepare(server AS Web.Server, port AS UINT16, burst AS INTEGER) AS BOOLEAN
    IF server.UseSessions(4, 60000) IS Error OR server.Route("GET", "/item", Item) IS Error OR server.Route("POST", "/item", Item) IS Error THEN
        RETURN FALSE
    END IF
    IF server.Route("POST", "/files/picture.png", Item) IS Error OR server.Static("/files", "{files}") IS Error THEN
        RETURN FALSE
    END IF
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN FALSE
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, port)
    IF place IS Error THEN
        RETURN FALSE
    END IF
    RETURN NOT (server.StartWithOptions(place, Limits(burst)) IS Error)
END FUNCTION

FUNCTION Pass(request AS Web.Request, response AS Web.Response) AS VOID
    LET inner AS Web.Server = NEW Web.Server()
    IF NOT Prepare(inner, 0, 100) OR inner.Dispatch(request, response) IS Error THEN
        PRINT "not dispatched"
    END IF
    inner.Stop(1000)
END FUNCTION

FUNCTION Start() AS VOID
    LET plain AS Web.Server = NEW Web.Server()
    LET through AS Web.Server = NEW Web.Server()
    LET limited AS Web.Server = NEW Web.Server()
{routes}    PRINT Prepare(plain, {plain}, 100), Prepare(limited, 0, 2)
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {through})
    IF place IS Error THEN
        RETURN
    END IF
    PRINT through.Start(place) IS Error
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{asker}/", 10000)
    IF reply IS Error THEN
        PRINT reply.Message
        RETURN
    END IF
    LET told AS STRING OR Error = reply.BodyText(10000)
    IF told IS Error THEN
        PRINT told.Message
        RETURN
    END IF
    PRINT told
    LET one AS Web.Response = NEW Web.Response()
    LET two AS Web.Response = NEW Web.Response()
    LET three AS Web.Response = NEW Web.Response()
    PRINT limited.Dispatch(NEW Web.Request(), one) IS Error, one.Status()
    PRINT limited.Dispatch(NEW Web.Request(), two) IS Error, two.Status()
    PRINT limited.Dispatch(NEW Web.Request(), three) IS Error, three.Status(), three.Header("Retry-After")
    PRINT plain.Stop(5000) IS Error, through.Stop(5000) IS Error, limited.Stop(5000) IS Error
END FUNCTION
"#,
        routes = ["/item", "/none", "/files/picture.png", "/files/none"]
            .iter()
            .flat_map(|path| ["GET", "OPTIONS", "DELETE", "HEAD"]
                .map(|method| format!("    through.Route(\"{method}\", \"{path}\", Pass)\n")))
            .collect::<String>(),
    );
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "TRUE TRUE\nFALSE\nthe same\nFALSE 404\nFALSE 404\nFALSE 429 1\nFALSE FALSE FALSE\n",
    );
}
