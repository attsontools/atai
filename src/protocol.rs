use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const NETWORK_METHODS: [&str; 3] =
    ["network.ping", "network.ports.check", "network.dns.resolve"];

pub const NETWORK_INVALID_PARAMS: &str = "NETWORK_INVALID_PARAMS";
pub const NETWORK_PING_START_FAILED: &str = "NETWORK_PING_START_FAILED";
pub const NETWORK_PING_TIMEOUT: &str = "NETWORK_PING_TIMEOUT";
pub const NETWORK_DNS_FAILED: &str = "NETWORK_DNS_FAILED";
pub const NETWORK_REQUEST_CANCELLED: &str = "NETWORK_REQUEST_CANCELLED";
pub const NATIVE_SERVICE_METHOD_NOT_FOUND: &str = "NATIVE_SERVICE_METHOD_NOT_FOUND";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceError {
    pub code: &'static str,
    pub message: String,
}

impl ServiceError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        let message = message.into().chars().take(512).collect();
        Self { code, message }
    }

    pub fn invalid_params() -> Self {
        Self::new(NETWORK_INVALID_PARAMS, "Invalid network request parameters")
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawPingParams {
    host: String,
    count: u32,
    timeout_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PingParams {
    pub host: String,
    pub count: u32,
    pub timeout_seconds: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawPortCheckParams {
    host: String,
    ports: String,
    timeout_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortCheckParams {
    pub host: String,
    pub ports: Vec<u16>,
    pub timeout_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DnsParams {
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkRequest {
    Ping(PingParams),
    Ports(PortCheckParams),
    Dns(DnsParams),
}

pub fn parse_request(method: &str, params: Value) -> Result<NetworkRequest, ServiceError> {
    match method {
        "network.ping" => {
            let raw: RawPingParams = decode(params)?;
            validate_host(&raw.host)?;
            if !(1..=20).contains(&raw.count) || !(1..=30).contains(&raw.timeout_seconds) {
                return Err(ServiceError::invalid_params());
            }
            Ok(NetworkRequest::Ping(PingParams {
                host: raw.host,
                count: raw.count,
                timeout_seconds: raw.timeout_seconds,
            }))
        }
        "network.ports.check" => {
            let raw: RawPortCheckParams = decode(params)?;
            validate_host(&raw.host)?;
            if !(200..=15_000).contains(&raw.timeout_ms) {
                return Err(ServiceError::invalid_params());
            }
            Ok(NetworkRequest::Ports(PortCheckParams {
                host: raw.host,
                ports: parse_ports(&raw.ports)?,
                timeout_ms: raw.timeout_ms,
            }))
        }
        "network.dns.resolve" => {
            let raw: DnsParams = decode(params)?;
            validate_host(&raw.host)?;
            Ok(NetworkRequest::Dns(raw))
        }
        _ => Err(ServiceError::new(
            NATIVE_SERVICE_METHOD_NOT_FOUND,
            "Network service method not found",
        )),
    }
}

fn decode<T: for<'de> Deserialize<'de>>(params: Value) -> Result<T, ServiceError> {
    serde_json::from_value(params).map_err(|_| ServiceError::invalid_params())
}

fn validate_host(host: &str) -> Result<(), ServiceError> {
    let length = host.chars().count();
    if !(1..=253).contains(&length)
        || host.starts_with('-')
        || host
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(ServiceError::invalid_params());
    }
    Ok(())
}

fn parse_ports(spec: &str) -> Result<Vec<u16>, ServiceError> {
    if spec.is_empty() || spec.len() > 8192 {
        return Err(ServiceError::invalid_params());
    }
    let mut ports = BTreeSet::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((start, end)) = part.split_once('-') {
            let start = parse_port(start.trim())?;
            let end = parse_port(end.trim())?;
            if start > end {
                return Err(ServiceError::invalid_params());
            }
            for port in start..=end {
                ports.insert(port);
                if ports.len() > 1000 {
                    return Err(ServiceError::invalid_params());
                }
            }
        } else {
            ports.insert(parse_port(part)?);
            if ports.len() > 1000 {
                return Err(ServiceError::invalid_params());
            }
        }
    }
    if ports.is_empty() {
        return Err(ServiceError::invalid_params());
    }
    Ok(ports.into_iter().collect())
}

fn parse_port(value: &str) -> Result<u16, ServiceError> {
    let port = value
        .parse::<u16>()
        .map_err(|_| ServiceError::invalid_params())?;
    if port == 0 {
        return Err(ServiceError::invalid_params());
    }
    Ok(port)
}
