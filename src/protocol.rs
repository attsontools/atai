use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const APP_ID: &str = "com.attson.network";
pub const HOST_API: &str = "2.0.0";
pub const DATA_API: &str = "1.0.0";
pub const SERVICE_API: &str = "1.0.0";

pub const NETWORK_METHODS: [&str; 3] =
    ["network.ping", "network.ports.check", "network.dns.resolve"];

pub const NETWORK_INVALID_PARAMS: &str = "NETWORK_INVALID_PARAMS";
pub const NETWORK_PING_START_FAILED: &str = "NETWORK_PING_START_FAILED";
pub const NETWORK_PING_TIMEOUT: &str = "NETWORK_PING_TIMEOUT";
pub const NETWORK_DNS_FAILED: &str = "NETWORK_DNS_FAILED";
pub const NETWORK_REQUEST_CANCELLED: &str = "NETWORK_REQUEST_CANCELLED";
pub const NATIVE_SERVICE_METHOD_NOT_FOUND: &str = "NATIVE_SERVICE_METHOD_NOT_FOUND";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HandshakeRequest {
    pub protocol_version: u32,
    pub app_id: String,
    pub client_id: String,
    pub request_id: String,
    pub host_api: String,
    pub data_api: String,
    pub service_api: String,
    pub data_directory: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceCapabilities {
    pub network_diagnostics: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceHandshakeResponse {
    pub protocol_version: u32,
    pub request_id: String,
    pub app_id: String,
    pub host_api: String,
    pub data_api: String,
    pub service_api: String,
    pub schema_version: u32,
    pub migration_state: String,
    pub lease_state: String,
    pub capabilities: ServiceCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum ServiceHandshake {
    #[serde(rename = "request")]
    Request(HandshakeRequest),
    #[serde(rename = "response")]
    Response(ServiceHandshakeResponse),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ErrorEnvelope {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

impl From<ServiceError> for ErrorEnvelope {
    fn from(error: ServiceError) -> Self {
        Self {
            code: error.code.into(),
            message: error.message,
            retryable: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum ServiceReply {
    #[serde(rename = "handshake")]
    Handshake(ServiceHandshakeResponse),
    #[serde(rename = "error")]
    Error {
        #[serde(rename = "requestId")]
        request_id: String,
        error: ErrorEnvelope,
    },
    #[serde(rename = "response")]
    Response {
        #[serde(rename = "requestId")]
        request_id: String,
        result: Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum ServiceRequest {
    #[serde(rename = "request")]
    Request {
        #[serde(rename = "requestId")]
        request_id: String,
        method: String,
        #[serde(default)]
        params: Value,
    },
}

pub fn negotiate(
    request: &HandshakeRequest,
    expected_token: &str,
    expected_data_directory: &str,
) -> Result<ServiceHandshakeResponse, ServiceError> {
    if request.protocol_version != 1
        || request.app_id != APP_ID
        || request.client_id.trim().is_empty()
        || request.request_id.trim().is_empty()
        || request.data_directory != expected_data_directory
    {
        return Err(ServiceError::new(
            "NETWORK_SERVICE_REQUEST_INVALID",
            "Service handshake request is invalid",
        ));
    }
    if request.token != expected_token {
        return Err(ServiceError::new(
            "NETWORK_SERVICE_AUTH_FAILED",
            "Service authentication failed",
        ));
    }
    if !compatible(&request.host_api, HOST_API)
        || !compatible(&request.data_api, DATA_API)
        || !compatible(&request.service_api, SERVICE_API)
    {
        return Err(ServiceError::new(
            "NETWORK_SERVICE_VERSION_UNSUPPORTED",
            "Client and service API versions are incompatible",
        ));
    }
    Ok(ServiceHandshakeResponse {
        protocol_version: 1,
        request_id: request.request_id.clone(),
        app_id: APP_ID.into(),
        host_api: HOST_API.into(),
        data_api: DATA_API.into(),
        service_api: SERVICE_API.into(),
        schema_version: 1,
        migration_state: "ready".into(),
        lease_state: "owner".into(),
        capabilities: ServiceCapabilities {
            network_diagnostics: true,
        },
    })
}

fn compatible(requested: &str, current: &str) -> bool {
    if requested == current {
        return true;
    }
    let Some((major, _)) = current.split_once('.') else {
        return false;
    };
    requested == format!("{major}.x")
}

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

impl std::fmt::Display for ServiceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ServiceError {}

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
