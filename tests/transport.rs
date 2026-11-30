use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use atnetwork::diagnostics::ping::{PingInvocation, PingProcessOutput, PingRunError, PingRunner};
use atnetwork::{
    negotiate, read_endpoint, write_endpoint, Endpoint, HandshakeRequest, NetworkService,
    ServiceClient, ServiceHandshake, ServiceReply, ServiceRequest, ServiceServer, APP_ID,
};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Notify;

struct BlockingRunner {
    started: Arc<Notify>,
    release: Arc<Notify>,
    dropped: Option<Arc<Notify>>,
}

impl PingRunner for BlockingRunner {
    fn run<'a>(
        &'a self,
        _invocation: PingInvocation,
    ) -> Pin<Box<dyn Future<Output = Result<PingProcessOutput, PingRunError>> + Send + 'a>> {
        let started = self.started.clone();
        let release = self.release.clone();
        let dropped = self.dropped.clone();
        Box::pin(async move {
            struct DropNotice(Option<Arc<Notify>>);
            impl Drop for DropNotice {
                fn drop(&mut self) {
                    if let Some(notify) = &self.0 {
                        notify.notify_one();
                    }
                }
            }
            let _notice = DropNotice(dropped);
            started.notify_one();
            release.notified().await;
            Ok(PingProcessOutput {
                stdout: b"1 packets transmitted, 1 received, 0% packet loss\n".to_vec(),
                stderr: Vec::new(),
            })
        })
    }
}

fn handshake(data_directory: &str, token: &str) -> HandshakeRequest {
    HandshakeRequest {
        protocol_version: 1,
        app_id: APP_ID.into(),
        client_id: "transport-test".into(),
        request_id: "handshake-1".into(),
        host_api: "2.x".into(),
        data_api: "1.x".into(),
        service_api: "1.x".into(),
        data_directory: data_directory.into(),
        token: token.into(),
    }
}

#[test]
fn handshake_rejects_wrong_identity_protocol_token_and_directory() {
    let valid = handshake("/expected", "secret");
    assert!(negotiate(&valid, "secret", "/expected").is_ok());

    let mut invalid = valid.clone();
    invalid.app_id = "com.attson.other".into();
    assert!(negotiate(&invalid, "secret", "/expected").is_err());

    let mut invalid = valid.clone();
    invalid.protocol_version = 2;
    assert!(negotiate(&invalid, "secret", "/expected").is_err());

    let mut invalid = valid.clone();
    invalid.token = "wrong".into();
    assert!(negotiate(&invalid, "secret", "/expected").is_err());

    let mut invalid = valid;
    invalid.data_directory = "/other".into();
    assert!(negotiate(&invalid, "secret", "/expected").is_err());
}

#[tokio::test]
async fn two_requests_on_one_connection_execute_concurrently() {
    let temporary = tempfile::tempdir().unwrap();
    let data = temporary.path().join("network-service");
    let endpoint_path = data.join("service.endpoint.json");
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let service = Arc::new(NetworkService::with_ping_runner(Arc::new(BlockingRunner {
        started: started.clone(),
        release: release.clone(),
        dropped: None,
    })));
    let server = ServiceServer::bind_with_service(
        endpoint_path.clone(),
        data.clone(),
        env!("CARGO_PKG_VERSION"),
        service,
    )
    .await
    .unwrap();
    let stop = server.stop_handle();
    let server_task = tokio::spawn(server.run());
    let client = Arc::new(
        ServiceClient::connect(&endpoint_path, &data, "concurrency-test")
            .await
            .unwrap(),
    );

    let slow_client = client.clone();
    let slow = tokio::spawn(async move {
        slow_client
            .request(
                "network.ping",
                json!({ "host": "example.com", "count": 1, "timeoutSeconds": 1 }),
            )
            .await
    });
    started.notified().await;

    let fast = tokio::time::timeout(
        Duration::from_secs(1),
        client.request("network.dns.resolve", json!({ "host": "localhost" })),
    )
    .await
    .expect("DNS must not wait for Ping")
    .unwrap();
    assert!(fast.get("v4").is_some());

    release.notify_one();
    slow.await.unwrap().unwrap();
    stop.notify_one();
    server_task.await.unwrap().unwrap();
}

#[tokio::test]
async fn dropping_a_connection_aborts_its_outstanding_requests() {
    let temporary = tempfile::tempdir().unwrap();
    let data = temporary.path().join("network-service");
    let endpoint_path = data.join("service.endpoint.json");
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let dropped = Arc::new(Notify::new());
    let service = Arc::new(NetworkService::with_ping_runner(Arc::new(BlockingRunner {
        started: started.clone(),
        release,
        dropped: Some(dropped.clone()),
    })));
    let server = ServiceServer::bind_with_service(
        endpoint_path.clone(),
        data.clone(),
        env!("CARGO_PKG_VERSION"),
        service,
    )
    .await
    .unwrap();
    let stop = server.stop_handle();
    let server_task = tokio::spawn(server.run());
    let endpoint = read_endpoint(&endpoint_path).unwrap();
    let stream = TcpStream::connect(("127.0.0.1", endpoint.port))
        .await
        .unwrap();
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    write_line(
        &mut writer,
        &ServiceHandshake::Request(handshake(&data.to_string_lossy(), &endpoint.token)),
    )
    .await;
    let _: ServiceReply = read_line(&mut reader).await;
    write_line(
        &mut writer,
        &ServiceRequest::Request {
            request_id: "slow-1".into(),
            method: "network.ping".into(),
            params: json!({ "host": "example.com", "count": 1, "timeoutSeconds": 1 }),
        },
    )
    .await;
    started.notified().await;
    drop(writer);
    drop(reader);

    tokio::time::timeout(Duration::from_secs(1), dropped.notified())
        .await
        .expect("request future must be aborted on EOF");
    stop.notify_one();
    server_task.await.unwrap().unwrap();
}

#[tokio::test]
async fn client_rejects_an_oversized_handshake_before_eof() {
    let temporary = tempfile::tempdir().unwrap();
    let data = temporary.path().join("network-service");
    std::fs::create_dir_all(&data).unwrap();
    let endpoint_path = data.join("service.endpoint.json");
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    write_endpoint(
        &endpoint_path,
        &Endpoint {
            port: listener.local_addr().unwrap().port(),
            token: "test-token".into(),
            service_version: env!("CARGO_PKG_VERSION").into(),
        },
    )
    .unwrap();
    let peer = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let mut request = Vec::new();
        reader.read_until(b'\n', &mut request).await.unwrap();
        writer
            .write_all(&vec![b'a'; 1024 * 1024 + 1])
            .await
            .unwrap();
        std::future::pending::<()>().await;
    });

    let result = tokio::time::timeout(
        Duration::from_secs(1),
        ServiceClient::connect(&endpoint_path, &data, "oversized-test"),
    )
    .await
    .expect("client must reject the oversized line before EOF");
    let error = match result {
        Ok(_) => panic!("oversized handshake unexpectedly succeeded"),
        Err(error) => error,
    };

    assert_eq!(error.code, "NETWORK_SERVICE_RESPONSE_TOO_LARGE");
    peer.abort();
}

async fn write_line(writer: &mut tokio::net::tcp::OwnedWriteHalf, value: &impl serde::Serialize) {
    let mut bytes = serde_json::to_vec(value).unwrap();
    bytes.push(b'\n');
    writer.write_all(&bytes).await.unwrap();
}

async fn read_line<T: serde::de::DeserializeOwned>(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
) -> T {
    let mut bytes = Vec::new();
    reader.read_until(b'\n', &mut bytes).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
