use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use atai::chat::ProviderFactory;
use atai::models::ProviderRow;
use atai::providers::{
    ChatDelta, ChatFinal, ChatProvider, ChatRequest, ProviderError, ProviderModelInfo,
};
use atai::service::AiService;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

type ProviderFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct FakeProvider;

impl ChatProvider for FakeProvider {
    fn stream_chat<'a>(
        &'a self,
        _request: ChatRequest,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
        _cancel_rx: oneshot::Receiver<()>,
    ) -> ProviderFuture<'a, Result<ChatFinal, ProviderError>> {
        Box::pin(async move {
            let _ = delta_tx.send(ChatDelta::Text("service reply".into()));
            Ok(ChatFinal {
                prompt_tokens: Some(4),
                completion_tokens: Some(2),
            })
        })
    }

    fn list_models<'a>(
        &'a self,
    ) -> ProviderFuture<'a, Result<Vec<ProviderModelInfo>, ProviderError>> {
        Box::pin(async {
            Ok(vec![ProviderModelInfo {
                id: "remote-model".into(),
                display_name: "Remote Model".into(),
            }])
        })
    }
}

struct FakeFactory;

impl ProviderFactory for FakeFactory {
    fn create(&self, _provider: &ProviderRow) -> Result<Arc<dyn ChatProvider>, ProviderError> {
        Ok(Arc::new(FakeProvider))
    }
}

async fn request(service: &AiService, method: &str, params: Value) -> Value {
    service.request(method, params).await.unwrap()
}

fn provider() -> Value {
    json!({
        "id": "provider-1",
        "name": "Provider",
        "kind": "openai",
        "baseUrl": "https://api.example.com/v1",
        "apiKey": "secret",
        "extraJson": "{}",
        "sortOrder": 0,
        "createdAt": 1,
        "updatedAt": 1
    })
}

fn model() -> Value {
    json!({
        "id": "model-1",
        "providerId": "provider-1",
        "modelId": "gpt-test",
        "displayName": "GPT Test",
        "capabilities": "[\"text\",\"image\"]",
        "temperature": null,
        "maxTokens": null,
        "sortOrder": 0,
        "createdAt": 1,
        "updatedAt": 1
    })
}

