use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;

use crate::diagnostics::ping::{PingRunner, SystemPingRunner};
use crate::diagnostics::{dns, ping, port};
use crate::network_protocol::{
    parse_request, NetworkRequest, ServiceError, NETWORK_INVALID_PARAMS,
};

pub struct NetworkService {
    ping_runner: Arc<dyn PingRunner>,
}

impl NetworkService {
    pub fn new() -> Self {
        Self {
            ping_runner: Arc::new(SystemPingRunner),
        }
    }

    pub fn with_ping_runner(ping_runner: Arc<dyn PingRunner>) -> Self {
        Self { ping_runner }
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value, ServiceError> {
        let response = match parse_request(method, params)? {
            NetworkRequest::Ping(request) => {
                ping::run_ping_with_runner(&request, self.ping_runner.as_ref(), current_platform())
                    .await
                    .and_then(to_value)
            }
            NetworkRequest::Ports(request) => port::check_ports(&request).await.and_then(to_value),
            NetworkRequest::Dns(request) => dns::resolve(&request).await.and_then(to_value),
        }?;
        Ok(response)
    }
}

impl Default for NetworkService {
    fn default() -> Self {
        Self::new()
    }
}

fn to_value<T: Serialize>(value: T) -> Result<Value, ServiceError> {
    serde_json::to_value(value).map_err(|_| {
        ServiceError::new(
            NETWORK_INVALID_PARAMS,
            "Unable to serialize network response",
        )
    })
}

fn current_platform() -> ping::PingPlatform {
    #[cfg(target_os = "windows")]
    return ping::PingPlatform::Windows;
    #[cfg(target_os = "macos")]
    return ping::PingPlatform::Macos;
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    return ping::PingPlatform::Linux;
}

pub use crate::network_protocol::ServiceError as NetworkServiceError;
