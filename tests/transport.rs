use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use atai::chat::ProviderFactory;
use atai::models::ProviderRow;
use atai::providers::{
    ChatDelta, ChatFinal, ChatProvider, ChatRequest, ProviderError, ProviderModelInfo,
};
use atai::{
    negotiate, write_endpoint, AiService, Endpoint, HandshakeRequest, ServiceClient, ServiceServer,
    APP_ID,
};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, Semaphore};

type ProviderFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct ControlledProvider {
    model_release: Arc<Semaphore>,
    stream_release: Arc<Semaphore>,
}

impl ChatProvider for ControlledProvider {
    fn stream_chat<'a>(
        &'a self,
        _request: ChatRequest,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
        mut cancel_rx: oneshot::Receiver<()>,
    ) -> ProviderFuture<'a, Result<ChatFinal, ProviderError>> {
        Box::pin(async move {
            let _ = delta_tx.send(ChatDelta::Text("background reply".into()));
            tokio::select! {
                permit = self.stream_release.acquire() => {
                    permit.unwrap().forget();
                    Ok(ChatFinal::default())
                }
                _ = &mut cancel_rx => Err(ProviderError::Cancelled)
            }
        })
    }

    fn list_models<'a>(
        &'a self,
    ) -> ProviderFuture<'a, Result<Vec<ProviderModelInfo>, ProviderError>> {
        Box::pin(async move {
            self.model_release.acquire().await.unwrap().forget();
            Ok(vec![ProviderModelInfo {
                id: "remote".into(),
                display_name: "Remote".into(),
            }])
        })
    }
}

struct ControlledFactory(Arc<ControlledProvider>);

impl ProviderFactory for ControlledFactory {
    fn create(&self, _provider: &ProviderRow) -> Result<Arc<dyn ChatProvider>, ProviderError> {
        Ok(self.0.clone())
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
    assert_eq!(APP_ID, "com.attson.ai");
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
async fn concurrent_requests_and_background_events_share_one_connection() {
    let temporary = tempfile::tempdir().unwrap();
    let data = temporary.path().join("ai-service");
    let endpoint_path = data.join("service.endpoint.json");
    let provider = Arc::new(ControlledProvider {
        model_release: Arc::new(Semaphore::new(0)),
        stream_release: Arc::new(Semaphore::new(0)),
    });
    let service = Arc::new(
        AiService::with_dependencies(&data, Arc::new(ControlledFactory(provider.clone()))).unwrap(),
    );
    let session_id = seed(&service).await;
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
        ServiceClient::connect(&endpoint_path, &data, "transport-test")
            .await
            .unwrap(),
    );
    let mut events = client.subscribe();

    let slow_client = client.clone();
    let slow = tokio::spawn(async move {
        slow_client
            .request(
                "ai.providers.models.fetch",
                json!({ "providerId": "provider-1" }),
            )
            .await
    });
    tokio::task::yield_now().await;
    let sessions = tokio::time::timeout(
        Duration::from_secs(1),
        client.request("ai.sessions.list", json!({ "search": null })),
    )
    .await
    .expect("session listing must not wait for model discovery")
    .unwrap();
    assert_eq!(sessions.as_array().unwrap().len(), 1);
    provider.model_release.add_permits(1);
    slow.await.unwrap().unwrap();

    let assistant_id = client
        .request(
            "ai.messages.send",
            json!({
                "sessionId": session_id,
                "userContent": [{ "type": "text", "text": "hello" }]
            }),
        )
        .await
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let delta = tokio::time::timeout(Duration::from_secs(1), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        delta,
        atai::chat::AiMessageEvent::Delta {
            ref message_id,
            sequence: 1,
            ..
        } if message_id == &assistant_id
    ));

    drop(events);
    drop(client);
    provider.stream_release.add_permits(1);

    let replacement = ServiceClient::connect(&endpoint_path, &data, "replacement")
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let summary = replacement
                .request("ai.sessions.get", json!({ "id": session_id }))
                .await
                .unwrap();
            if summary["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|message| message["id"] == assistant_id && message["status"] == "done")
            {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("generation must finish after the original page disconnects");

    stop.notify_one();
    server_task.await.unwrap().unwrap();
}

#[tokio::test]
async fn client_rejects_an_oversized_handshake_before_eof() {
    let temporary = tempfile::tempdir().unwrap();
    let data = temporary.path().join("ai-service");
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

    assert_eq!(error.code, "AI_SERVICE_RESPONSE_TOO_LARGE");
    peer.abort();
}

async fn seed(service: &AiService) -> String {
    service
        .request(
            "ai.providers.upsert",
            json!({
                "provider": {
                    "id": "provider-1",
                    "name": "Provider",
                    "kind": "openai",
                    "baseUrl": "https://api.example.com/v1",
                    "apiKey": "secret",
                    "extraJson": "{}",
                    "sortOrder": 0,
                    "createdAt": 1,
                    "updatedAt": 1
                }
            }),
        )
        .await
        .unwrap();
    service
        .request(
            "ai.models.upsert",
            json!({
                "model": {
                    "id": "model-1",
                    "providerId": "provider-1",
                    "modelId": "gpt-test",
                    "displayName": "GPT Test",
                    "capabilities": "[\"text\"]",
                    "temperature": null,
                    "maxTokens": null,
                    "sortOrder": 0,
                    "createdAt": 1,
                    "updatedAt": 1
                }
            }),
        )
        .await
        .unwrap();
    let session = service
        .request(
            "ai.sessions.create",
            json!({ "title": "Chat", "modelId": "model-1" }),
        )
        .await
        .unwrap();
    session["id"].as_str().unwrap().to_string()
}
