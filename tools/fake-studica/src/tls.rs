//! Ephemeral self-signed TLS certificate generation for loopback HTTPS mode.
//!
//! Generates a local root CA and an end-entity server certificate signed by that CA covering
//! all hostnames in the Studica/MitID login chain plus `localhost` and `127.0.0.1`, so strict
//! RFC 5280 verifiers (such as `rustls-webpki` and `reqwest`) accept the certificate when the
//! CA PEM is added as a root certificate.

use std::sync::Arc;

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
    KeyUsagePurpose, SanType,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use thiserror::Error;
use tokio_rustls::TlsAcceptor;

/// All hostnames served by the fake server in multi-host HTTPS mode.
pub const FAKE_HOSTS: [&str; 8] = [
    "localhost",
    "identity.kmd.dk",
    "idpproxy.identity.kmd.dk",
    "broker.unilogin.dk",
    "login.nemlog-in.dk",
    "nemlog-in.mitid.dk",
    "www.mitid.dk",
    "app.studica.dk",
];

#[derive(Debug, Error)]
pub enum TlsError {
    #[error("failed to generate self-signed certificate: {0}")]
    CertGen(#[from] rcgen::Error),
    #[error("failed to build rustls server configuration: {0}")]
    Rustls(#[from] rustls::Error),
}

/// Generated ephemeral CA + server certificate and its `tokio-rustls` acceptor.
pub struct SelfSignedTls {
    /// PEM-encoded root CA certificate to trust in clients (`add_root_certificate` / `--cacert`).
    pub cert_pem: String,
    pub acceptor: TlsAcceptor,
}

impl SelfSignedTls {
    pub fn generate() -> Result<Self, TlsError> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

        // 1. Ephemeral local root CA.
        let mut ca_params = CertificateParams::default();
        ca_params
            .distinguished_name
            .push(DnType::CommonName, "fake-studica local CA");
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let ca_key = KeyPair::generate()?;
        let ca_cert = ca_params.self_signed(&ca_key)?;
        let cert_pem = ca_cert.pem();

        // 2. End-entity server certificate signed by the local CA.
        let mut leaf_params = CertificateParams::default();
        leaf_params
            .distinguished_name
            .push(DnType::CommonName, "fake-studica loopback");
        leaf_params.is_ca = IsCa::NoCa;
        leaf_params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        leaf_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        leaf_params.subject_alt_names = FAKE_HOSTS
            .iter()
            .map(|host| (*host).try_into().map(SanType::DnsName))
            .collect::<Result<Vec<_>, _>>()?;
        leaf_params
            .subject_alt_names
            .push(SanType::IpAddress(std::net::IpAddr::V4(
                std::net::Ipv4Addr::LOCALHOST,
            )));
        leaf_params
            .subject_alt_names
            .push(SanType::IpAddress(std::net::IpAddr::V6(
                std::net::Ipv6Addr::LOCALHOST,
            )));
        let leaf_key = KeyPair::generate()?;
        let leaf_cert = leaf_params.signed_by(&leaf_key, &ca_cert, &ca_key)?;

        let cert_chain = vec![
            CertificateDer::from(leaf_cert.der().to_vec()),
            CertificateDer::from(ca_cert.der().to_vec()),
        ];
        let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));

        let mut server_config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(cert_chain, key_der)?;
        server_config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

        Ok(Self {
            cert_pem,
            acceptor: TlsAcceptor::from(Arc::new(server_config)),
        })
    }
}
