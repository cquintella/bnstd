// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Which cookies a client keeps from a reply, and where they go back
//! (`bnweb.md`, "Cookies a client receives").

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against a loopback server"
)]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use bn_core_web::web_state::CookieJar;
use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// What `host` gets back after it answered `/shop/cart` with `header`.
fn sent_after(header: &str, from: &str, to: &str, path: &str) -> Option<String> {
    let mut jar = CookieJar::new();
    jar.ingest_set_cookie(header, from, "/shop/cart?step=1", true);
    jar.header_for(to, path, true)
}

#[test]
fn a_host_sets_cookies_for_itself_and_its_parents_only() {
    let shop = "a.shop.example";
    for (domain, to, is_sent) in [
        ("", shop, true),
        ("", "b.a.shop.example", false),
        ("; Domain=a.shop.example", shop, true),
        ("; Domain=a.shop.example", "b.a.shop.example", true),
        ("; Domain=shop.example", shop, true),
        ("; Domain=.SHOP.example", "b.shop.example", true),
        ("; Domain=shop.example", "evilshop.example", false),
        ("; Domain=bank.example", shop, false),
        ("; Domain=bank.example", "bank.example", false),
        ("; Domain=b.a.shop.example", "b.a.shop.example", false),
        ("; Domain=op.example", "op.example", false),
        ("; Domain=example", "example", false),
        ("; Domain=example", "bank.example", false),
        ("; Domain=example", shop, false),
    ] {
        let sent = sent_after(&format!("a=b{domain}; Path=/"), shop, to, "/");
        assert_eq!(sent.is_some(), is_sent, "{domain:?} to {to}");
    }
}

#[test]
fn an_address_has_no_parent_domain() {
    for (from, domain, to) in [
        ("127.0.0.1", "bank.example", "bank.example"),
        ("127.0.0.1", "0.0.1", "9.0.0.1"),
        ("127.0.0.1", "127.0.0.1", "9.127.0.0.1"),
        ("localhost", "localhost", "a.localhost"),
        ("127.0.0.1", "0.0.1", "127.0.0.1"),
        ("[::1]", "example", "example"),
    ] {
        let header = format!("a=b; Domain={domain}; Path=/");
        assert_eq!(
            sent_after(&header, from, to, "/"),
            None,
            "{domain} by {from}"
        );
    }
    let own = sent_after(
        "a=b; Domain=127.0.0.1; Path=/",
        "127.0.0.1",
        "127.0.0.1",
        "/",
    );
    assert_eq!(own.as_deref(), Some("a=b"));
}

#[test]
fn a_cookie_covers_the_directory_it_was_set_in() {
    let host = "shop.example";
    for (attribute, path, is_sent) in [
        ("", "/shop/pay", true),
        ("", "/shop", true),
        ("", "/", false),
        ("", "/shopping", false),
        ("; Path=relative", "/shop/pay", true),
        ("; Path=/a/", "/a/b", true),
        ("; Path=/a", "/ab", false),
        ("; Path=/a", "/a?x=1", true),
    ] {
        let sent = sent_after(&format!("a=b{attribute}"), host, host, path);
        assert_eq!(sent.is_some(), is_sent, "{attribute:?} at {path}");
    }
}

#[test]
fn any_max_age_is_read_without_a_panic() {
    let host = "shop.example";
    for (age, is_kept) in [
        ("9223372036854775807", true),
        ("18446744073709551616", true),
        ("99999999999999999999999999999999", true),
        ("60", true),
        ("soon", true),
        ("0", false),
        ("-1", false),
        ("-99999999999999999999999999999999", false),
    ] {
        let sent = sent_after(&format!("a=b; Max-Age={age}; Path=/"), host, host, "/");
        assert_eq!(sent.is_some(), is_kept, "Max-Age={age}");
    }
}

/// Sets `count` cookies named by their place, each from its own `host`.
fn filled(count: usize, host: impl Fn(usize) -> String) -> CookieJar {
    let mut jar = CookieJar::new();
    for place in 0..count {
        jar.ingest_set_cookie(&format!("c{place}=v; Path=/"), &host(place), "/", true);
    }
    jar
}

#[test]
fn the_oldest_cookie_leaves_a_full_domain_and_a_full_jar() {
    let mut one = filled(51, |_| "shop.example".into());
    assert_eq!(one.len(), 50);
    assert_eq!(one.get("c0", "shop.example", "/"), None);
    assert!(one.get("c1", "shop.example", "/").is_some());
    assert!(one.get("c50", "shop.example", "/").is_some());

    let many = |place: usize| format!("h{}.example", place / 40);
    let mut all = filled(3_001, many);
    assert_eq!(all.len(), 3_000);
    assert_eq!(all.get("c0", &many(0), "/"), None);
    assert!(all.get("c3000", &many(3_000), "/").is_some());
}

fn request_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).expect("read the request") == 1 {
        head.push(byte[0]);
    }
    String::from_utf8(head)
        .expect("an ASCII request")
        .to_lowercase()
}

