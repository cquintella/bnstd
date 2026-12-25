// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What `Server.Dispatch` adds to the counters of a server (`bnweb.md`, "What a
//! server counts"), in the three execution modes.

#![allow(clippy::expect_used, reason = "integration test runs real BN programs")]

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

const PROGRAM: &str = r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Busy(request AS Web.Request, response AS Web.Response) AS VOID
    LET timer AS INT64 = HOST.Clock.Timer()
    WHILE HOST.Clock.Timer() - timer < 30000000
    END WHILE
    response.Write("done")
END FUNCTION

FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
    server.Route("GET", "/", Busy)
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        STOP 1
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, 0)
    IF place IS Error THEN
        STOP 1
    END IF
    IF server.Start(place) IS Error THEN
        STOP 1
    END IF
    server.Dispatch(NEW Web.Request(), NEW Web.Response())
    PRINT server.AcceptedRequests(), server.ActiveRequests(), server.CompletedRequests()
    PRINT server.MaxRequestDurationMs() >= 30, server.TotalRequestDurationMs() = server.MaxRequestDurationMs()
    PRINT server.AverageRequestDurationMs() = server.MaxRequestDurationMs()
    PRINT server.Stop(5000) IS Error
END FUNCTION
"#;

#[test]
fn the_duration_of_a_request_includes_its_handler() {
    let label = "web-counters-dispatch";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, PROGRAM).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "1 0 1\nTRUE TRUE\nTRUE\nFALSE\n",
    );
}
