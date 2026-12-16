//! TLS trust is scoped separately to the database and each provider protocol.
use crate::config::Config;
use anyhow::{bail, Context, Result};
use rustls::{client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto, pki_types::{pem::PemObject, CertificateDer, ServerName, UnixTime},
    ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use std::sync::{Arc, OnceLock};
use tokio_postgres_rustls::MakeRustlsConnect;

static HTTPS: OnceLock<Arc<ClientConfig>> = OnceLock::new();
pub static OIDC: OnceLock<Arc<ClientConfig>> = OnceLock::new();
pub static LDAP: OnceLock<Arc<ClientConfig>> = OnceLock::new();

fn roots(cfg: &Config, setting: &str) -> Result<RootCertStore> {
    let mut store = RootCertStore::empty();
    let path = cfg.home.join(cfg.get(setting));
    for cert in CertificateDer::pem_file_iter(&path).with_context(|| format!("Can't read {setting} at {}", path.display()))? {
        store.add(cert?)?;
    }
    if store.is_empty() { bail!("{setting} contains no PEM certificates") }
    Ok(store)
}

#[cfg(feature = "fips")]
pub fn install_fips() -> Result<()> {
    // ldap3 and lettre consult the process default. Install before starting any workers.
    let p = provider();
    if !p.fips() { bail!("AWS-LC FIPS provider unavailable") }
    p.install_default().map_err(|_| anyhow::anyhow!("TLS provider already selected"))?;
    Ok(())
}

#[cfg(feature = "fips")]
pub(crate) fn provider() -> crypto::CryptoProvider { crypto::aws_lc_rs::default_provider() }
#[cfg(not(feature = "fips"))]
#[allow(deprecated)]
pub(crate) fn provider() -> crypto::CryptoProvider { crypto::ring::default_provider() }
pub(crate) fn builder() -> Result<rustls::ConfigBuilder<ClientConfig, rustls::WantsVerifier>> {
    Ok(ClientConfig::builder_with_provider(provider().into()).with_safe_default_protocol_versions()?)
}

#[cfg(feature = "fips")]
fn public_client() -> Arc<ClientConfig> {
    static PUBLIC: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    PUBLIC.get_or_init(|| {
        let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let client = builder().expect("FIPS TLS versions").with_root_certificates(roots).with_no_client_auth();
        assert!(client.fips());
        Arc::new(client)
    }).clone()
}

pub fn http() -> ureq::AgentBuilder {
    let agent = ureq::AgentBuilder::new();
    // ureq 2 explicitly selects ring unless given a complete configuration.
    #[cfg(feature = "fips")]
    if HTTPS.get().is_none() { return agent.tls_config(public_client()); }
    match HTTPS.get() { Some(c) => agent.tls_config(c.clone()), None => agent }
}

/// Load the trust bundle for commands that make HTTPS requests. Local operations
/// such as stop and logs must still work when the bundle is missing.
pub fn load_config() -> Result<Config> {
    let cfg = Config::load()?;
    if !cfg.get("https.ca-file").is_empty() {
        let mut store = roots(&cfg, "https.ca-file")?;
        store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let _ = HTTPS.set(Arc::new(builder()?.with_root_certificates(store).with_no_client_auth()));
    }
    Ok(cfg)
}

pub fn providers(cfg: &Config) -> Result<()> {
    for (setting, slot) in [("sso.oidc.ca-file",&OIDC), ("sso.ldap.ca-file",&LDAP)] {
        if !cfg.get(setting).is_empty() {
            let mut store = roots(cfg, setting)?;
            if setting == "sso.oidc.ca-file" && !cfg.get("https.ca-file").is_empty() {
                store.roots.extend(roots(cfg, "https.ca-file")?.roots);
            }
            store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let _ = slot.set(Arc::new(builder()?.with_root_certificates(store).with_no_client_auth()));
        }
    }
    if let Some(c) = HTTPS.get() { let _ = OIDC.set(c.clone()); }
    #[cfg(feature = "fips")]
    OIDC.get_or_init(public_client);
    Ok(())
}

pub fn postgres(cfg: &Config) -> Result<MakeRustlsConnect> {
    let builder = builder()?;
    let client = match cfg.get("db.tls") {
        "verify" => builder.with_root_certificates(roots(cfg, "db.ca-file")?),
        "require" => builder.dangerous().with_custom_certificate_verifier(Arc::new(EncryptionOnly)),
        "off" => builder.with_root_certificates(RootCertStore::empty()),
        _ => bail!("Invalid db.tls"),
    };
    Ok(MakeRustlsConnect::new(client.with_no_client_auth()))
}

// Only for db.tls=require. Still check the handshake signatures.
#[derive(Debug)]
struct EncryptionOnly;
impl ServerCertVerifier for EncryptionOnly {
    fn verify_server_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, msg: &[u8], cert: &CertificateDer, sig: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls12_signature(msg, cert, sig, &provider().signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, msg: &[u8], cert: &CertificateDer, sig: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls13_signature(msg, cert, sig, &provider().signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider().signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(all(test, feature = "fips"))]
#[test]
fn outbound_fips() {
    install_fips().unwrap();
    assert!(crypto::CryptoProvider::get_default().unwrap().fips());
    assert!(public_client().fips());
    assert!(builder().unwrap().with_root_certificates(RootCertStore::empty()).with_no_client_auth().fips());
}
