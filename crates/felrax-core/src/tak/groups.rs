use crate::profile::{
    TakServer, TakServerContact, TakServerGroup, TakServerMission, TakServerMissionContent,
};
use reqwest::{Certificate, Identity, blocking::Client};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Read, net::ToSocketAddrs, time::Duration};

const GROUPS_PATH: &str = "/Marti/api/groups/all";
const ACTIVE_GROUPS_PATH: &str = "/Marti/api/groups/active";
const CONTACTS_PATH: &str = "/Marti/api/contacts/all?sortBy=CALLSIGN&direction=ASCENDING";
const CLIENT_ENDPOINTS_PATH: &str = "/Marti/api/clientEndPoints";
const MISSIONS_PATH: &str = "/Marti/api/missions?passwordProtected=false&defaultRole=false";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;

pub(crate) fn query_server_groups(server: &TakServer) -> Result<Vec<TakServerGroup>, String> {
    let (client, base_url) = api_client(server)?;
    let body = get_body(&client, &format!("{base_url}{GROUPS_PATH}"), "groups")?;
    parse_groups(&body)
}

pub(crate) fn set_server_groups(
    server: &TakServer,
    groups: &[TakServerGroup],
) -> Result<(), String> {
    let (client, base_url) = api_client(server)?;
    let mut entries = Vec::new();
    for group in groups {
        if group.inbound {
            entries.push(group_update(group, "IN", group.active_inbound));
        }
        if group.outbound {
            entries.push(group_update(group, "OUT", group.active_outbound));
        }
    }
    let response = client
        .put(format!("{base_url}{ACTIVE_GROUPS_PATH}"))
        .json(&entries)
        .send()
        .map_err(|error| format!("TAK Server group update failed: {error}"))?;
    let status = response.status();
    let body = read_response(response, "group update")?;
    if !status.is_success() {
        return Err(response_error("group update", status, &body));
    }
    Ok(())
}

pub(crate) fn query_server_contacts(server: &TakServer) -> Result<Vec<TakServerContact>, String> {
    let (client, base_url) = api_client(server)?;
    let body = get_body(&client, &format!("{base_url}{CONTACTS_PATH}"), "contacts")?;
    parse_contacts(&body)
}

pub(crate) fn query_server_group_contacts(
    server: &TakServer,
    groups: &[TakServerGroup],
) -> Result<Vec<TakServerContact>, String> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let (client, base_url) = api_client(server)?;
    let group_query = groups
        .iter()
        .map(|group| format!("group={}", encode_path_segment(&group.name)))
        .collect::<Vec<_>>()
        .join("&");
    let body = get_body(
        &client,
        &format!("{base_url}{CLIENT_ENDPOINTS_PATH}?{group_query}"),
        "group contacts",
    )?;
    parse_contacts(&body)
}

pub(crate) fn query_server_missions(server: &TakServer) -> Result<Vec<TakServerMission>, String> {
    let (client, base_url) = api_client(server)?;
    let body = get_body(&client, &format!("{base_url}{MISSIONS_PATH}"), "missions")?;
    parse_missions(&body)
}

pub(crate) fn query_mission_cot(server: &TakServer, mission_name: &str) -> Result<String, String> {
    let (client, base_url) = api_client(server)?;
    let mission = encode_path_segment(mission_name);
    let url = format!("{base_url}/Marti/api/missions/{mission}/cot");
    get_body(&client, &url, "mission CoT")
}

pub(crate) fn query_mission_contents(
    server: &TakServer,
    mission_name: &str,
) -> Result<Vec<TakServerMissionContent>, String> {
    let (client, base_url) = api_client(server)?;
    let mission = encode_path_segment(mission_name);
    let url = format!("{base_url}/Marti/api/missions/{mission}/contents");
    let body = get_body(&client, &url, "mission contents")?;
    parse_mission_contents(&body)
}

pub(crate) fn download_mission_file(server: &TakServer, hash: &str) -> Result<Vec<u8>, String> {
    let (client, base_url) = api_client(server)?;
    let hash = encode_path_segment(hash);
    let url = format!("{base_url}/Marti/api/files/{hash}");
    let response = client
        .get(&url)
        .send()
        .map_err(|error| format!("TAK Server file download failed: {error}"))?;
    let status = response.status();
    let body = read_response_limited(response, "file download", MAX_FILE_BYTES)?;
    if !status.is_success() {
        return Err(response_error("file download", status, &body));
    }
    Ok(body)
}

