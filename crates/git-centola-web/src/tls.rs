//! Self-signed TLS identity for the coder web interface.
//!
//! The identity is a small two-level chain: a self-signed local CA and a leaf
//! certificate signed by it that carries the loopback names, the machine
//! hostname, and the configured bind address. Both are generated on first use
//! and stored in the Centola config directory so browsers keep seeing the same
//! certificate across restarts.

use std::fs;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::sync::Mutex;

use crate::bridge::WebError;
use crate::config::{WebBindConfig, local_host_names};

const CERT_FILE: &str = "web-leaf.der";
const CA_FILE: &str = "web-ca.der";
const KEY_FILE: &str = "web-key.der";
const NAMES_FILE: &str = "web-names.txt";

const VALID_BEFORE_SKEW: i64 = 24 * 60 * 60;
const VALID_FOR: i64 = 10 * 365 * 24 * 60 * 60;

const OID_EC_PUBLIC_KEY: [u8; 7] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const OID_PRIME256V1: [u8; 8] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const OID_ECDSA_WITH_SHA256: [u8; 8] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const OID_COMMON_NAME: [u8; 3] = [0x55, 0x04, 0x03];
const OID_BASIC_CONSTRAINTS: [u8; 3] = [0x55, 0x1d, 0x13];
const OID_KEY_USAGE: [u8; 3] = [0x55, 0x1d, 0x0f];
const OID_EXT_KEY_USAGE: [u8; 3] = [0x55, 0x1d, 0x25];
const OID_SUBJECT_ALT_NAME: [u8; 3] = [0x55, 0x1d, 0x11];
const OID_SUBJECT_KEY_ID: [u8; 3] = [0x55, 0x1d, 0x0e];
const OID_AUTHORITY_KEY_ID: [u8; 3] = [0x55, 0x1d, 0x23];
const OID_SERVER_AUTH: [u8; 8] = [0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];

#[derive(Debug, Clone)]
pub(crate) struct Identity {
    pub cert_der: Vec<u8>,
    pub ca_der: Vec<u8>,
    pub key_der: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum San {
    Dns(String),
    Ip(IpAddr),
}

impl San {
    fn tag_line(&self) -> String {
        match self {
            Self::Dns(name) => format!("dns:{name}"),
            Self::Ip(ip) => format!("ip:{ip}"),
        }
    }
}

fn certificate_names(config: WebBindConfig) -> Vec<San> {
    let mut names = vec![San::Dns("localhost".to_owned())];
    for host in local_host_names() {
        names.push(San::Dns(host));
    }
    names.push(San::Ip(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)));
    names.push(San::Ip(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)));
    if !config.bind_ip.is_unspecified() {
        names.push(San::Ip(config.bind_ip));
    }
    let mut unique: Vec<San> = Vec::new();
    for name in names {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }
    unique
}

fn names_text(names: &[San]) -> String {
    let mut lines: Vec<String> = names.iter().map(San::tag_line).collect();
    lines.push(String::new());
    lines.join("\n")
}

/// Serializes certificate generation so concurrent starts in one process share
/// the same identity instead of overwriting each other's files.
static CERT_LOCK: Mutex<()> = Mutex::new(());

/// Load the persisted identity for `config`, regenerating it when the stored
/// files are missing, unreadable, or were issued for a different set of names.
pub(crate) fn load_or_generate(dir: &Path, config: WebBindConfig) -> Result<Identity, WebError> {
    let _guard = CERT_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let names = certificate_names(config);
    let expected = names_text(&names);
    if fs::read_to_string(dir.join(NAMES_FILE)).ok().as_deref() == Some(expected.as_str())
        && let Ok(identity) = load(dir)
    {
        return Ok(identity);
    }
    let identity = generate(&names)?;
    fs::create_dir_all(dir).map_err(|error| {
        WebError::Io(format!(
            "cannot create the web certificate directory {}: {error}",
            dir.display()
        ))
    })?;
    write_file(&dir.join(CERT_FILE), &identity.cert_der, false)?;
    write_file(&dir.join(CA_FILE), &identity.ca_der, false)?;
    write_file(&dir.join(KEY_FILE), &identity.key_der, true)?;
    write_file(&dir.join(NAMES_FILE), expected.as_bytes(), false)?;
    Ok(identity)
}

fn write_file(path: &Path, bytes: &[u8], private: bool) -> Result<(), WebError> {
    fs::write(path, bytes)
        .map_err(|error| WebError::Io(format!("cannot write {}: {error}", path.display())))?;
    if private {
        restrict_permissions(path)?;
    }
    Ok(())
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> Result<(), WebError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| WebError::Io(format!("cannot restrict {}: {error}", path.display())))
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> Result<(), WebError> {
    Ok(())
}

fn load(dir: &Path) -> Result<Identity, WebError> {
    let read = |name: &str| {
        fs::read(dir.join(name))
            .map_err(|error| WebError::Io(format!("cannot read {name}: {error}")))
    };
    let identity = Identity {
        cert_der: read(CERT_FILE)?,
        ca_der: read(CA_FILE)?,
        key_der: read(KEY_FILE)?,
    };
    server_config(&identity)?;
    Ok(identity)
}

