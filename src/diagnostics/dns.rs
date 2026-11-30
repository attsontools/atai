use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, ToSocketAddrs};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::network_protocol::{DnsParams, ServiceError, NETWORK_DNS_FAILED};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DnsResponse {
    pub v4: Vec<String>,
    pub v6: Vec<String>,
}

pub async fn resolve(request: &DnsParams) -> Result<DnsResponse, ServiceError> {
    resolve_with(request, |host| {
        format!("{host}:0")
            .to_socket_addrs()
            .map(|addresses| addresses.map(|address| address.ip()).collect())
    })
    .await
}

pub async fn resolve_with<R>(request: &DnsParams, resolver: R) -> Result<DnsResponse, ServiceError>
where
    R: FnOnce(String) -> io::Result<Vec<IpAddr>> + Send + 'static,
{
    let host = request.host.clone();
    let task = tokio::task::spawn_blocking(move || resolver(host));
    let addresses = tokio::time::timeout(Duration::from_secs(30), task)
        .await
        .map_err(|_| dns_error())?
        .map_err(|_| dns_error())?
        .map_err(|_| dns_error())?;
    let mut v4 = BTreeSet::new();
    let mut v6 = BTreeSet::new();
    for address in addresses {
        match address {
            IpAddr::V4(address) => {
                v4.insert(address.to_string());
            }
            IpAddr::V6(address) => {
                v6.insert(address.to_string());
            }
        }
    }
    Ok(DnsResponse {
        v4: v4.into_iter().take(64).collect(),
        v6: v6.into_iter().take(64).collect(),
    })
}

fn dns_error() -> ServiceError {
    ServiceError::new(NETWORK_DNS_FAILED, "The system DNS resolver failed")
}