fn api_client(server: &TakServer) -> Result<(Client, String), String> {
    if server.api_port == 0 {
        return Err("TAK Server API port must be greater than zero".to_owned());
    }

    let host = server
        .host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    let verify_name = server
        .verify_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(host)
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if host.is_empty() || verify_name.is_empty() {
        return Err("TAK Server address or TLS certificate name is empty".to_owned());
    }

    let address = (host, server.api_port)
        .to_socket_addrs()
        .map_err(|error| format!("resolve TAK Server API: {error}"))?
        .next()
        .ok_or_else(|| "TAK Server API address resolved to no IPs".to_owned())?;

    let mut builder = Client::builder()
        .use_rustls_tls()
        .tls_built_in_root_certs(false)
        .timeout(REQUEST_TIMEOUT);
    if verify_name.parse::<std::net::IpAddr>().is_err() {
        builder = builder.resolve(verify_name, address);
    }

    let imported = legacy_import(server);
    let ca_pem = server
        .ca_certificate_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.ca_certificate_pem.as_deref())
        .ok_or_else(|| "TAK Server CA certificate is required for the Marti API".to_owned())?;
    let roots = Certificate::from_pem_bundle(ca_pem.as_bytes())
        .map_err(|error| format!("parse TAK Server CA certificates: {error}"))?;
    if roots.is_empty() {
        return Err("TAK Server CA bundle contains no certificates".to_owned());
    }
    for root in roots {
        builder = builder.add_root_certificate(root);
    }

    let certificate = server
        .client_certificate_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.client_certificate_pem.as_deref());
    let private_key = server
        .client_private_key_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.client_private_key_pem.as_deref());
    match (certificate, private_key) {
        (Some(certificate), Some(private_key)) => {
            let identity = format!("{}\n{}\n", certificate.trim(), private_key.trim());
            let identity = Identity::from_pem(identity.as_bytes())
                .map_err(|error| format!("parse TAK client identity: {error}"))?;
            builder = builder.identity(identity);
        }
        (Some(_), None) => return Err("TAK client certificate has no private key".to_owned()),
        (None, Some(_)) => return Err("TAK client private key has no certificate".to_owned()),
        (None, None) => {}
    }

    let url_host = if verify_name.contains(':') {
        format!("[{verify_name}]")
    } else {
        verify_name.to_owned()
    };
    let client = builder
        .build()
        .map_err(|error| format!("build TAK Server API client: {error}"))?;
    Ok((client, format!("https://{url_host}:{}", server.api_port)))
}

fn get_body(client: &Client, url: &str, operation: &str) -> Result<String, String> {
    let response = client
        .get(url)
        .send()
        .map_err(|error| format!("TAK Server {operation} request failed: {error}"))?;
    let status = response.status();
    let body = read_response(response, operation)?;
    if !status.is_success() {
        return Err(response_error(operation, status, &body));
    }
    String::from_utf8(body)
        .map_err(|error| format!("TAK Server {operation} response is not UTF-8: {error}"))
}

fn read_response(
    response: reqwest::blocking::Response,
    operation: &str,
) -> Result<Vec<u8>, String> {
    read_response_limited(response, operation, MAX_RESPONSE_BYTES)
}

fn read_response_limited(
    mut response: reqwest::blocking::Response,
    operation: &str,
    maximum: usize,
) -> Result<Vec<u8>, String> {
    if response
        .content_length()
        .is_some_and(|length| length > maximum as u64)
    {
        return Err(format!(
            "TAK Server {operation} response exceeded {} MiB",
            maximum / (1024 * 1024)
        ));
    }
    let mut body = Vec::new();
    response
        .by_ref()
        .take(maximum as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|error| format!("read TAK Server {operation} response: {error}"))?;
    if body.len() > maximum {
        return Err(format!(
            "TAK Server {operation} response exceeded {} MiB",
            maximum / (1024 * 1024)
        ));
    }
    Ok(body)
}

fn response_error(operation: &str, status: reqwest::StatusCode, body: &[u8]) -> String {
    let excerpt: String = String::from_utf8_lossy(body).chars().take(200).collect();
    format!("TAK Server {operation} returned {status}: {excerpt}")
}

fn legacy_import(server: &TakServer) -> Option<crate::tak::TakServerImport> {
    server
        .certificate_package
        .as_deref()
        .and_then(|package| {
            crate::tak::import_tak_file(
                package,
                server
                    .certificate_package_name
                    .as_deref()
                    .unwrap_or("certificate.zip"),
                "atakatak",
            )
            .ok()
        })
        .and_then(|imports| imports.into_iter().next())
}

fn group_update(group: &TakServerGroup, direction: &str, active: bool) -> Value {
    let mut value = json!({
        "name": group.name,
        "direction": direction,
        "active": active,
    });
    let object = value.as_object_mut().expect("json object");
    if let Some(value) = &group.distinguished_name {
        object.insert("distinguishedName".to_owned(), json!(value));
    }
    if let Some(value) = &group.created {
        object.insert("created".to_owned(), json!(value));
    }
    if let Some(value) = &group.group_type {
        object.insert("type".to_owned(), json!(value));
    }
    if let Some(value) = group.bitpos {
        object.insert("bitpos".to_owned(), json!(value));
    }
    if let Some(value) = &group.description {
        object.insert("description".to_owned(), json!(value));
    }
    value
}