/// Build the rustls server configuration serving the self-signed chain.
pub(crate) fn server_config(identity: &Identity) -> Result<Arc<ServerConfig>, WebError> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let chain = vec![
        CertificateDer::from(identity.cert_der.clone()),
        CertificateDer::from(identity.ca_der.clone()),
    ];
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key_der.clone()));
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| WebError::Io(format!("cannot configure TLS versions: {error}")))?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|error| WebError::Io(format!("cannot configure TLS certificate: {error}")))?;
    Ok(Arc::new(config))
}

fn generate(names: &[San]) -> Result<Identity, WebError> {
    let now = now_unix();
    let not_before = now - VALID_BEFORE_SKEW;
    let not_after = now + VALID_FOR;

    let (ca_key, _ca_key_der, ca_pub) = new_key()?;
    let ca_id = key_identifier(&ca_pub);
    let ca_cn = format!(
        "Centola Coder Local CA ({})",
        local_host_names()
            .into_iter()
            .next()
            .unwrap_or_else(|| "local".to_owned())
    );
    let ca_extensions = vec![
        der_extension(&OID_BASIC_CONSTRAINTS, true, &der_seq(&[der_bool(true)])),
        der_extension(&OID_KEY_USAGE, true, &der_bit_string(&[0x06], 1)),
        der_extension(&OID_SUBJECT_KEY_ID, false, &der_octet_string(&ca_id)),
        der_extension(&OID_AUTHORITY_KEY_ID, false, &der_auth_key_id(&ca_id)),
    ];
    let ca_der = issue_cert(
        &ca_key,
        &ca_pub,
        &ca_cn,
        &ca_cn,
        not_before,
        not_after,
        &ca_extensions,
    )?;

    let (_leaf_key, leaf_key_der, leaf_pub) = new_key()?;
    let leaf_id = key_identifier(&leaf_pub);
    let leaf_extensions = vec![
        der_extension(&OID_BASIC_CONSTRAINTS, true, &der_seq(&[])),
        der_extension(&OID_KEY_USAGE, true, &der_bit_string(&[0x80], 7)),
        der_extension(
            &OID_EXT_KEY_USAGE,
            false,
            &der_seq(&[der_oid(&OID_SERVER_AUTH)]),
        ),
        der_extension(&OID_SUBJECT_KEY_ID, false, &der_octet_string(&leaf_id)),
        der_extension(&OID_AUTHORITY_KEY_ID, false, &der_auth_key_id(&ca_id)),
        der_extension(&OID_SUBJECT_ALT_NAME, false, &der_san(names)),
    ];
    let leaf_der = issue_cert(
        &ca_key,
        &leaf_pub,
        "Centola Coder Web",
        &ca_cn,
        not_before,
        not_after,
        &leaf_extensions,
    )?;

    Ok(Identity {
        cert_der: leaf_der,
        ca_der,
        key_der: leaf_key_der,
    })
}

fn new_key() -> Result<(EcdsaKeyPair, Vec<u8>, Vec<u8>), WebError> {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
        .map_err(|_| WebError::Io("cannot generate a TLS key".to_owned()))?;
    let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref())
        .map_err(|_| WebError::Io("cannot load the generated TLS key".to_owned()))?;
    let public = key.public_key().as_ref().to_vec();
    Ok((key, pkcs8.as_ref().to_vec(), public))
}

fn issue_cert(
    signer: &EcdsaKeyPair,
    subject_public: &[u8],
    subject_cn: &str,
    issuer_cn: &str,
    not_before: i64,
    not_after: i64,
    extensions: &[Vec<u8>],
) -> Result<Vec<u8>, WebError> {
    let algorithm = der_seq(&[der_oid(&OID_ECDSA_WITH_SHA256)]);
    let spki = der_seq(&[
        der_seq(&[der_oid(&OID_EC_PUBLIC_KEY), der_oid(&OID_PRIME256V1)]),
        der_bit_string(subject_public, 0),
    ]);
    let tbs = der_seq(&[
        der_explicit(0, &der_integer(&[2])),
        der_integer(&serial_number()),
        algorithm.clone(),
        der_name(issuer_cn),
        der_seq(&[der_utc_time(not_before), der_utc_time(not_after)]),
        der_name(subject_cn),
        spki,
        der_explicit(3, &der_seq(extensions)),
    ]);
    let rng = SystemRandom::new();
    let signature = signer
        .sign(&rng, &tbs)
        .map_err(|_| WebError::Io("cannot sign the web certificate".to_owned()))?;
    Ok(der_seq(&[
        tbs,
        algorithm,
        der_bit_string(signature.as_ref(), 0),
    ]))
}

fn serial_number() -> Vec<u8> {
    let mut bytes = [0u8; 16];
    let _ = getrandom::getrandom(&mut bytes);
    bytes[0] &= 0x7f;
    bytes[15] |= 0x01;
    bytes.to_vec()
}

