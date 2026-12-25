// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-PARSE-1 (K145) acceptance tests: `Scraper.Parse` and `NEW Web.Scraper`
//! report oversized HTML input consistently (`Web.BODY_TOO_LARGE` / `LIMIT`)
//! without silently substituting an empty document, across `bni`, static `bnc`,
//! and `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test runs real BN programs across all three modes"
)]

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

#[test]
fn bn_web_scraper_parse_and_constructor_reject_oversized_html_consistently() {
    // Build an HTML string larger than 8 MiB (8 * 1024 * 1024 = 8_388_608 bytes)
    // inside BN via repeated doubling (20 doublings of 16 bytes = 16 MiB > 8 MiB).
    let program = r#"IMPORT BNWeb AS Web

FUNCTION Start() AS VOID
    LET ok AS Web.Scraper OR Error = Web.Scraper.Parse("<html><body><h1>hello</h1></body></html>")
    IF ok IS Error THEN
        PRINT "ok_parse_err"
        STOP 1
    END IF
    LET title AS STRING OR Error = ok.Text("h1")
    IF title IS Error THEN
        PRINT "title_err"
        STOP 1
    END IF
    PRINT "ok", title

    LET chunk AS STRING = "0123456789abcdef"
    LET i AS INTEGER = 0
    WHILE i < 20
        chunk = chunk + chunk
        i = i + 1
    END WHILE

    LET p AS Web.Scraper OR Error = Web.Scraper.Parse(chunk)
    LET parseCode AS INTEGER = 0
    IF p IS Error THEN
        parseCode = p.Code
    END IF

    LET ctor AS Web.Scraper = NEW Web.Scraper(chunk)
    LET ctorText AS STRING OR Error = ctor.Text("h1")
    LET ctorCode AS INTEGER = 0
    IF ctorText IS Error THEN
        ctorCode = ctorText.Code
    END IF

    PRINT "parse_code", parseCode
    PRINT "ctor_code", ctorCode
    IF parseCode = ctorCode AND parseCode <> Web.NOT_FOUND THEN
        PRINT "CONSISTENT"
    ELSE
        PRINT "INCONSISTENT"
    END IF
END FUNCTION
"#;

    let label = "web-parse-oversized";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "ok hello\nparse_code 19\nctor_code 19\nCONSISTENT\n",
    );
}
