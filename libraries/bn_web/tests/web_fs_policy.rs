// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-FS-1 (B397) acceptance tests: `BNWeb` `Form.AddFile`/`PostForm` and
//! `Server.Static` enforce `HOST.FileSystem` (`mode = "deny"` and
//! `--sandbox --read-root`) strictly through `bn_provider_abi::host_file::ReadFile`
//! across `bni`, static `bnc`, and `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test creates temporary fixtures and runs bni/bnc"
)]

use std::fs;
use std::net::TcpListener;
use std::process::Command;

use bn_provider_test::{Provider, ScratchDir, assert_outputs, bni_bin};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    listener.local_addr().expect("local_addr").port()
}

fn escape_bn_string(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

#[test]
fn bn_web_form_and_static_respect_host_filesystem_deny_in_all_three_modes() {
    let port = free_port();
    let label = "web-fs-deny";
    let dir = ScratchDir::new(label);
    let static_dir = dir.join("www");
    fs::create_dir_all(&static_dir).expect("create static dir");
    let secret_file = static_dir.join("secret.txt");
    fs::write(&secret_file, "top-secret-payload").expect("write secret file");

    let static_dir_bn = escape_bn_string(&static_dir);
    let secret_file_bn = escape_bn_string(&secret_file);

    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION HandleUpload(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.Write("uploaded") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    IF srv.Static("/assets", "{static_dir_bn}") IS Error THEN
        PRINT "static_denied"
    ELSE
        PRINT "static_allowed"
    END IF

    IF srv.Route("POST", "/upload", HandleUpload) IS Error THEN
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

    LET form AS Web.Form = NEW Web.Form()
    IF form.AddFile("doc", "{secret_file_bn}", "text/plain") IS Error THEN
        PRINT "add_file_err"
    END IF

    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.PostForm("http://127.0.0.1:{port}/upload", form, 4096)
    IF reply IS Error THEN
        PRINT "form_denied"
    ELSE
        PRINT "form_allowed"
    END IF

    IF srv.Stop(1000) IS Error THEN
        PRINT "stop_err"
    END IF
END FUNCTION
"#
    );

    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_with_config(&dir, label, &source, "[host.filesystem]\nmode = \"deny\""),
        "static_denied\nform_denied\n",
    );
}

#[allow(
    clippy::too_many_lines,
    reason = "integration test embeds a full BN client+server program exercising 4 policy checks"
)]
#[test]
fn bn_web_form_and_static_enforce_sandbox_read_root() {
    let port = free_port();
    let label = "web-fs-read-root";
    let dir = ScratchDir::new(label);
    let raw_allowed_dir = dir.join("allowed");
    let raw_denied_dir = dir.join("denied");
    fs::create_dir_all(&raw_allowed_dir).expect("create allowed dir");
    fs::create_dir_all(&raw_denied_dir).expect("create denied dir");
    let allowed_dir = fs::canonicalize(&raw_allowed_dir).expect("canonicalize allowed dir");
    let denied_dir = fs::canonicalize(&raw_denied_dir).expect("canonicalize denied dir");

    let allowed_file = allowed_dir.join("hello.txt");
    let denied_file = denied_dir.join("secret.txt");
    fs::write(&allowed_file, "allowed-content").expect("write allowed file");
    fs::write(&denied_file, "forbidden-secret").expect("write denied file");

    let allowed_dir_bn = escape_bn_string(&allowed_dir);
    let denied_dir_bn = escape_bn_string(&denied_dir);
    let allowed_file_bn = escape_bn_string(&allowed_file);
    let denied_file_bn = escape_bn_string(&denied_file);

    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION HandleUpload(req AS Web.Request, resp AS Web.Response) AS VOID
    LET body AS STRING OR Error = req.Body(4096)
    IF body IS Error THEN
        RETURN
    END IF
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.Write(body) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    IF srv.Static("/denied", "{denied_dir_bn}") IS Error THEN
        PRINT "static_outside_denied"
    ELSE
        PRINT "static_outside_allowed"
    END IF
    IF srv.Static("/assets", "{allowed_dir_bn}") IS Error THEN
        PRINT "static_inside_denied"
    ELSE
        PRINT "static_inside_allowed"
    END IF
    IF srv.Route("POST", "/upload", HandleUpload) IS Error THEN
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

    LET staticReply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/assets/hello.txt", 4096)
    IF staticReply IS Error THEN
        PRINT "static_get_err"
    ELSE
        LET staticBody AS STRING OR Error = staticReply.BodyText(4096)
        IF staticBody IS Error THEN
            PRINT "static_body_err"
        ELSE
            PRINT "static_get:" + staticBody
        END IF
    END IF

    LET deniedForm AS Web.Form = NEW Web.Form()
    IF deniedForm.AddFile("doc", "{denied_file_bn}", "text/plain") IS Error THEN
        PRINT "denied_add_err"
    END IF
    LET deniedReply AS Web.ClientReply OR Error = client.PostForm("http://127.0.0.1:{port}/upload", deniedForm, 4096)
    IF deniedReply IS Error THEN
        PRINT "form_outside_denied"
    ELSE
        PRINT "form_outside_allowed"
    END IF

    LET okForm AS Web.Form = NEW Web.Form()
    IF okForm.AddFile("doc", "{allowed_file_bn}", "text/plain") IS Error THEN
        PRINT "ok_add_err"
    END IF
    LET okReply AS Web.ClientReply OR Error = client.PostForm("http://127.0.0.1:{port}/upload", okForm, 4096)
    IF okReply IS Error THEN
        PRINT "form_inside_denied"
    ELSE
        LET okBody AS STRING OR Error = okReply.BodyText(4096)
        IF okBody IS Error THEN
            PRINT "form_inside_body_err"
        ELSE
            PRINT "form_inside_ok"
        END IF
    END IF

    IF srv.Stop(1000) IS Error THEN
        PRINT "stop_err"
    END IF
END FUNCTION
"#
    );

    let (_, shared_lib) = WEB.ensure_built();
    let (config, _) = WEB.stage_dynamic_root(&dir, &shared_lib);
    for companion in ["bn_crypto", "bn_dispatch"] {
        let comp = Provider::new(companion);
        let (_, comp_lib) = comp.ensure_built();
        let dest = config
            .parent()
            .expect("config parent")
            .join("providers")
            .join(format!(
                "{}-{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            ))
            .join(comp.shared_lib_name());
        fs::copy(&comp_lib, &dest).expect("copy companion");
    }

    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");

    let modules_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/bn");
    let output = Command::new(bni_bin())
        .current_dir(dir.path())
        .arg("run")
        .arg("--module-path")
        .arg(&modules_dir)
        .arg("--config")
        .arg(&config)
        .arg("--sandbox")
        .arg("--read-root")
        .arg(&allowed_dir)
        .arg(&source)
        .output()
        .expect("run bni with --sandbox --read-root");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "bni --sandbox --read-root failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(
        stdout,
        "static_outside_denied\nstatic_inside_allowed\nstatic_get:allowed-content\nform_outside_denied\nform_inside_ok\n"
    );
}
