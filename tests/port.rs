use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use atnetwork::diagnostics::port::{
    check_ports, check_ports_with_connector, Connector, PortStatus,
};
use atnetwork::network_protocol::PortCheckParams;
use tokio::net::TcpListener;

#[tokio::test]
async fn reports_local_open_and_closed_ports_in_sorted_order() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let open_port = listener.local_addr().unwrap().port();
    let closed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);

    let request = PortCheckParams {
        host: "127.0.0.1".into(),
        ports: vec![closed_port, open_port],
        timeout_ms: 500,
    };
    let response = check_ports(&request).await.expect("port checks succeed");

    assert!(response
        .results
        .windows(2)
        .all(|pair| pair[0].port <= pair[1].port));
    assert_eq!(
        response
            .results
            .iter()
            .find(|item| item.port == open_port)
            .unwrap()
            .status,
        PortStatus::Open
    );
    assert_eq!(
        response
            .results
            .iter()
            .find(|item| item.port == closed_port)
            .unwrap()
            .status,
        PortStatus::Closed
    );
}

#[tokio::test]
async fn runs_no_more_than_32_connect_attempts_concurrently() {
    let active = Arc::new(AtomicUsize::new(0));
    let maximum = Arc::new(AtomicUsize::new(0));
    let connector: Connector = {
        let active = active.clone();
        let maximum = maximum.clone();
        Arc::new(move |_host, _port, _timeout| {
            let active = active.clone();
            let maximum = maximum.clone();
            Box::pin(async move {
                let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                maximum.fetch_max(current, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
                active.fetch_sub(1, Ordering::SeqCst);
                Err(io::Error::new(io::ErrorKind::ConnectionRefused, "closed"))
            }) as Pin<Box<dyn Future<Output = io::Result<()>> + Send>>
        })
    };
    let request = PortCheckParams {
        host: "example.com".into(),
        ports: (1..=96).collect(),
        timeout_ms: 200,
    };

    let response = check_ports_with_connector(&request, connector)
        .await
        .expect("bounded checks succeed");

    assert_eq!(response.results.len(), 96);
    assert!(maximum.load(Ordering::SeqCst) <= 32);
    assert!(maximum.load(Ordering::SeqCst) > 1);
}

#[test]
fn uses_join_set_and_semaphore_for_bounded_scheduling() {
    let source = include_str!("../src/diagnostics/port.rs");
    assert!(source.contains("JoinSet"));
    assert!(source.contains("Semaphore"));
}
