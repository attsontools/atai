use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use atai::chat::{AiChatEngine, AiMessageEvent, EventSink, ProviderFactory};
use atai::models::{ContentPart, ModelRow, ProviderRow, SessionRow};
use atai::providers::{
    ChatDelta, ChatFinal, ChatProvider, ChatRequest, ProviderError, ProviderModelInfo,
};
use atai::storage::AiStore;
use tokio::sync::{mpsc, oneshot, Semaphore};

type ProviderFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct FakeProvider {
    requests: Mutex<Vec<ChatRequest>>,
    release: Arc<Semaphore>,
    active: AtomicUsize,
    maximum_active: AtomicUsize,
    block: bool,
    failure: Option<ProviderError>,
}

impl FakeProvider {
    fn immediate() -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::new(vec![]),
            release: Arc::new(Semaphore::new(0)),
            active: AtomicUsize::new(0),
            maximum_active: AtomicUsize::new(0),
            block: false,
            failure: None,
        })
    }

    fn blocking() -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::new(vec![]),
            release: Arc::new(Semaphore::new(0)),
            active: AtomicUsize::new(0),
            maximum_active: AtomicUsize::new(0),
            block: true,
            failure: None,
        })
    }

    fn failing(error: ProviderError) -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::new(vec![]),
            release: Arc::new(Semaphore::new(0)),
            active: AtomicUsize::new(0),
            maximum_active: AtomicUsize::new(0),
            block: false,
            failure: Some(error),
        })
    }

    async fn wait_for_active(&self, expected: usize) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while self.active.load(Ordering::SeqCst) != expected {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
}

impl ChatProvider for FakeProvider {
    fn stream_chat<'a>(
        &'a self,
        request: ChatRequest,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
        mut cancel_rx: oneshot::Receiver<()>,
    ) -> ProviderFuture<'a, Result<ChatFinal, ProviderError>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(request);
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.maximum_active.fetch_max(active, Ordering::SeqCst);
            let _ = delta_tx.send(ChatDelta::Text("saved first".into()));
            if self.block {
                tokio::select! {
                    permit = self.release.acquire() => {
                        permit.expect("release semaphore remains open").forget();
                    }
                    _ = &mut cancel_rx => {
                        self.active.fetch_sub(1, Ordering::SeqCst);
                        return Err(ProviderError::Cancelled);
                    }
                }
            }
            self.active.fetch_sub(1, Ordering::SeqCst);
            if let Some(error) = &self.failure {
                return Err(error.clone());
            }
            Ok(ChatFinal {
                prompt_tokens: Some(2),
                completion_tokens: Some(3),
            })
        })
    }

    fn list_models<'a>(
        &'a self,
    ) -> ProviderFuture<'a, Result<Vec<ProviderModelInfo>, ProviderError>> {
        Box::pin(async { Ok(vec![]) })
    }
}

struct FakeFactory(Arc<FakeProvider>);

impl ProviderFactory for FakeFactory {
    fn create(&self, _provider: &ProviderRow) -> Result<Arc<dyn ChatProvider>, ProviderError> {
        Ok(self.0.clone())
    }
}

struct RecordingSink {
    store: Arc<AiStore>,
    events: Mutex<Vec<AiMessageEvent>>,
}

impl EventSink for RecordingSink {
    fn emit(&self, event: AiMessageEvent) {
        match &event {
            AiMessageEvent::Delta {
                message_id, text, ..
            } => {
                let stored = self.store.get_message(message_id).unwrap().unwrap();
                assert!(
                    stored.content_json.contains(text),
                    "delta event preceded storage append"
                );
            }
            AiMessageEvent::Finished {
                message_id, status, ..
            } => {
                let stored = self.store.get_message(message_id).unwrap().unwrap();
                assert_eq!(stored.status, *status, "finished event preceded storage");
            }
        }
        self.events.lock().unwrap().push(event);
    }
}

fn provider() -> ProviderRow {
    ProviderRow {
        id: "provider-1".into(),
        name: "Provider".into(),
        kind: "openai".into(),
        base_url: "https://api.example.com/v1".into(),
        api_key: "secret".into(),
        extra_json: "{}".into(),
        sort_order: 0,
        created_at: 1,
        updated_at: 1,
    }
}

fn model() -> ModelRow {
    ModelRow {
        id: "model-1".into(),
        provider_id: "provider-1".into(),
        model_id: "gpt-5".into(),
        display_name: "GPT-5".into(),
        capabilities: "[\"text\"]".into(),
        temperature: None,
        max_tokens: None,
        sort_order: 0,
        created_at: 1,
        updated_at: 1,
    }
}

fn session(id: &str) -> SessionRow {
    SessionRow {
        id: id.into(),
        title: "Chat".into(),
        system_prompt: "Be concise".into(),
        current_model_id: Some("model-1".into()),
        created_at: 1,
        updated_at: 1,
    }
}

fn setup(
    provider: Arc<FakeProvider>,
    sessions: usize,
) -> (Arc<AiStore>, Arc<AiChatEngine>, Arc<RecordingSink>) {
    let store = Arc::new(AiStore::new_in_memory().unwrap());
    store.upsert_provider(self::provider()).unwrap();
    store.upsert_model(model()).unwrap();
    for index in 0..sessions {
        store
            .create_session(session(&format!("session-{index}")))
            .unwrap();
    }
    let sink = Arc::new(RecordingSink {
        store: store.clone(),
        events: Mutex::new(vec![]),
    });
    let engine = Arc::new(AiChatEngine::new(
        store.clone(),
        Arc::new(FakeFactory(provider)),
        sink.clone(),
    ));
    (store, engine, sink)
}

