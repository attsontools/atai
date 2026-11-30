use atnetwork::service::NetworkService;
use serde_json::json;

#[tokio::test]
async fn rejects_unknown_methods_and_invalid_parameters() {
    let service = NetworkService::new();

    let unknown = service
        .request("network.http.request", json!({}))
        .await
        .unwrap_err();
    assert_eq!(unknown.code, "NATIVE_SERVICE_METHOD_NOT_FOUND");

    let invalid = service
        .request(
            "network.ping",
            json!({ "host": "example.com", "count": 0, "timeoutSeconds": 2 }),
        )
        .await
        .unwrap_err();
    assert_eq!(invalid.code, "NETWORK_INVALID_PARAMS");
}

#[tokio::test]
async fn dispatches_dns_through_the_exact_method_table() {
    let service = NetworkService::new();
    let response = service
        .request("network.dns.resolve", json!({ "host": "localhost" }))
        .await
        .expect("localhost resolves");

    assert!(response
        .get("v4")
        .and_then(|value| value.as_array())
        .is_some());
    assert!(response
        .get("v6")
        .and_then(|value| value.as_array())
        .is_some());
}
