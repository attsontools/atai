use atnetwork::diagnostics::dns::DnsResponse;
use atnetwork::diagnostics::ping::PingResponse;
use atnetwork::diagnostics::port::PortCheckResponse;
use atnetwork::network_protocol::{parse_request, NetworkRequest};
use serde_json::json;

fn invalid(method: &str, params: serde_json::Value) {
    let error = parse_request(method, params).expect_err("request must be rejected");
    assert_eq!(error.code, "NETWORK_INVALID_PARAMS");
    assert!(error.message.chars().count() <= 512);
}

#[test]
fn accepts_exact_methods_and_strict_parameter_boundaries() {
    let cases = [
        (
            "network.ping",
            json!({ "host": "a", "count": 1, "timeoutSeconds": 1 }),
        ),
        (
            "network.ports.check",
            json!({ "host": "example.com", "ports": "65535", "timeoutMs": 15000 }),
        ),
        ("network.dns.resolve", json!({ "host": "a" })),
    ];

    for (method, params) in cases {
        parse_request(method, params).expect("valid request");
    }

    let NetworkRequest::Ports(request) = parse_request(
        "network.ports.check",
        json!({ "host": "example.com", "ports": "443, 80, 443, 80-81", "timeoutMs": 200 }),
    )
    .expect("valid ports") else {
        panic!("expected port request");
    };
    assert_eq!(request.ports, vec![80, 81, 443]);
}

#[test]
fn rejects_invalid_hosts_and_unknown_fields() {
    for host in ["", "-example.com", "two words", "line\nbreak", "\u{0000}"] {
        invalid(
            "network.ping",
            json!({ "host": host, "count": 4, "timeoutSeconds": 2 }),
        );
    }
    invalid("network.dns.resolve", json!({ "host": "a".repeat(254) }));
    invalid(
        "network.dns.resolve",
        json!({ "host": "example.com", "extra": true }),
    );
}

#[test]
fn rejects_numeric_and_port_spec_values_outside_limits() {
    for count in [0, 21] {
        invalid(
            "network.ping",
            json!({ "host": "example.com", "count": count, "timeoutSeconds": 2 }),
        );
    }
    for timeout in [0, 31] {
        invalid(
            "network.ping",
            json!({ "host": "example.com", "count": 4, "timeoutSeconds": timeout }),
        );
    }
    for timeout in [199, 15001] {
        invalid(
            "network.ports.check",
            json!({ "host": "example.com", "ports": "80", "timeoutMs": timeout }),
        );
    }
    for ports in ["0".to_string(), "65536".to_string(), "1-1001".to_string()] {
        invalid(
            "network.ports.check",
            json!({ "host": "example.com", "ports": ports, "timeoutMs": 2000 }),
        );
    }
    invalid(
        "network.ports.check",
        json!({ "host": "example.com", "ports": "1".repeat(8193), "timeoutMs": 2000 }),
    );
}

#[test]
fn rejects_unknown_methods_with_a_stable_error() {
    let error =
        parse_request("network.http.request", json!({})).expect_err("unknown method must fail");
    assert_eq!(error.code, "NATIVE_SERVICE_METHOD_NOT_FOUND");
}

#[test]
fn response_dtos_reject_unknown_fields() {
    assert!(serde_json::from_value::<PingResponse>(json!({
        "rawOutput": "",
        "transmitted": null,
        "received": null,
        "lossPercent": null,
        "minMs": null,
        "avgMs": null,
        "maxMs": null,
        "extra": true
    }))
    .is_err());
    assert!(serde_json::from_value::<PortCheckResponse>(json!({
        "host": "example.com",
        "results": [],
        "extra": true
    }))
    .is_err());
    assert!(serde_json::from_value::<DnsResponse>(json!({
        "v4": [],
        "v6": [],
        "extra": true
    }))
    .is_err());
}
