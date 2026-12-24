use crate::catalog::generated::web as txt;
use std::sync::{Arc, OnceLock};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

#[derive(Debug)]
struct OptionsCertVerifier {
    inner: Option<Arc<dyn ServerCertVerifier>>,
    /// SHA-256 digests of the public keys (`SubjectPublicKeyInfo`) accepted.
    pins: Vec<[u8; 32]>,
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl OptionsCertVerifier {
    /// Whether the server must prove that it has the key of its certificate. A
    /// certificate is public, so without this proof a pin would name anyone who
    /// copied it. Only a client that asked to trust any server goes without.
    fn needs_proof(&self) -> bool {
        self.inner.is_some() || !self.pins.is_empty()
    }
}

impl ServerCertVerifier for OptionsCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Some(inner) = &self.inner {
            let _ = inner.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            )?;
        }
        if !self.pins.is_empty() {
            let digest = {
                let certificate = rustls::server::ParsedCertificate::try_from(end_entity)?;
                let key = certificate.subject_public_key_info();
                ring::digest::digest(&ring::digest::SHA256, key.as_ref())
            };
            let matched = self
                .pins
                .iter()
                .any(|pin| pin.as_slice() == digest.as_ref());
            if !matched {
                return Err(rustls::Error::InvalidCertificate(
                    rustls::CertificateError::Other(rustls::OtherError(Arc::new(
                        std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            txt::MSG_TLS_CERTIFICATE_DOES_NOT_MATCH_ANY_CONFIGURED_SHA,
                        ),
                    ))),
                ));
            }
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        if self.needs_proof() {
            rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
        } else {
            Ok(HandshakeSignatureValid::assertion())
        }
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        if self.needs_proof() {
            rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
        } else {
            Ok(HandshakeSignatureValid::assertion())
        }
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// The client's trust roots, or `TIMEOUT` when the request's time ends first.
fn trust_roots(
    wait: std::time::Duration,
) -> Result<Arc<rustls::RootCertStore>, crate::web_error::WebFailure> {
    use crate::bounded_load::LoadFailure;
    use crate::web_error::WebFailure;
    crate::tls_roots::client_roots(wait).map_err(|failure| match failure {
        LoadFailure::TimedOut => {
            WebFailure::Timeout(crate::catalog::text("client.deadline").into())
        }
        LoadFailure::Failed(cause) => WebFailure::HttpFailed(crate::catalog::fill(
            "tls.trust_failed.message",
            &[("cause", &cause)],
        )),
    })
}

/// Builds a rustls `ClientConfig` honoring `TlsClientOptions` (`unverified`
/// and SHA-256 public key `pins`).
///
/// The trust roots are waited for at most `wait`, the time the request has left.
pub(crate) fn client_config_for(
    options: Option<&crate::web_abi::client_options::TlsClientOptions>,
    wait: std::time::Duration,
) -> Result<rustls::ClientConfig, crate::web_error::WebFailure> {
    let unverified = options.is_some_and(|o| o.unverified);
    let pins: Vec<[u8; 32]> = options.map(|o| o.pins.clone()).unwrap_or_default();

    let builder = rustls::ClientConfig::builder();

    if !unverified && pins.is_empty() {
        let roots = trust_roots(wait)?;
        return Ok(builder.with_root_certificates(roots).with_no_client_auth());
    }

    let inner: Option<Arc<dyn ServerCertVerifier>> = if unverified {
        None
    } else {
        let roots = trust_roots(wait)?;
        let verifier = rustls::client::WebPkiServerVerifier::builder(roots)
            .build()
            .map_err(|error| {
                crate::web_error::WebFailure::TlsHandshakeFailed(crate::catalog::fill(
                    "msg.tls_verifier_failed",
                    &[("error", &error)],
                ))
            })?;
        Some(verifier)
    };
    let algorithms = rustls::crypto::ring::default_provider().signature_verification_algorithms;
    let verifier = Arc::new(OptionsCertVerifier {
        inner,
        pins,
        algorithms,
    });
    Ok(builder
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth())
}

/// The largest certificate or private key PEM text a server configuration takes.
pub const MAX_TLS_MATERIAL_BYTES: usize = 64 * 1024;

const ENCRYPTED_KEY_LABEL: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----";
const PROC_TYPE_HEADER: &str = "Proc-Type:";
const ENCRYPTED_PROC_TYPE: &str = "ENCRYPTED";

