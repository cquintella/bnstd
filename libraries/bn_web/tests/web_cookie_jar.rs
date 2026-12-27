// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What a program may put in a `CookieJar`, and the order the client sends it
//! in (`bnweb.md`, "Cookies a client receives"; RFC 6265, section 5.4).

#![allow(clippy::expect_used, reason = "integration test runs real BN programs")]

use std::fs;
use std::time::Duration;

use bn_core_web::web_state::CookieJar;
use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

#[test]
fn the_longest_path_comes_first_and_then_the_oldest_cookie() {
    let mut jar = CookieJar::new();
    for (name, path) in [
        ("b", "/"),
        ("c", "/shop"),
        ("z", "/shop/cart"),
        ("a", "/"),
        // Set again: it keeps its place.
        ("b", "/"),
    ] {
        jar.set(name, "1", "shop.example", path, Duration::from_mins(1))
            .expect("set the cookie");
    }
    assert_eq!(
        jar.header_for("shop.example", "/shop/cart", true)
            .as_deref(),
        Some("z=1; c=1; b=1; a=1")
    );
}

#[test]
fn a_cookie_holds_no_control_character() {
    let mut jar = CookieJar::new();
    for (value, path) in [("x\r\nX-Admin: 1", "/"), ("x\u{7f}", "/"), ("x", "/\n")] {
        jar.set("note", value, "shop.example", path, Duration::from_mins(1))
            .expect_err("a control character");
    }
    assert!(jar.is_empty());
}

const PROGRAM: &str = r#"IMPORT BNWeb AS Web

FUNCTION Try(jar AS Web.CookieJar, name AS STRING, value AS STRING, domain AS STRING, path AS STRING) AS VOID
    LET plain AS VOID OR Error = jar.Set(name, value, domain, path, 60000)
    LET policy AS VOID OR Error = jar.SetWithPolicy(name, value, domain, path, 60000, FALSE, FALSE, "Lax")
    IF plain IS Error AND policy IS Error THEN
        PRINT plain.Code = Web.INVALID_ARGUMENT, policy.Code = Web.INVALID_ARGUMENT, jar.Count()
        RETURN
    END IF
    PRINT "accepted", jar.Count()
END FUNCTION

FUNCTION Start() AS VOID
    LET jar AS Web.CookieJar = NEW Web.CookieJar()
    Try(jar, "note", "x; admin=1", "shop.example", "/")
    Try(jar, "note; admin", "1", "shop.example", "/")
    Try(jar, "note=1", "1", "shop.example", "/")
    Try(jar, "a note", "1", "shop.example", "/")
    Try(jar, "note", "1", "shop.example; admin=1", "/")
    Try(jar, "note", "1", "shop.example", "/; admin=1")
    Try(jar, "note", "a=b, \"c\" d", "shop.example", "/")
END FUNCTION
"#;

/// The jar refuses what `Response.SetCookie` refuses: a part that would end the
/// cookie and begin another, or end the header.
#[test]
fn a_program_cannot_put_one_cookie_inside_another() {
    let label = "web-cookie-jar";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, PROGRAM).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        &format!("{}accepted 1\n", "TRUE TRUE 0\n".repeat(6)),
    );
}
