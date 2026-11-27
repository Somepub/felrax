//! Import of TAK certificates, preferences, and packages.

mod p12;
mod package;
mod prefs;

use crate::profile::TakServerProtocol;
use p12::{P12, P12Error};
use package::Files;
use prefs::{Prefs, Target};

#[derive(Debug, Clone, Default)]
pub struct TakServerImport {
    pub name: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub protocol: Option<TakServerProtocol>,
    pub verify_name: Option<String>,
    pub callsign: Option<String>,
    pub client_certificate_pem: Option<String>,
    pub client_private_key_pem: Option<String>,
    pub ca_certificate_pem: Option<String>,
}

/// Read a TAK data package, PKCS#12 identity, or PEM certificate material.
///
/// A data package can contain more than one configured TAK stream, so the
/// result is a list. A standalone identity has no server address and leaves
/// `host` unset for the user to fill in.
pub fn import_tak_file(
    bytes: &[u8],
    filename: &str,
    password: &str,
) -> Result<Vec<TakServerImport>, String> {
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("TAK file is larger than 64 MiB".to_owned());
    }

    let extension = filename.rsplit('.').next().unwrap_or_default();
    if extension.eq_ignore_ascii_case("zip") {
        return import_data_package(bytes, password);
    }
    if extension.eq_ignore_ascii_case("p12") || extension.eq_ignore_ascii_case("pfx") {
        let identity = open_pkcs12(bytes, &[password, "atakatak", ""])?;
        let identity = extract_identity(identity)?;
        return Ok(vec![TakServerImport {
            name: identity
                .common_name
                .clone()
                .unwrap_or_else(|| filename.to_owned()),
            callsign: identity.common_name,
            client_certificate_pem: identity.certificate,
            client_private_key_pem: identity.private_key,
            ca_certificate_pem: join_pem(identity.chain),
            ..Default::default()
        }]);
    }

    let text = std::str::from_utf8(bytes).map_err(|_| "file is not valid PEM text".to_owned())?;
    let blocks = pem_blocks(text);
    let certificates = blocks
        .iter()
        .filter(|(label, _)| label == "CERTIFICATE")
        .map(|(_, pem)| pem.clone())
        .collect::<Vec<_>>();
    let private_key = blocks
        .iter()
        .find(|(label, _)| {
            matches!(
                label.as_str(),
                "PRIVATE KEY" | "RSA PRIVATE KEY" | "EC PRIVATE KEY"
            )
        })
        .map(|(_, pem)| pem.clone());
    if certificates.is_empty() && private_key.is_none() {
        return Err("file contains no certificate or private key".to_owned());
    }
    let (client_certificate_pem, ca_certificate_pem) = if private_key.is_some() {
        (join_pem(certificates), None)
    } else {
        (None, join_pem(certificates))
    };
    Ok(vec![TakServerImport {
        name: filename.to_owned(),
        client_certificate_pem,
        client_private_key_pem: private_key,
        ca_certificate_pem,
        ..Default::default()
    }])
}

fn import_data_package(bytes: &[u8], password: &str) -> Result<Vec<TakServerImport>, String> {
    let files = Files::read(bytes).map_err(|error| match error {
        package::ReadError::TooLarge => "TAK package expands beyond the 64 MiB limit".to_owned(),
        package::ReadError::NotZip => "file is not a readable ZIP data package".to_owned(),
    })?;
    let prefs = Prefs::read(&files);
    let mut imports = Vec::new();
    for index in prefs.stream_indices() {
        let Some(raw_target) = prefs.get(prefs::STREAMS, &format!("connectString{index}")) else {
            continue;
        };
        let Some((host, port, protocol)) = parse_target(raw_target) else {
            continue;
        };

        let mut ca_certificates = Vec::new();
        let mut chain_certificates = Vec::new();
        let mut client_certificate_pem = None;
        let mut client_private_key_pem = None;
        let mut callsign = prefs
            .get(prefs::APP, "locationCallsign")
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned);

        if matches!(protocol, TakServerProtocol::Ssl | TakServerProtocol::Quic) {
            if let Some((file_name, data)) = locate(&prefs, &files, index, "caLocation") {
                let passwords = passwords(&prefs, index, "caPassword", password);
                let store = open_pkcs12(data, &passwords)
                    .map_err(|error| format!("cannot read TAK trust store {file_name}: {error}"))?;
                ca_certificates.extend(store.certs.into_iter().map(|cert| cert.pem));
            }

            if let Some((file_name, data)) = locate(&prefs, &files, index, "certificateLocation") {
                let passwords = passwords(&prefs, index, "clientPassword", password);
                let identity = open_pkcs12(data, &passwords)
                    .map_err(|error| format!("cannot read TAK identity {file_name}: {error}"))?;
                let identity = extract_identity(identity)
                    .map_err(|error| format!("cannot read TAK identity {file_name}: {error}"))?;
                client_certificate_pem = identity.certificate;
                client_private_key_pem = identity.private_key;
                chain_certificates.extend(identity.chain);
                if callsign.is_none() {
                    callsign = identity.common_name;
                }
            }
        }

        if ca_certificates.is_empty() {
            ca_certificates = chain_certificates;
        }
        let description = prefs
            .get(prefs::STREAMS, &format!("description{index}"))
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(&host)
            .to_owned();
        let verify_name = if host.parse::<std::net::IpAddr>().is_ok() {
            "takserver".to_owned()
        } else {
            host.clone()
        };
        imports.push(TakServerImport {
            name: description,
            host: Some(host),
            port: Some(port),
            protocol: Some(protocol),
            verify_name: Some(verify_name),
            callsign,
            client_certificate_pem,
            client_private_key_pem,
            ca_certificate_pem: join_pem(ca_certificates),
        });
    }

    if imports.is_empty() {
        return Err("TAK data package has no usable server connection".to_owned());
    }
    Ok(imports)
}