/// Answers `/set` with cookies of every sort, anything else with the `Cookie`
/// header it received.
fn serve(listener: &TcpListener) {
    for stream in listener.incoming() {
        let mut stream = stream.expect("accept");
        let head = request_head(&mut stream);
        let headers = if head.starts_with("get /set ") {
            "Set-Cookie: long=1; Path=/; Max-Age=9223372036854775807\r\n\
             Set-Cookie: bank=1; Path=/; Domain=bank.example\r\n\
             Set-Cookie: top=1; Path=/; Domain=com\r\n"
                .to_owned()
        } else {
            let seen = head.lines().find_map(|line| line.strip_prefix("cookie: "));
            format!("X-Seen: {}\r\n", seen.unwrap_or("none"))
        };
        write!(
            stream,
            "HTTP/1.1 200 OK\r\n{headers}Content-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .expect("answer");
    }
}

#[test]
fn a_program_keeps_only_the_cookies_the_server_may_set() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || serve(&listener));
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()
    LET jar AS Web.CookieJar = NEW Web.CookieJar()
    PRINT client.UseCookies(jar) IS Error
    LET first AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/set", 100)
    IF first IS Error THEN
        PRINT "request: " + first.Message
        RETURN
    END IF
    PRINT jar.Get("bank", "bank.example", "/") IS Error
    PRINT jar.Get("top", "shop.com", "/") IS Error
    LET second AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/seen", 100)
    IF second IS Error THEN
        PRINT "request: " + second.Message
        RETURN
    END IF
    LET seen AS STRING OR Error = second.Header("X-Seen")
    IF seen IS Error THEN
        PRINT seen.Message
    ELSE
        PRINT seen
    END IF
END FUNCTION
"#
    );
    let label = "web-cookie-domain";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "FALSE\nTRUE\nTRUE\nlong=1\n",
    );
}

#[test]
fn expires_decides_when_max_age_does_not() {
    const PAST: &str = "Thu, 01 Jan 1970 00:00:00 GMT";
    const FUTURE: &str = "Fri, 31 Dec 9999 23:59:59 GMT";
    for (attributes, is_kept) in [
        (format!("; Expires={PAST}"), false),
        (format!("; Expires={FUTURE}"), true),
        ("; expires=Thu, 01-Jan-70 00:00:01 GMT".into(), false),
        ("; Expires=Thursday, 01-Jan-1970 00:00:00 GMT".into(), false),
        ("; Expires=Thu Jan  1 00:00:00 1970".into(), false),
        ("; Expires=Mon, 1 Feb 2016 1:02:03 GMT".into(), false),
        ("; Expires=Thu, 01 Jan 69 00:00:00 GMT".into(), true),
        // `Max-Age` wins, whatever the order.
        (format!("; Max-Age=60; Expires={PAST}"), true),
        (format!("; Expires={PAST}; Max-Age=60"), true),
        (format!("; Max-Age=0; Expires={FUTURE}"), false),
        (format!("; Max-Age=soon; Expires={PAST}"), false),
        // What is no date is ignored, and the last one counts.
        ("; Expires=0".into(), true),
        ("; Expires=".into(), true),
        ("; Expires=Mon, 00 Mar 2016 00:00:00 GMT".into(), true),
        ("; Expires=Tue, 30 Feb 2016 00:00:00 GMT".into(), true),
        ("; Expires=Tue, 01 Mar 2016 24:00:00 GMT".into(), true),
        (
            "; Expires=Tue, 01 Mar 99999999999 00:00:00 GMT".into(),
            true,
        ),
        ("; Expires=Fri, 01 Jan 1600 00:00:00 GMT".into(), true),
        (format!("; Expires={FUTURE}; Expires={PAST}"), false),
    ] {
        let mut jar = CookieJar::new();
        let target = "/shop/cart";
        jar.ingest_set_cookie("sid=old; Path=/", "shop.example", target, true);
        let header = format!("sid=new; Path=/{attributes}");
        jar.ingest_set_cookie(&header, "shop.example", target, true);
        let expected = is_kept.then(|| "sid=new".to_owned());
        assert_eq!(
            jar.header_for("shop.example", "/", true),
            expected,
            "{attributes}"
        );
    }
}

/// What the client sends over TLS after `replies`, each a `Set-Cookie` header
/// and whether its reply came over TLS.
fn sent_over_tls(replies: &[(&str, bool)]) -> Option<String> {
    let mut jar = CookieJar::new();
    for (header, is_https) in replies {
        jar.ingest_set_cookie(header, "a.shop.example", "/login/form", *is_https);
    }
    jar.header_for("a.shop.example", "/login/form", true)
}

#[test]
fn a_reply_over_http_neither_sets_nor_replaces_a_secure_cookie() {
    let secure = ("id=tls; Secure; Path=/", true);
    for (over_http, expected) in [
        ("other=x; Secure; Path=/", "id=tls"),
        ("id=forged; Path=/", "id=tls"),
        ("id=forged; Path=/login", "id=tls"),
        ("id=forged; Domain=shop.example; Path=/", "id=tls"),
        ("id=; Max-Age=0; Path=/", "id=tls"),
        ("other=x; Path=/", "id=tls; other=x"),
    ] {
        let sent = sent_over_tls(&[secure, (over_http, false)]);
        assert_eq!(sent.as_deref(), Some(expected), "{over_http}");
    }
    for (replies, expected) in [
        (vec![("id=a; Secure; Path=/", false)], None),
        (vec![secure, ("id=b; Path=/", true)], Some("id=b")),
        (
            vec![("id=a; Path=/", false), ("id=b; Path=/", false)],
            Some("id=b"),
        ),
        // A path the secure cookie does not cover is another cookie.
        (
            vec![("id=a; Secure; Path=/login", true), ("id=b; Path=/", false)],
            Some("id=a; id=b"),
        ),
    ] {
        assert_eq!(sent_over_tls(&replies).as_deref(), expected, "{replies:?}");
    }
}
