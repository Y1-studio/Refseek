//! Direct LAN TLS, independent of the loopback-only Cloudflare origin.
use crate::util::*;
use base64::Engine as _;
use rustls::{
    client::danger::ServerCertVerifier,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
};
use serde::{Deserialize, Serialize};
use std::{
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::Arc,
};
pub struct LocalTls {
    pub acceptor: tokio_rustls::TlsAcceptor,
    pub fingerprint: String,
    pub certificate: PathBuf,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    address: String,
    certificate: String,
    key: String,
}
/// Read assigned IPv4 interfaces without opening a socket or changing networking.
pub fn addresses() -> Vec<Ipv4Addr> {
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetIpAddrTable(table: *mut std::ffi::c_void, size: *mut u32, order: i32) -> u32;
    }
    let mut needed = 0;
    unsafe {
        GetIpAddrTable(std::ptr::null_mut(), &mut needed, 1);
    }
    if needed < 4 || needed > 1024 * 1024 {
        return vec![];
    }
    let mut data = vec![0u32; (needed as usize).div_ceil(4)];
    if unsafe { GetIpAddrTable(data.as_mut_ptr().cast(), &mut needed, 1) } != 0 {
        return vec![];
    }
    let count = data[0] as usize;
    if 1 + count * 6 > data.len() {
        return vec![];
    }
    let mut ips = (0..count)
        .map(|n| Ipv4Addr::from(data[1 + n * 6].to_ne_bytes()))
        .filter(|ip| ip.is_private())
        .collect::<Vec<_>>();
    ips.sort();
    ips.dedup();
    ips
}
pub fn prepare(root: &Path, ip: Ipv4Addr) -> Res<LocalTls> {
    let dir = root.join("tls");
    std::fs::create_dir_all(&dir).map_err(err)?;
    crate::platform::private_acl(&dir)?;
    let name = ip.to_string().replace('.', "-");
    let path = dir.join(format!("lan-{name}.json"));
    let certificate = dir.join(format!("lan-{name}.pem"));
    let stored: Stored = if path.exists() {
        crate::platform::private_acl(&path)?;
        if std::fs::metadata(&path).map_err(err)?.len() > 65536 {
            return Err("Invalid local TLS identity".into());
        }
        read_json(&path)?
    } else {
        let mut params = rcgen::CertificateParams::new(vec![ip.to_string()]).map_err(err)?;
        let now = time::OffsetDateTime::now_utc();
        params.not_before = now - time::Duration::days(1);
        params.not_after = now + time::Duration::days(365);
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Refseek local network");
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
        params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
        let key = rcgen::KeyPair::generate().map_err(err)?;
        let cert = params.self_signed(&key).map_err(err)?;
        let stored = Stored {
            address: ip.to_string(),
            certificate: base64::engine::general_purpose::STANDARD.encode(cert.der()),
            key: base64::engine::general_purpose::STANDARD.encode(key.serialize_der()),
        };
        save_json(&path, &stored)?;
        stored
    };
    if stored.address != ip.to_string() {
        return Err("Local TLS identity belongs to another address".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(stored.certificate)
        .map_err(err)?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(stored.key)
        .map_err(err)?;
    let cert = CertificateDer::from(bytes.clone());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.clone()).map_err(err)?;
    let verifier = rustls::client::WebPkiServerVerifier::builder_with_provider(
        Arc::new(roots),
        provider.clone(),
    )
    .build()
    .map_err(err)?;
    verifier
        .verify_server_cert(
            &cert,
            &[],
            &ServerName::IpAddress(ip.into()),
            &[],
            UnixTime::now(),
        )
        .map_err(|_| {
            "Local certificate is invalid or expired; renew it before starting".to_string()
        })?;
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(err)?
        .with_no_client_auth()
        .with_single_cert(vec![cert], PrivatePkcs8KeyDer::from(key).into())
        .map_err(err)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let fingerprint = hash(&bytes)
        .as_bytes()
        .chunks(2)
        .map(|c| std::str::from_utf8(c).unwrap().to_ascii_uppercase())
        .collect::<Vec<_>>()
        .join(":");
    let pem = format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        base64::engine::general_purpose::STANDARD
            .encode(&bytes)
            .as_bytes()
            .chunks(64)
            .map(|s| std::str::from_utf8(s).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    );
    std::fs::write(&certificate, pem).map_err(err)?;
    crate::platform::private_acl(&certificate)?;
    Ok(LocalTls {
        acceptor: tokio_rustls::TlsAcceptor::from(Arc::new(config)),
        fingerprint,
        certificate,
    })
}
