// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-ABI-1 acceptance tests: `BNWeb` as an isolated `binding 2` / ABI 0
//! provider across `bni`, static `bnc`, and `bnc --dynamic-libraries`, with
//! zero `bn_rt` dependency and removed `B297` admission policy surface.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test inspects crate manifests and runs real BN programs"
)]

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;

use bn_provider_test::{Provider, ScratchDir, assert_outputs, run_bni};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    listener.local_addr().expect("local_addr").port()
}

#[test]
fn bn_web_manifest_and_descriptor_are_isolated_binding_2() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cargo_toml = fs::read_to_string(crate_dir.join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        !cargo_toml.contains("bn_rt"),
        "bn_web must not depend on bn_rt"
    );
    assert!(
        !cargo_toml.contains("bn_abi"),
        "bn_web must use bn_provider_abi, not bn_abi"
    );
    assert!(
        cargo_toml.contains("cdylib"),
        "bn_web must build a cdylib for dynamic loading"
    );

    let lib_rs = fs::read_to_string(crate_dir.join("src/lib.rs")).expect("src/lib.rs");
    assert!(
        !lib_rs.contains("bn_rt"),
        "bn_web src/lib.rs must not reference bn_rt"
    );

    let bn_source =
        fs::read_to_string(crate_dir.join("../../modules/bn/BNWeb.bn")).expect("BNWeb.bn");
    for removed in [
        "EgressPolicy",
        "CLASS ACL",
        "EGRESS_DENIED",
        "UsePolicy",
        "RequestWithPolicy",
    ] {
        assert!(
            !bn_source.contains(removed),
            "B297 removed symbol {removed} still present in BNWeb.bn"
        );
    }
}

#[test]
fn bn_web_client_and_server_round_trip_in_all_three_modes() {
    let port = free_port();
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION HandleHello(req AS Web.Request, resp AS Web.Response) AS VOID
    LET m AS STRING = req.Method()
    LET t AS STRING = req.Target()
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.SetHeader("X-Echo-Method", m) IS Error THEN
        RETURN
    END IF
    IF resp.Write("hello:" + t) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    IF srv.Route("GET", "/hi", HandleHello) IS Error THEN
        PRINT "route_err"
        STOP 1
    END IF

    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        PRINT "addr_err"
        STOP 1
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {port})
    IF ep IS Error THEN
        PRINT "ep_err"
        STOP 1
    END IF

    IF srv.Start(ep) IS Error THEN
        PRINT "start_err"
        STOP 1
    END IF

    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/hi", 4096)
    IF reply IS Error THEN
        PRINT "get_err"
        IF srv.Stop(1000) IS Error THEN
            PRINT "stop_err"
        END IF
        STOP 1
    END IF

    LET status AS INTEGER = reply.Status()
    LET hdr AS STRING OR Error = reply.Header("X-Echo-Method")
    LET body AS STRING OR Error = reply.BodyText(4096)
    IF hdr IS Error OR body IS Error THEN
        PRINT "read_err"
        IF srv.Stop(1000) IS Error THEN
            PRINT "stop_err"
        END IF
        STOP 1
    END IF

    IF srv.Stop(1000) IS Error THEN
        PRINT "stop_err"
        STOP 1
    END IF

    PRINT status
    PRINT hdr
    PRINT body
    PRINT Web.INVALID_URL, Web.DNS_FAILED, Web.CONNECTION_FAILED, Web.TLS_FAILED
    PRINT Web.REDIRECT_FAILED, Web.TOO_MANY_REDIRECTS, Web.BODY_TOO_LARGE, Web.BIND_FAILED
    PRINT Web.ALREADY_STARTED, Web.RESPONSE_COMMITTED, Web.PARSE_FAILED, Web.FILE_FAILED
END FUNCTION
"#
    );

    let label = "web-provider-abi";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "200\nGET\nhello:/hi\n13 14 15 16\n17 18 19 20\n21 22 23 24\n",
    );
}

#[test]
fn bn_web_removed_policy_surface_is_rejected() {
    let label = "web-removed-policy";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    let config = dir.join("bnconfig.toml");
    fs::write(
        &source,
        r#"IMPORT BNWeb AS Web
FUNCTION Start() AS VOID
    LET p AS Web.EgressPolicy = NEW Web.EgressPolicy("http", "127.0.0.1/32", "80", 1, 1000)
    PRINT p
END FUNCTION
"#,
    )
    .expect("write main.bn");
    fs::write(&config, "").expect("write bnconfig.toml");
    let out = run_bni(&source, dir.path(), &config);
    assert!(
        !out.status.success(),
        "removed EgressPolicy must fail compilation"
    );
}
