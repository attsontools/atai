use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use atnetwork::diagnostics::dns::resolve_with;
use atnetwork::network_protocol::DnsParams;

#[tokio::test]
async fn dedupes_sorts_and_caps_each_address_family() {
    let mut addresses = Vec::new();
    for value in (1..=70).rev() {
        addresses.push(IpAddr::V4(Ipv4Addr::new(192, 0, 2, value)));
        addresses.push(IpAddr::V6(Ipv6Addr::new(
            0x2001,
            0xdb8,
            0,
            0,
            0,
            0,
            0,
            value as u16,
        )));
    }
    addresses.push(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)));
    let request = DnsParams {
        host: "example.com".into(),
    };

    let response = resolve_with(&request, move |_| Ok(addresses))
        .await
        .expect("resolver succeeds");

    assert_eq!(response.v4.len(), 64);
    assert_eq!(response.v6.len(), 64);
    assert!(response.v4.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(response.v6.windows(2).all(|pair| pair[0] < pair[1]));
}

#[tokio::test]
async fn maps_resolver_failures_to_a_stable_error() {
    let request = DnsParams {
        host: "example.com".into(),
    };
    let error = resolve_with(&request, |_| {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "resolver unavailable",
        ))
    })
    .await
    .expect_err("resolver must fail");

    assert_eq!(error.code, "NETWORK_DNS_FAILED");
    assert!(error.message.chars().count() <= 512);
}