fn parse_groups(body: &str) -> Result<Vec<TakServerGroup>, String> {
    let json: Value = serde_json::from_str(body)
        .map_err(|error| format!("TAK Server groups endpoint did not return JSON: {error}"))?;
    let data = json
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "TAK Server groups JSON has no data array".to_owned())?;

    let mut merged: BTreeMap<String, TakServerGroup> = BTreeMap::new();
    for entry in data {
        let Some(name) = entry.get("name").and_then(Value::as_str) else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let direction = entry
            .get("direction")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_uppercase();
        let active = entry
            .get("active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let group = merged
            .entry(name.to_owned())
            .or_insert_with(|| TakServerGroup {
                name: name.to_owned(),
                inbound: false,
                outbound: false,
                active_inbound: false,
                active_outbound: false,
                active: false,
                distinguished_name: None,
                created: None,
                group_type: None,
                bitpos: None,
                description: None,
                members: Vec::new(),
                members_checked: false,
                members_error: None,
            });
        match direction.as_str() {
            "IN" => {
                group.inbound = true;
                group.active_inbound |= active;
            }
            "OUT" => {
                group.outbound = true;
                group.active_outbound |= active;
            }
            _ => {
                group.inbound = true;
                group.outbound = true;
                group.active_inbound |= active;
                group.active_outbound |= active;
            }
        }
        group.distinguished_name = group.distinguished_name.take().or_else(|| {
            entry
                .get("distinguishedName")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
        group.created = group.created.take().or_else(|| {
            entry
                .get("created")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
        group.group_type = group
            .group_type
            .take()
            .or_else(|| entry.get("type").and_then(Value::as_str).map(str::to_owned));
        group.bitpos = group.bitpos.or_else(|| {
            entry
                .get("bitpos")
                .and_then(Value::as_i64)
                .and_then(|value| i32::try_from(value).ok())
        });
        group.description = group.description.take().or_else(|| {
            entry
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    }
    for group in merged.values_mut() {
        group.active = group.active_inbound || group.active_outbound;
    }
    Ok(merged.into_values().collect())
}

fn parse_contacts(body: &str) -> Result<Vec<TakServerContact>, String> {
    let json: Value = serde_json::from_str(body)
        .map_err(|error| format!("TAK Server contacts endpoint did not return JSON: {error}"))?;
    let data = json
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "TAK Server contacts JSON has no data array".to_owned())?;
    let mut contacts = data
        .iter()
        .filter_map(|entry| {
            let uid = entry.get("uid")?.as_str()?.trim();
            if uid.is_empty() {
                return None;
            }
            Some(TakServerContact {
                uid: uid.to_owned(),
                callsign: entry
                    .get("callsign")
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or(uid)
                    .to_owned(),
                last_status: entry
                    .get("lastStatus")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                last_event_time: entry
                    .get("lastEventTime")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                platform: entry
                    .get("platform")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                version: entry
                    .get("version")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                device_type: entry
                    .get("deviceType")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                groups: entry
                    .get("groups")
                    .and_then(Value::as_array)
                    .map(|groups| {
                        groups
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();
    contacts.sort_by(|a, b| {
        a.callsign
            .to_ascii_lowercase()
            .cmp(&b.callsign.to_ascii_lowercase())
    });
    Ok(contacts)
}

fn parse_missions(body: &str) -> Result<Vec<TakServerMission>, String> {
    let json: Value = serde_json::from_str(body)
        .map_err(|error| format!("TAK Server missions endpoint did not return JSON: {error}"))?;
    let data = json
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "TAK Server missions JSON has no data array".to_owned())?;
    let mut missions = data
        .iter()
        .filter_map(|entry| {
            let metadata = entry.get("mission").unwrap_or(entry);
            let name = metadata.get("name")?.as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            Some(TakServerMission {
                name: name.to_owned(),
                description: metadata
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                guid: metadata
                    .get("guid")
                    .or_else(|| metadata.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                last_edited: metadata
                    .get("lastEdited")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
        })
        .collect::<Vec<_>>();
    missions.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    Ok(missions)
}

fn parse_mission_contents(body: &str) -> Result<Vec<TakServerMissionContent>, String> {
    let json: Value = serde_json::from_str(body)
        .map_err(|error| format!("TAK Server mission contents did not return JSON: {error}"))?;
    let data = json
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "TAK Server mission contents JSON has no data array".to_owned())?;
    let mut files = data
        .iter()
        .filter_map(|entry| {
            let hash = entry
                .get("hash")
                .or_else(|| entry.get("contentHash"))
                .or_else(|| entry.get("fileHash"))
                .and_then(Value::as_str)?
                .trim();
            if hash.is_empty() {
                return None;
            }
            let name = entry
                .get("filename")
                .or_else(|| entry.get("name"))
                .or_else(|| entry.get("uid"))
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(hash)
                .to_owned();
            Some(TakServerMissionContent {
                name,
                hash: hash.to_owned(),
                size: entry
                    .get("size")
                    .or_else(|| entry.get("contentLength"))
                    .and_then(Value::as_u64),
                mime_type: entry
                    .get("mimeType")
                    .or_else(|| entry.get("contentType"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
        })
        .collect::<Vec<_>>();
    files.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    Ok(files)
}

fn encode_path_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}
