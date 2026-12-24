// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A filter that commits or stops ends the request, and a function that stops
//! leaves nothing of what it wrote (`bnweb.md`, "Filters"): the same under
//! `Server.Dispatch` and over the network.

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs on ephemeral loopback ports"
)]

use std::fs;
use std::net::TcpListener;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    listener.local_addr().expect("local_addr").port()
}

/// Serves one request by `Server.Dispatch` and one over the network with
/// `filter`, a second filter that reports itself, and `route`.
fn serve(label: &str, filter: &str, route: &str, expected: &str) {
    let port = free_port();
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION WriteSecret(response AS Web.Response) AS VOID
    PRINT response.SetHeader("X-Secret", "1") IS Error, response.Write("secret") IS Error
END FUNCTION

FUNCTION Commits(request AS Web.Request, response AS Web.Response) AS VOID
    PRINT response.SetStatus(403) IS Error, response.Write("denied") IS Error, response.Commit() IS Error
END FUNCTION

FUNCTION Stops(request AS Web.Request, response AS Web.Response) AS VOID
    WriteSecret(response)
    STOP 1
END FUNCTION

FUNCTION CommitsAndStops(request AS Web.Request, response AS Web.Response) AS VOID
    Commits(request, response)
    STOP 1
END FUNCTION

FUNCTION Passes(request AS Web.Request, response AS Web.Response) AS VOID
    PRINT "passes"
END FUNCTION

FUNCTION Second(request AS Web.Request, response AS Web.Response) AS VOID
    PRINT "second"
END FUNCTION

FUNCTION Answers(request AS Web.Request, response AS Web.Response) AS VOID
    PRINT "route", response.SetStatus(200) IS Error, response.Write("answer") IS Error
END FUNCTION

FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        PRINT address.Message
        RETURN
    END IF
    PRINT server.AddFilter({filter}) IS Error, server.AddFilter(Second) IS Error, server.Route("GET", "/", {route}) IS Error
    LET endpoint AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {port})
    IF endpoint IS Error THEN
        PRINT endpoint.Message
        RETURN
    END IF
    LET started AS VOID OR Error = server.Start(endpoint)
    IF started IS Error THEN
        PRINT started.Message
        RETURN
    END IF

    LET response AS Web.Response = NEW Web.Response()
    PRINT server.Dispatch(NEW Web.Request(), response) IS Error
    PRINT "dispatch", response.Status(), response.Header("X-Secret") IS Error, server.FailedRequests()

    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/", 100)
    IF reply IS Error THEN
        PRINT reply.Message
        RETURN
    END IF
    LET body AS STRING OR Error = reply.BodyText(100)
    IF body IS Error THEN
        PRINT body.Message
        RETURN
    END IF
    PRINT "network", reply.Status(), reply.Header("X-Secret") IS Error, server.FailedRequests(), "[" + body + "]"
    PRINT server.Stop(1000) IS Error
END FUNCTION
"#
    );
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    let expected = format!("FALSE FALSE FALSE\n{expected}FALSE\n");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        &expected,
    );
}

#[test]
fn a_filter_that_commits_is_the_answer() {
    serve(
        "web-filter-commits",
        "Commits",
        "Answers",
        "FALSE FALSE FALSE\nFALSE\ndispatch 403 TRUE 0\n\
         FALSE FALSE FALSE\nnetwork 403 TRUE 0 [denied]\n",
    );
}

#[test]
fn a_filter_that_stops_is_a_500_without_its_text() {
    serve(
        "web-filter-stops",
        "Stops",
        "Answers",
        "FALSE FALSE\nFALSE\ndispatch 500 TRUE 1\n\
         FALSE FALSE\nnetwork 500 TRUE 2 []\n",
    );
}

#[test]
fn a_handler_that_stops_is_a_500_without_its_text() {
    serve(
        "web-handler-stops",
        "Passes",
        "Stops",
        "passes\nsecond\nFALSE FALSE\nFALSE\ndispatch 500 TRUE 1\n\
         passes\nsecond\nFALSE FALSE\nnetwork 500 TRUE 2 []\n",
    );
}

/// A handler that sets no status answers 200, the status a response starts with.
#[test]
fn a_handler_that_sets_no_status_answers_200() {
    serve(
        "web-handler-no-status",
        "Passes",
        "Passes",
        "passes\nsecond\npasses\nFALSE\ndispatch 200 TRUE 0\n\
         passes\nsecond\npasses\nnetwork 200 TRUE 0 []\n",
    );
}

/// A committed response does not change (`bnweb.md`, "Filters"); the failure is
/// counted.
#[test]
fn a_committed_answer_stays_and_its_failure_counts() {
    serve(
        "web-handler-commits-stops",
        "Passes",
        "CommitsAndStops",
        "passes\nsecond\nFALSE FALSE FALSE\nFALSE\ndispatch 403 TRUE 1\n\
         passes\nsecond\nFALSE FALSE FALSE\nnetwork 403 TRUE 2 [denied]\n",
    );
}

#[test]
fn filters_that_pass_leave_the_route_its_answer() {
    serve(
        "web-filter-passes",
        "Passes",
        "Answers",
        "passes\nsecond\nroute FALSE FALSE\nFALSE\ndispatch 200 TRUE 0\n\
         passes\nsecond\nroute FALSE FALSE\nnetwork 200 TRUE 0 [answer]\n",
    );
}
