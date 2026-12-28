// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The certificate and key texts `TLSConfig` takes (`bnweb.md`, the `TLSConfig` texts).
//!
//! The files in `bn_core_web/tests/tls` are test material only: a root, an intermediate it
//! signed, and an EC and an RSA server certificate for `localhost` signed by the
//! intermediate.

#![allow(
    clippy::expect_used,
    reason = "integration test completes TLS handshakes in memory and runs real BN programs"
)]

use std::fs;
use std::sync::Arc;

use bn_core_web::tls::{install_ring_provider, server_config_from_pem};
use bn_provider_test::{Provider, ScratchDir, assert_outputs};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConnection};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

const ROOT: &str = include_str!("../../bn_core_web/tests/tls/root.pem");
const EC_CHAIN: &str = include_str!("../../bn_core_web/tests/tls/ec-chain.pem");
const EC_SEC1: &str = include_str!("../../bn_core_web/tests/tls/ec-sec1.pem");
const EC_PKCS8: &str = include_str!("../../bn_core_web/tests/tls/ec-pkcs8.pem");
const EC_ENCRYPTED: &str = include_str!("../../bn_core_web/tests/tls/ec-encrypted.pem");
const RSA_CHAIN: &str = include_str!("../../bn_core_web/tests/tls/rsa-chain.pem");
const RSA_PKCS1: &str = include_str!("../../bn_core_web/tests/tls/rsa-pkcs1.pem");
const RSA_ENCRYPTED: &str = include_str!("../../bn_core_web/tests/tls/rsa-encrypted.pem");

const ENCRYPTED: &str = "the private key is encrypted: give TLSConfig the key without a passphrase";

/// How many certificates a client that trusts the root alone gets from a server
/// with these texts, once the handshake is done.
fn certificates_sent(chain: &str, key: &str) -> usize {
    install_ring_provider().expect("the ring provider");
    let server = server_config_from_pem(chain, key).expect("a server configuration");
    let mut server = ServerConnection::new(Arc::new(server)).expect("a server connection");
    let mut roots = RootCertStore::empty();
    let root = CertificateDer::from_pem_slice(ROOT.as_bytes()).expect("read the root");
    roots.add(root).expect("trust the root");
    let client = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from("localhost").expect("a server name");
    let mut client = ClientConnection::new(Arc::new(client), name).expect("a client connection");
    while client.is_handshaking() || server.is_handshaking() {
        let mut sent = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut sent).expect("write as the client");
        }
        let mut sent = sent.as_slice();
        while !sent.is_empty() {
            server.read_tls(&mut sent).expect("read as the server");
            server.process_new_packets().expect("the server goes on");
        }
        let mut sent = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut sent).expect("write as the server");
        }
        let mut sent = sent.as_slice();
        while !sent.is_empty() {
            client.read_tls(&mut sent).expect("read as the client");
            client.process_new_packets().expect("the client goes on");
        }
    }
    client.peer_certificates().map_or(0, <[_]>::len)
}

#[test]
fn the_whole_chain_reaches_a_client_that_trusts_the_root() {
    for (label, chain, key) in [
        ("EC, PKCS#8", EC_CHAIN, EC_PKCS8),
        ("EC, SEC 1", EC_CHAIN, EC_SEC1),
        ("RSA, PKCS#1", RSA_CHAIN, RSA_PKCS1),
    ] {
        assert_eq!(certificates_sent(chain, key), 2, "{label}");
    }
}

#[test]
fn a_text_that_is_not_the_material_is_refused_without_its_content() {
    let broken = EC_PKCS8.replace("-----END", "secret!\n-----END");
    for (label, chain, key, message) in [
        (
            "no certificate",
            EC_PKCS8,
            EC_PKCS8,
            "no valid CERTIFICATE block",
        ),
        ("no key", EC_CHAIN, EC_CHAIN, "no valid PRIVATE KEY block"),
        (
            "broken key",
            EC_CHAIN,
            broken.as_str(),
            "no valid PRIVATE KEY block",
        ),
        ("encrypted EC", EC_CHAIN, EC_ENCRYPTED, ENCRYPTED),
        ("encrypted RSA", RSA_CHAIN, RSA_ENCRYPTED, ENCRYPTED),
        (
            "key of another",
            EC_CHAIN,
            RSA_PKCS1,
            "invalid TLS certificate or key",
        ),
    ] {
        let failure = server_config_from_pem(chain, key).expect_err(label);
        let text = failure.message();
        assert!(text.contains(message), "{label}: {text}");
        assert!(!text.contains("secret"), "{label}: {text}");
    }
}

#[test]
fn from_pem_names_an_encrypted_key_in_the_three_modes() {
    let label = "web-tls-material";
    let dir = ScratchDir::new(label);
    let file = |name: &str, text: &str| {
        let path = dir.join(name);
        fs::write(&path, text).expect("write a PEM file");
        path.display().to_string().replace('\\', "/")
    };
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.FileSystem AS FS

FUNCTION ReadPem(path AS STRING) AS STRING
    LET file AS FS.File OR Error = FS.Open(path, FS.READ)
    IF file IS Error THEN
        RETURN file.Message
    END IF
    LET text AS STRING OR Error = file.ReadAll()
    file.Close()
    IF text IS Error THEN
        RETURN text.Message
    END IF
    RETURN text
END FUNCTION

FUNCTION Tell(key AS STRING) AS VOID
    LET config AS Web.TLSConfig OR Error = Web.TLSConfig.FromPEM(ReadPem("{chain}"), ReadPem(key))
    IF config IS Error THEN
        PRINT config.Message
        RETURN
    END IF
    PRINT "taken"
END FUNCTION

FUNCTION Start() AS VOID
    Tell("{sec1}")
    Tell("{encrypted}")
END FUNCTION
"#,
        chain = file("chain.pem", EC_CHAIN),
        sec1 = file("sec1.pem", EC_SEC1),
        encrypted = file("encrypted.pem", EC_ENCRYPTED),
    );
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        &format!("taken\n{ENCRYPTED}\n"),
    );
}
