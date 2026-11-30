use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::network_protocol::{PortCheckParams, ServiceError, NETWORK_REQUEST_CANCELLED};

const MAX_CONCURRENCY: usize = 32;

pub type ConnectFuture = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;
pub type Connector = Arc<dyn Fn(String, u16, Duration) -> ConnectFuture + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PortStatus {
    Open,
    Closed,
    Timeout,
    Error,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PortCheckItem {
    pub port: u16,
    pub status: PortStatus,
    pub message: Option<String>,
    pub elapsed_ms: u128,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PortCheckResponse {
    pub host: String,
    pub results: Vec<PortCheckItem>,
}

pub async fn check_ports(request: &PortCheckParams) -> Result<PortCheckResponse, ServiceError> {
    check_ports_with_connector(request, system_connector()).await
}

pub async fn check_ports_with_connector(
    request: &PortCheckParams,
    connector: Connector,
) -> Result<PortCheckResponse, ServiceError> {
    let timeout = Duration::from_millis(u64::from(request.timeout_ms));
    let batches = request.ports.len().div_ceil(MAX_CONCURRENCY) as u64;
    let deadline = tokio::time::Instant::now() + timeout * batches as u32 + Duration::from_secs(5);
    let mut pending = request.ports.iter().copied();
    let mut tasks = JoinSet::new();
    let mut results = Vec::with_capacity(request.ports.len());
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENCY));

    loop {
        while tasks.len() < MAX_CONCURRENCY {
            let Some(port) = pending.next() else { break };
            let host = request.host.clone();
            let connector = connector.clone();
            let semaphore = semaphore.clone();
            tasks.spawn(async move {
                let _permit = semaphore
                    .acquire_owned()
                    .await
                    .expect("network port semaphore remains open");
                let start = Instant::now();
                let result = connector(host, port, timeout).await;
                let (status, message) = classify(result);
                PortCheckItem {
                    port,
                    status,
                    message,
                    elapsed_ms: start.elapsed().as_millis(),
                }
            });
        }
        if tasks.is_empty() {
            break;
        }
        match tokio::time::timeout_at(deadline, tasks.join_next()).await {
            Ok(Some(Ok(item))) => results.push(item),
            Ok(Some(Err(_))) | Ok(None) => {
                tasks.abort_all();
                return Err(cancelled());
            }
            Err(_) => {
                tasks.abort_all();
                return Err(cancelled());
            }
        }
    }
    results.sort_by_key(|item| item.port);
    Ok(PortCheckResponse {
        host: request.host.clone(),
        results,
    })
}

fn system_connector() -> Connector {
    Arc::new(|host, port, timeout| {
        Box::pin(async move {
            tokio::time::timeout(timeout, async move {
                let addresses = tokio::net::lookup_host((host.as_str(), port)).await?;
                let mut last_error = None;
                for address in addresses {
                    match TcpStream::connect(address).await {
                        Ok(_) => return Ok(()),
                        Err(error) => last_error = Some(error),
                    }
                }
                Err(last_error.unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::AddrNotAvailable, "no addresses resolved")
                }))
            })
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "connection timed out"))?
        })
    })
}

fn classify(result: io::Result<()>) -> (PortStatus, Option<String>) {
    match result {
        Ok(()) => (PortStatus::Open, None),
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
            (PortStatus::Closed, None)
        }
        Err(error)
            if error.kind() == io::ErrorKind::TimedOut
                || error.kind() == io::ErrorKind::WouldBlock =>
        {
            (PortStatus::Timeout, None)
        }
        Err(error) => (
            PortStatus::Error,
            Some(error.to_string().chars().take(512).collect()),
        ),
    }
}

fn cancelled() -> ServiceError {
    ServiceError::new(
        NETWORK_REQUEST_CANCELLED,
        "The port check request exceeded its deadline",
    )
}