fn text(value: &str) -> Vec<ContentPart> {
    vec![ContentPart::Text { text: value.into() }]
}

#[tokio::test]
async fn generation_continues_without_a_page_and_persists_before_events() {
    let provider = FakeProvider::immediate();
    let (store, engine, sink) = setup(provider, 1);

    let message_id = engine.send("session-0", text("hello")).await.unwrap();
    engine.wait(&message_id).await;

    let message = store.get_message(&message_id).unwrap().unwrap();
    assert_eq!(message.status, "done");
    assert!(message.content_json.contains("saved first"));
    let events = sink.events.lock().unwrap();
    assert!(matches!(
        events[0],
        AiMessageEvent::Delta { sequence: 1, .. }
    ));
    assert!(matches!(
        events[1],
        AiMessageEvent::Finished { sequence: 2, .. }
    ));
}

#[tokio::test]
async fn provider_controlled_errors_are_sanitized_before_storage_and_finished_events() {
    let leaked = format!(
        "sk-secret /Users/private/database.sqlite3 {}",
        "错误".repeat(2048)
    );
    let provider = FakeProvider::failing(ProviderError::http(500, leaked));
    let (store, engine, sink) = setup(provider, 1);

    let message_id = engine.send("session-0", text("hello")).await.unwrap();
    engine.wait(&message_id).await;

    let message = store.get_message(&message_id).unwrap().unwrap();
    assert_eq!(message.status, "error");
    assert_eq!(message.error_message.as_deref(), Some("AI_PROVIDER_HTTP"));
    let events = sink.events.lock().unwrap();
    let AiMessageEvent::Finished { error, .. } = events.last().unwrap() else {
        panic!("expected terminal event");
    };
    assert_eq!(error.as_deref(), Some("AI_PROVIDER_HTTP"));
    assert!(error.as_deref().unwrap().len() <= 2048);
    assert!(!format!("{message:?}{events:?}").contains("sk-secret"));
    assert!(!format!("{message:?}{events:?}").contains("/Users/private"));
}

#[tokio::test]
async fn request_build_errors_keep_their_stable_code() {
    let provider = FakeProvider::immediate();
    let (store, engine, sink) = setup(provider.clone(), 1);

    let message_id = engine
        .send(
            "session-0",
            vec![ContentPart::Image {
                attachment_id: "missing-attachment".into(),
                name: "missing.png".into(),
                mime: "image/png".into(),
            }],
        )
        .await
        .unwrap();
    engine.wait(&message_id).await;

    let message = store.get_message(&message_id).unwrap().unwrap();
    assert_eq!(message.status, "error");
    assert_eq!(
        message.error_message.as_deref(),
        Some("AI_ATTACHMENT_NOT_FOUND")
    );
    let events = sink.events.lock().unwrap();
    let AiMessageEvent::Finished { error, .. } = events.last().unwrap() else {
        panic!("expected terminal event");
    };
    assert_eq!(error.as_deref(), Some("AI_ATTACHMENT_NOT_FOUND"));
    assert!(provider.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn one_session_has_only_one_active_generation_and_cancel_is_idempotent() {
    let provider = FakeProvider::blocking();
    let (store, engine, sink) = setup(provider.clone(), 1);
    let message_id = engine.send("session-0", text("first")).await.unwrap();
    provider.wait_for_active(1).await;

    assert!(engine.send("session-0", text("second")).await.is_err());
    assert!(engine.cancel(&message_id));
    assert!(!engine.cancel(&message_id));
    engine.wait(&message_id).await;

    let message = store.get_message(&message_id).unwrap().unwrap();
    assert_eq!(message.status, "cancelled");
    assert_eq!(message.error_message, None);
    let events = sink.events.lock().unwrap();
    let AiMessageEvent::Finished { status, error, .. } = events.last().unwrap() else {
        panic!("expected terminal event");
    };
    assert_eq!(status, "cancelled");
    assert_eq!(*error, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn service_runs_no_more_than_four_generations_concurrently() {
    let provider = FakeProvider::blocking();
    let (_store, engine, _sink) = setup(provider.clone(), 5);
    let mut message_ids = Vec::new();
    for index in 0..5 {
        message_ids.push(
            engine
                .send(&format!("session-{index}"), text("hello"))
                .await
                .unwrap(),
        );
    }
    provider.wait_for_active(4).await;

    assert_eq!(provider.maximum_active.load(Ordering::SeqCst), 4);
    provider.release.add_permits(5);
    for message_id in message_ids {
        engine.wait(&message_id).await;
    }
    assert_eq!(provider.maximum_active.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn retry_excludes_the_old_assistant_message_from_provider_history() {
    let provider = FakeProvider::immediate();
    let (store, engine, _sink) = setup(provider.clone(), 1);
    let old_id = engine.send("session-0", text("question")).await.unwrap();
    engine.wait(&old_id).await;

    let retry_id = engine.retry(&old_id).await.unwrap();
    engine.wait(&retry_id).await;

    let requests = provider.requests.lock().unwrap();
    let retry = requests.last().unwrap();
    assert_eq!(retry.messages.len(), 1);
    assert_eq!(retry.messages[0].role, "user");
    assert!(store.get_message(&old_id).unwrap().is_some());
}

#[tokio::test]
async fn deleting_a_session_cancels_its_generation_before_removing_rows() {
    let provider = FakeProvider::blocking();
    let (store, engine, _sink) = setup(provider.clone(), 1);
    let message_id = engine.send("session-0", text("question")).await.unwrap();
    provider.wait_for_active(1).await;

    engine.delete_session("session-0").await.unwrap();

    assert!(store.get_session("session-0").unwrap().is_none());
    assert!(store.get_message(&message_id).unwrap().is_none());
}