/// Builds a bounded Rustls server configuration from PEM text.
pub fn server_config_from_pem(
    certificate_pem: &str,
    private_key_pem: &str,
) -> Result<rustls::ServerConfig, crate::web_error::WebFailure> {
    use crate::web_error::WebFailure;
    if certificate_pem.len() > MAX_TLS_MATERIAL_BYTES
        || private_key_pem.len() > MAX_TLS_MATERIAL_BYTES
    {
        return Err(WebFailure::TooLarge {
            what: crate::web_error::SizeLimit::TlsMaterial,
            limit: MAX_TLS_MATERIAL_BYTES,
        });
    }
    let chain = certificate_chain(certificate_pem)?;
    let key = private_key(private_key_pem)?;
    let mut config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|error| {
            WebFailure::TlsHandshakeFailed(crate::catalog::fill(
                "tls.material_refused.message",
                &[("error", &error)],
            ))
        })?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

/// Every certificate of `pem`, in the order of the text.
fn certificate_chain(
    pem: &str,
) -> Result<Vec<CertificateDer<'static>>, crate::web_error::WebFailure> {
    let chain = CertificateDer::pem_slice_iter(pem.as_bytes()).collect::<Result<Vec<_>, _>>();
    match chain {
        Ok(chain) if !chain.is_empty() => Ok(chain),
        Ok(_) | Err(_) => Err(material_failure("tls.no_certificate.message")),
    }
}

/// The first private key of `pem`. The reader's own error is left out: it may
/// quote a line of the key.
fn private_key(pem: &str) -> Result<PrivateKeyDer<'static>, crate::web_error::WebFailure> {
    if is_encrypted(pem) {
        return Err(material_failure("tls.encrypted_key.message"));
    }
    PrivateKeyDer::from_pem_slice(pem.as_bytes())
        .map_err(|_| material_failure("tls.no_key.message"))
}

/// Whether `pem` holds an encrypted key: PKCS#8 says it in the label (RFC 7468,
/// section 11), the older formats in a header (RFC 1421, section 4.6.1.1).
fn is_encrypted(pem: &str) -> bool {
    pem.lines().map(str::trim).any(|line| {
        line == ENCRYPTED_KEY_LABEL
            || line
                .strip_prefix(PROC_TYPE_HEADER)
                .is_some_and(|value| value.trim_end().ends_with(ENCRYPTED_PROC_TYPE))
    })
}

fn material_failure(key: &str) -> crate::web_error::WebFailure {
    crate::web_error::WebFailure::TlsHandshakeFailed(crate::catalog::text(key).into())
}

/// Installs the approved Rustls `ring` provider exactly once. A provider
/// that rustls already auto-installed in this process (the first TLS config
/// built before any `BNWeb` call, e.g. in tests) is accepted only if it is
/// `ring`.
pub fn install_ring_provider() -> Result<(), &'static str> {
    static RESULT: OnceLock<Result<(), &'static str>> = OnceLock::new();
    *RESULT.get_or_init(|| {
        let ring = rustls::crypto::ring::default_provider();
        let suites = ring.cipher_suites.clone();
        match ring.install_default() {
            Ok(()) => Ok(()),
            Err(installed) if installed.cipher_suites == suites => Ok(()),
            Err(_) => Err("a non-ring Rustls crypto provider is already installed"),
        }
    })
}

pub(crate) fn supports_http_alpn(protocols: &[Vec<u8>]) -> bool {
    protocols
        .iter()
        .any(|protocol| protocol.as_slice() == b"h2" || protocol.as_slice() == b"http/1.1")
}

#[cfg(test)]
mod tests {
    #[test]
    fn approved_provider_installs_idempotently() {
        assert!(super::install_ring_provider().is_ok());
        assert!(super::install_ring_provider().is_ok());
    }

    #[test]
    fn http_alpn_requires_h2_or_http11() {
        assert!(super::supports_http_alpn(&[b"h2".to_vec()]));
        assert!(super::supports_http_alpn(&[b"http/1.1".to_vec()]));
        assert!(!super::supports_http_alpn(&[b"acme/1".to_vec()]));
    }

    #[test]
    fn pem_loader_rejects_missing_or_oversized_material() {
        assert!(super::server_config_from_pem("", "").is_err());
        assert!(super::server_config_from_pem(&"x".repeat(65 * 1024), "").is_err());
    }
}