#[tokio::test]
async fn dispatches_the_complete_ai_workflow() {
    let temporary = tempfile::tempdir().unwrap();
    let service = AiService::with_dependencies(temporary.path(), Arc::new(FakeFactory)).unwrap();

    request(
        &service,
        "ai.providers.upsert",
        json!({ "provider": provider() }),
    )
    .await;
    assert_eq!(
        request(&service, "ai.providers.list", json!({})).await,
        json!([provider()])
    );
    assert_eq!(
        request(
            &service,
            "ai.providers.models.fetch",
            json!({ "providerId": "provider-1" }),
        )
        .await,
        json!([{ "id": "remote-model", "displayName": "Remote Model" }])
    );

    request(&service, "ai.models.upsert", json!({ "model": model() })).await;
    assert_eq!(
        request(
            &service,
            "ai.models.list",
            json!({ "providerId": "provider-1" }),
        )
        .await,
        json!([model()])
    );

    let session = request(
        &service,
        "ai.sessions.create",
        json!({ "title": "Initial", "modelId": "model-1" }),
    )
    .await;
    let session_id = session["id"].as_str().unwrap();
    let updated = request(
        &service,
        "ai.sessions.update",
        json!({
            "id": session_id,
            "title": "Updated",
            "systemPrompt": "Be precise",
            "modelId": "model-1"
        }),
    )
    .await;
    assert_eq!(updated["title"], "Updated");
    assert_eq!(
        request(&service, "ai.sessions.list", json!({ "search": "Updated" }),)
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let source = temporary.path().join("picked.png");
    std::fs::write(&source, b"\x89PNG\r\n\x1a\nimage").unwrap();
    let attachment = request(
        &service,
        "ai.attachments.import",
        json!({
            "sourcePath": source,
            "name": "picked.png",
            "mime": "image/png"
        }),
    )
    .await;
    assert!(attachment.get("storedName").is_none());

    let assistant_id = request(
        &service,
        "ai.messages.send",
        json!({
            "sessionId": session_id,
            "userContent": [
                { "type": "text", "text": "hello" },
                {
                    "type": "image",
                    "attachmentId": attachment["id"],
                    "name": "picked.png",
                    "mime": "image/png"
                }
            ]
        }),
    )
    .await
    .as_str()
    .unwrap()
    .to_string();
    wait_until_done(&service, session_id, &assistant_id).await;
    assert_eq!(
        request(
            &service,
            "ai.messages.cancel",
            json!({ "assistantMessageId": assistant_id }),
        )
        .await,
        json!(false)
    );
    let retry_id = request(
        &service,
        "ai.messages.retry",
        json!({ "assistantMessageId": assistant_id }),
    )
    .await
    .as_str()
    .unwrap()
    .to_string();
    wait_until_done(&service, session_id, &retry_id).await;

    let summary = request(&service, "ai.sessions.get", json!({ "id": session_id })).await;
    assert_eq!(summary["session"]["title"], "Updated");
    assert!(summary["messages"].as_array().unwrap().len() >= 3);
    let markdown = request(
        &service,
        "ai.sessions.export",
        json!({ "sessionId": session_id, "format": "markdown" }),
    )
    .await;
    assert!(markdown.as_str().unwrap().contains("service reply"));
    let session_json = request(
        &service,
        "ai.sessions.export",
        json!({ "sessionId": session_id, "format": "json" }),
    )
    .await;
    assert!(session_json.as_str().unwrap().contains("\"messages\""));

    let redacted = request(
        &service,
        "ai.config.export",
        json!({ "includeKeys": false }),
    )
    .await;
    assert!(!redacted.as_str().unwrap().contains("secret"));
    let imported = request(&service, "ai.config.import", json!({ "json": redacted })).await;
    assert_eq!(imported["providersUpserted"], 1);

    let second_session = request(
        &service,
        "ai.sessions.create",
        json!({ "title": "Second", "modelId": "model-1" }),
    )
    .await;
    let second_session_id = second_session["id"].as_str().unwrap();
    let second_assistant = request(
        &service,
        "ai.messages.send",
        json!({
            "sessionId": second_session_id,
            "userContent": [{
                "type": "image",
                "attachmentId": attachment["id"],
                "name": "picked.png",
                "mime": "image/png"
            }]
        }),
    )
    .await
    .as_str()
    .unwrap()
    .to_string();
    wait_until_done(&service, second_session_id, &second_assistant).await;

    request(&service, "ai.sessions.delete", json!({ "id": session_id })).await;
    assert_eq!(
        std::fs::read_dir(temporary.path().join("attachments"))
            .unwrap()
            .count(),
        1,
        "shared attachment must remain while another session references it"
    );
    request(
        &service,
        "ai.sessions.delete",
        json!({ "id": second_session_id }),
    )
    .await;
    assert_eq!(
        std::fs::read_dir(temporary.path().join("attachments"))
            .unwrap()
            .count(),
        0,
        "last session deletion must remove the private attachment"
    );
    request(&service, "ai.models.delete", json!({ "id": "model-1" })).await;
    request(
        &service,
        "ai.providers.delete",
        json!({ "id": "provider-1" }),
    )
    .await;
    assert_eq!(
        request(&service, "ai.providers.list", json!({})).await,
        json!([])
    );
    service.shutdown().await;
}

#[tokio::test]
async fn rejects_unknown_methods_and_invalid_parameters() {
    let temporary = tempfile::tempdir().unwrap();
    let service = AiService::with_dependencies(temporary.path(), Arc::new(FakeFactory)).unwrap();

    let unknown = service
        .request("network.ping", json!({}))
        .await
        .unwrap_err();
    assert_eq!(unknown.code, "NATIVE_SERVICE_METHOD_NOT_FOUND");
    let invalid = service
        .request("ai.sessions.create", json!({ "unknown": true }))
        .await
        .unwrap_err();
    assert_eq!(invalid.code, "AI_INVALID_PARAMS");
}

async fn wait_until_done(service: &AiService, session_id: &str, message_id: &str) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let summary = request(service, "ai.sessions.get", json!({ "id": session_id })).await;
            let finished = summary["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|message| message["id"] == message_id && message["status"] == "done");
            if finished {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