fn key_identifier(public: &[u8]) -> Vec<u8> {
    digest(&SHA256, public).as_ref()[..20].to_vec()
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

// --- minimal DER encoding -------------------------------------------------

fn der_len(len: usize) -> Vec<u8> {
    if len < 0x80 {
        return vec![len as u8];
    }
    let bytes = len.to_be_bytes();
    let start = bytes.iter().position(|byte| *byte != 0).unwrap_or(7);
    let significant = &bytes[start..];
    let mut out = vec![0x80 | significant.len() as u8];
    out.extend_from_slice(significant);
    out
}

fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&der_len(content.len()));
    out.extend_from_slice(content);
    out
}

fn der_concat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    der_tlv(0x30, &der_concat(parts))
}

fn der_set(parts: &[Vec<u8>]) -> Vec<u8> {
    der_tlv(0x31, &der_concat(parts))
}

fn der_explicit(tag: u8, inner: &[u8]) -> Vec<u8> {
    der_tlv(0xa0 | tag, inner)
}

fn der_oid(oid: &[u8]) -> Vec<u8> {
    der_tlv(0x06, oid)
}

fn der_octet_string(bytes: &[u8]) -> Vec<u8> {
    der_tlv(0x04, bytes)
}

fn der_bool(value: bool) -> Vec<u8> {
    der_tlv(0x01, &[if value { 0xff } else { 0x00 }])
}

fn der_integer(bytes: &[u8]) -> Vec<u8> {
    let trimmed: &[u8] = match bytes.iter().position(|byte| *byte != 0) {
        Some(start) => &bytes[start..],
        None => &[],
    };
    let content = if trimmed.is_empty() {
        vec![0]
    } else if trimmed[0] & 0x80 != 0 {
        let mut out = vec![0];
        out.extend_from_slice(trimmed);
        out
    } else {
        trimmed.to_vec()
    };
    der_tlv(0x02, &content)
}

fn der_bit_string(bytes: &[u8], unused_bits: u8) -> Vec<u8> {
    let mut content = Vec::with_capacity(bytes.len() + 1);
    content.push(unused_bits);
    content.extend_from_slice(bytes);
    der_tlv(0x03, &content)
}

fn der_utf8(text: &str) -> Vec<u8> {
    der_tlv(0x0c, text.as_bytes())
}

fn der_name(common_name: &str) -> Vec<u8> {
    der_seq(&[der_set(&[der_seq(&[
        der_oid(&OID_COMMON_NAME),
        der_utf8(common_name),
    ])])])
}

fn der_utc_time(unix_seconds: i64) -> Vec<u8> {
    let days = unix_seconds.div_euclid(86_400);
    let seconds = unix_seconds.rem_euclid(86_400);
    let (hour, minute, second) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    let text = format!(
        "{:02}{month:02}{day:02}{hour:02}{minute:02}{second:02}Z",
        year.rem_euclid(100)
    );
    der_tlv(0x17, text.as_bytes())
}

fn der_extension(oid: &[u8], critical: bool, value: &[u8]) -> Vec<u8> {
    let mut parts = vec![der_oid(oid)];
    if critical {
        parts.push(der_bool(true));
    }
    parts.push(der_octet_string(value));
    der_seq(&parts)
}

fn der_auth_key_id(key_id: &[u8]) -> Vec<u8> {
    der_seq(&[der_tlv(0x80, key_id)])
}

fn der_san(names: &[San]) -> Vec<u8> {
    let mut parts = Vec::new();
    for name in names {
        match name {
            San::Dns(host) => parts.push(der_tlv(0x82, host.as_bytes())),
            San::Ip(ip) => {
                let bytes = match ip {
                    IpAddr::V4(ip) => ip.octets().to_vec(),
                    IpAddr::V6(ip) => ip.octets().to_vec(),
                };
                parts.push(der_tlv(0x87, &bytes));
            }
        }
    }
    der_seq(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn config(ip: IpAddr, port: u16) -> WebBindConfig {
        WebBindConfig { bind_ip: ip, port }
    }

    #[test]
    fn generates_a_loadable_self_signed_chain() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bind = config(IpAddr::V4(Ipv4Addr::LOCALHOST), 7070);
        let identity = load_or_generate(dir.path(), bind).expect("identity");
        assert!(!identity.cert_der.is_empty());
        assert!(!identity.ca_der.is_empty());
        assert!(server_config(&identity).is_ok());

        // A second call reuses the stored certificate instead of regenerating.
        let again = load_or_generate(dir.path(), bind).expect("identity");
        assert_eq!(again.cert_der, identity.cert_der);

        // Changing the bind address updates the certificate names.
        let lan = config(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5)), 7070);
        let moved = load_or_generate(dir.path(), lan).expect("identity");
        assert_ne!(moved.cert_der, identity.cert_der);
    }

    #[test]
    fn utc_times_encode_the_epoch_and_a_later_date() {
        let epoch = der_utc_time(0);
        assert_eq!(
            epoch,
            vec![
                0x17, 13, b'7', b'0', b'0', b'1', b'0', b'1', b'0', b'0', b'0', b'0', b'0', b'0',
                b'Z'
            ]
        );
        let later = der_utc_time(1_800_000_000);
        assert_eq!(&later[..2], &[0x17, 13]);
        assert!(later.ends_with(b"Z"));
    }
}