fn parse_target(raw: &str) -> Option<(String, u16, TakServerProtocol)> {
    if let Some((scheme, rest)) = raw.trim().split_once("://") {
        let protocol = parse_protocol(scheme)?;
        let authority = rest
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
            .rsplit_once('@')
            .map_or_else(
                || rest.split(['/', '?', '#']).next().unwrap_or_default(),
                |(_, host)| host,
            );
        let (host, port) = parse_authority(authority)?;
        return Some((
            host,
            port.unwrap_or_else(|| protocol.default_port()),
            protocol,
        ));
    }

    let target = Target::parse(raw)?;
    Some((
        target
            .host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned(),
        target.port,
        target.protocol,
    ))
}

fn parse_protocol(value: &str) -> Option<TakServerProtocol> {
    match value.trim().to_ascii_lowercase().as_str() {
        "ssl" | "tls" => Some(TakServerProtocol::Ssl),
        "tcp" | "stcp" => Some(TakServerProtocol::Tcp),
        "quic" => Some(TakServerProtocol::Quic),
        _ => None,
    }
}

fn parse_authority(authority: &str) -> Option<(String, Option<u16>)> {
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, suffix) = bracketed.split_once(']')?;
        let port = suffix
            .strip_prefix(':')
            .and_then(|value| value.parse().ok());
        return (!host.is_empty()).then(|| (host.to_owned(), port));
    }
    if let Some((host, port)) = authority.rsplit_once(':')
        && let Ok(port) = port.parse()
    {
        return (!host.is_empty()).then(|| (host.to_owned(), Some(port)));
    }
    (!authority.is_empty()).then(|| (authority.to_owned(), None))
}

fn locate<'a>(
    prefs: &Prefs,
    files: &'a Files,
    index: u32,
    key: &str,
) -> Option<(String, &'a [u8])> {
    prefs
        .pick(index, key, key)
        .and_then(|location| files.find(location))
}

fn passwords(prefs: &Prefs, index: u32, key: &str, supplied: &str) -> Vec<String> {
    let preferred = prefs.pick(index, key, key).unwrap_or_default();
    let mut values = Vec::new();
    for value in [preferred, supplied, "atakatak", ""] {
        if !values.iter().any(|known| known == value) {
            values.push(value.to_owned());
        }
    }
    values
}

fn open_pkcs12(bytes: &[u8], passwords: &[impl AsRef<str>]) -> Result<P12, String> {
    let passwords = passwords
        .iter()
        .map(|password| password.as_ref().to_owned())
        .collect::<Vec<_>>();
    P12::open_with_any(bytes, &passwords).map_err(|error| match error {
        P12Error::Password => "incorrect PKCS#12 password".to_owned(),
        P12Error::Malformed(reason) => format!("invalid PKCS#12 certificate store: {reason}"),
    })
}

struct ExtractedIdentity {
    certificate: Option<String>,
    private_key: Option<String>,
    chain: Vec<String>,
    common_name: Option<String>,
}

fn extract_identity(identity: P12) -> Result<ExtractedIdentity, String> {
    let key = identity
        .keys
        .first()
        .ok_or_else(|| "PKCS#12 file contains no client private key".to_owned())?;
    let leaf_index = key
        .key_id
        .as_ref()
        .and_then(|key_id| {
            identity
                .certs
                .iter()
                .position(|certificate| certificate.key_id.as_ref() == Some(key_id))
        })
        .or_else(|| (!identity.certs.is_empty()).then_some(0))
        .ok_or_else(|| "PKCS#12 file contains no client certificate".to_owned())?;
    let leaf = &identity.certs[leaf_index];
    let chain = identity
        .certs
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != leaf_index)
        .map(|(_, certificate)| certificate.pem.clone())
        .collect();
    Ok(ExtractedIdentity {
        certificate: Some(leaf.pem.clone()),
        private_key: Some(key.pem.clone()),
        chain,
        common_name: leaf.common_name.clone(),
    })
}

fn join_pem(values: Vec<String>) -> Option<String> {
    let mut unique = Vec::new();
    for value in values {
        if !unique.contains(&value) {
            unique.push(value);
        }
    }
    (!unique.is_empty()).then(|| unique.join("\n"))
}

fn pem_blocks(text: &str) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    let mut remaining = text;
    while let Some(begin) = remaining.find("-----BEGIN ") {
        remaining = &remaining[begin..];
        let Some(label_end) = remaining["-----BEGIN ".len()..]
            .find("-----")
            .map(|end| end + "-----BEGIN ".len())
        else {
            break;
        };
        let label = &remaining["-----BEGIN ".len()..label_end];
        let end_marker = format!("-----END {label}-----");
        let Some(end) = remaining.find(&end_marker) else {
            break;
        };
        let end = end + end_marker.len();
        blocks.push((label.to_owned(), remaining[..end].to_owned()));
        remaining = &remaining[end..];
    }
    blocks
}
