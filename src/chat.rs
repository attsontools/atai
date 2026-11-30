use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::sync::{mpsc, oneshot, watch, Semaphore};

use crate::models::{ContentPart, MessageRow, ModelRow, ProviderRow, SessionRow};
use crate::providers::anthropic::AnthropicProvider;
use crate::providers::ollama::OllamaProvider;
use crate::providers::openai::OpenAiProvider;
use crate::providers::{
    ChatContentPart, ChatDelta, ChatMessage, ChatProvider, ChatRequest, ProviderError,
};
use crate::storage::{AiStore, StorageError};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(tag = "type")]
pub enum AiMessageEvent {
    #[serde(rename = "ai.message.delta", rename_all = "camelCase")]
    Delta {
        session_id: String,
        message_id: String,
        sequence: u64,
        text: String,
    },
    #[serde(rename = "ai.message.finished", rename_all = "camelCase")]
    Finished {
        session_id: String,
        message_id: String,
        sequence: u64,
        status: String,
        prompt_tokens: i64,
        completion_tokens: i64,
        error: Option<String>,
    },
}

pub trait EventSink: Send + Sync {
    fn emit(&self, event: AiMessageEvent);
}

pub trait ProviderFactory: Send + Sync {
    fn create(&self, provider: &ProviderRow) -> Result<Arc<dyn ChatProvider>, ProviderError>;
}

pub trait AttachmentLoader: Send + Sync {
    fn load(&self, attachment_id: &str) -> Result<Vec<u8>, AiChatError>;
}

struct RejectAttachments;

impl AttachmentLoader for RejectAttachments {
    fn load(&self, _attachment_id: &str) -> Result<Vec<u8>, AiChatError> {
        Err(AiChatError::new(
            "AI_ATTACHMENT_NOT_FOUND",
            "Attachment is unavailable",
        ))
    }
}

pub struct HttpProviderFactory {
    client: reqwest::Client,
}

impl HttpProviderFactory {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

impl ProviderFactory for HttpProviderFactory {
    fn create(&self, provider: &ProviderRow) -> Result<Arc<dyn ChatProvider>, ProviderError> {
        match provider.kind.as_str() {
            "openai" => Ok(Arc::new(OpenAiProvider::new(
                provider.base_url.clone(),
                provider.api_key.clone(),
                self.client.clone(),
            ))),
            "anthropic" => Ok(Arc::new(AnthropicProvider::new(
                provider.base_url.clone(),
                provider.api_key.clone(),
                self.client.clone(),
            ))),
            "ollama" => Ok(Arc::new(OllamaProvider::new(
                provider.base_url.clone(),
                self.client.clone(),
            ))),
            _ => Err(ProviderError::Parse("Unknown provider kind".into())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiChatError {
    pub code: &'static str,
    pub message: String,
}

impl AiChatError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into().chars().take(2048).collect(),
        }
    }
}

impl std::fmt::Display for AiChatError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AiChatError {}

impl From<StorageError> for AiChatError {
    fn from(error: StorageError) -> Self {
        Self::new(error.code, error.message)
    }
}

impl From<ProviderError> for AiChatError {
    fn from(error: ProviderError) -> Self {
        let code = provider_error_code(&error);
        let message = match error {
            ProviderError::Timeout => "Provider request timed out",
            ProviderError::Cancelled => "Provider request was cancelled",
            ProviderError::Http { .. } | ProviderError::Network(_) => "Provider request failed",
            ProviderError::Parse(_) => "Provider response was invalid",
        };
        Self::new(code, message)
    }
}

fn provider_error_code(error: &ProviderError) -> &'static str {
    match error {
        ProviderError::Timeout => "AI_PROVIDER_TIMEOUT",
        ProviderError::Cancelled => "AI_CANCELLED",
        ProviderError::Http { .. } => "AI_PROVIDER_HTTP",
        ProviderError::Network(_) => "AI_PROVIDER_NETWORK",
        ProviderError::Parse(_) => "AI_PROVIDER_RESPONSE_INVALID",
    }
}

struct ActiveTask {
    session_id: String,
    cancel: Option<oneshot::Sender<()>>,
    completion: watch::Receiver<bool>,
}

struct EngineInner {
    store: Arc<AiStore>,
    providers: Arc<dyn ProviderFactory>,
    events: Arc<dyn EventSink>,
    attachments: Arc<dyn AttachmentLoader>,
    concurrency: Arc<Semaphore>,
    tasks: Mutex<HashMap<String, ActiveTask>>,
}

#[derive(Clone)]
pub struct AiChatEngine {
    inner: Arc<EngineInner>,
}

impl AiChatEngine {
    pub fn new(
        store: Arc<AiStore>,
        providers: Arc<dyn ProviderFactory>,
        events: Arc<dyn EventSink>,
    ) -> Self {
        Self::with_attachment_loader(store, providers, events, Arc::new(RejectAttachments))
    }

    pub fn with_attachment_loader(
        store: Arc<AiStore>,
        providers: Arc<dyn ProviderFactory>,
        events: Arc<dyn EventSink>,
        attachments: Arc<dyn AttachmentLoader>,
    ) -> Self {
        Self {
            inner: Arc::new(EngineInner {
                store,
                providers,
                events,
                attachments,
                concurrency: Arc::new(Semaphore::new(4)),
                tasks: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub async fn send(
        &self,
        session_id: &str,
        user_content: Vec<ContentPart>,
    ) -> Result<String, AiChatError> {
        let (session, model, provider) = self.resolve_session(session_id)?;
        let provider = self.inner.providers.create(&provider)?;
        let assistant_id = uuid::Uuid::new_v4().to_string();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let (completion_tx, completion_rx) = watch::channel(false);
        self.reserve(&assistant_id, session_id, cancel_tx, completion_rx)?;

        let result = self.insert_send_rows(session_id, &assistant_id, user_content);
        if let Err(error) = result {
            self.remove_reservation(&assistant_id);
            return Err(error);
        }
        self.spawn_generation(
            session,
            model,
            provider,
            assistant_id.clone(),
            vec![assistant_id.clone()],
            cancel_rx,
            completion_tx,
        );
        Ok(assistant_id)
    }

    pub async fn retry(&self, assistant_message_id: &str) -> Result<String, AiChatError> {
        let old = self
            .inner
            .store
            .get_message(assistant_message_id)?
            .ok_or_else(|| AiChatError::new("AI_MESSAGE_NOT_FOUND", "Message was not found"))?;
        if old.role != "assistant" {
            return Err(AiChatError::new(
                "AI_INVALID_PARAMS",
                "Only assistant messages can be retried",
            ));
        }
        let (session, model, provider) = self.resolve_session(&old.session_id)?;
        let provider = self.inner.providers.create(&provider)?;
        let new_id = uuid::Uuid::new_v4().to_string();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let (completion_tx, completion_rx) = watch::channel(false);
        self.reserve(&new_id, &old.session_id, cancel_tx, completion_rx)?;
        if let Err(error) = self.insert_assistant(&old.session_id, &new_id, &model.id) {
            self.remove_reservation(&new_id);
            return Err(error);
        }
        self.spawn_generation(
            session,
            model,
            provider,
            new_id.clone(),
            vec![new_id.clone(), old.id],
            cancel_rx,
            completion_tx,
        );
        Ok(new_id)
    }

    pub fn cancel(&self, assistant_message_id: &str) -> bool {
        let Ok(mut tasks) = self.inner.tasks.lock() else {
            return false;
        };
        let Some(task) = tasks.get_mut(assistant_message_id) else {
            return false;
        };
        task.cancel
            .take()
            .is_some_and(|cancel| cancel.send(()).is_ok())
    }

    pub async fn wait(&self, assistant_message_id: &str) {
        let completion = self.inner.tasks.lock().ok().and_then(|tasks| {
            tasks
                .get(assistant_message_id)
                .map(|task| task.completion.clone())
        });
        let Some(mut completion) = completion else {
            return;
        };
        while !*completion.borrow() && completion.changed().await.is_ok() {}
    }

    pub async fn delete_session(&self, session_id: &str) -> Result<(), AiChatError> {
        let active: Vec<String> = self
            .inner
            .tasks
            .lock()
            .map_err(|_| AiChatError::new("AI_INTERNAL", "Task registry unavailable"))?
            .iter()
            .filter(|(_, task)| task.session_id == session_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &active {
            self.cancel(id);
        }
        for id in &active {
            self.wait(id).await;
        }
        self.inner.store.delete_session(session_id)?;
        Ok(())
    }

    pub async fn shutdown(&self) {
        let active: Vec<String> = self
            .inner
            .tasks
            .lock()
            .map(|tasks| tasks.keys().cloned().collect())
            .unwrap_or_default();
        for id in &active {
            self.cancel(id);
        }
        for id in &active {
            self.wait(id).await;
        }
    }

    fn resolve_session(
        &self,
        session_id: &str,
    ) -> Result<(SessionRow, ModelRow, ProviderRow), AiChatError> {
        let session = self
            .inner
            .store
            .get_session(session_id)?
            .ok_or_else(|| AiChatError::new("AI_SESSION_NOT_FOUND", "Session was not found"))?;
        let model_id = session
            .current_model_id
            .as_deref()
            .ok_or_else(|| AiChatError::new("AI_MODEL_REQUIRED", "Session has no model"))?;
        let model = self
            .inner
            .store
            .get_model(model_id)?
            .ok_or_else(|| AiChatError::new("AI_MODEL_NOT_FOUND", "Model was not found"))?;
        let provider = self
            .inner
            .store
            .get_provider(&model.provider_id)?
            .ok_or_else(|| AiChatError::new("AI_PROVIDER_NOT_FOUND", "Provider was not found"))?;
        Ok((session, model, provider))
    }

    fn reserve(
        &self,
        message_id: &str,
        session_id: &str,
        cancel: oneshot::Sender<()>,
        completion: watch::Receiver<bool>,
    ) -> Result<(), AiChatError> {
        let mut tasks = self
            .inner
            .tasks
            .lock()
            .map_err(|_| AiChatError::new("AI_INTERNAL", "Task registry unavailable"))?;
        if tasks.values().any(|task| task.session_id == session_id) {
            return Err(AiChatError::new(
                "AI_SESSION_BUSY",
                "Session already has an active generation",
            ));
        }
        tasks.insert(
            message_id.into(),
            ActiveTask {
                session_id: session_id.into(),
                cancel: Some(cancel),
                completion,
            },
        );
        Ok(())
    }

    fn remove_reservation(&self, message_id: &str) {
        if let Ok(mut tasks) = self.inner.tasks.lock() {
            tasks.remove(message_id);
        }
    }

    fn insert_send_rows(
        &self,
        session_id: &str,
        assistant_id: &str,
        user_content: Vec<ContentPart>,
    ) -> Result<(), AiChatError> {
        let now = now_ms();
        self.inner.store.insert_message(MessageRow {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.into(),
            role: "user".into(),
            content_json: serialize_content(&user_content)?,
            model_id: None,
            status: "done".into(),
            error_message: None,
            prompt_tokens: None,
            completion_tokens: None,
            created_at: now,
            finished_at: Some(now),
        })?;
        let model_id = self
            .inner
            .store
            .get_session(session_id)?
            .and_then(|session| session.current_model_id)
            .ok_or_else(|| AiChatError::new("AI_MODEL_REQUIRED", "Session has no model"))?;
        self.insert_assistant(session_id, assistant_id, &model_id)
    }

    fn insert_assistant(
        &self,
        session_id: &str,
        assistant_id: &str,
        model_id: &str,
    ) -> Result<(), AiChatError> {
        self.inner.store.insert_message(MessageRow {
            id: assistant_id.into(),
            session_id: session_id.into(),
            role: "assistant".into(),
            content_json: "[]".into(),
            model_id: Some(model_id.into()),
            status: "streaming".into(),
            error_message: None,
            prompt_tokens: None,
            completion_tokens: None,
            created_at: now_ms(),
            finished_at: None,
        })?;
        self.inner.store.touch_session(session_id)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_generation(
        &self,
        session: SessionRow,
        model: ModelRow,
        provider: Arc<dyn ChatProvider>,
        message_id: String,
        excluded_ids: Vec<String>,
        cancel_rx: oneshot::Receiver<()>,
        completion: watch::Sender<bool>,
    ) {
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let _permit = match inner.concurrency.clone().acquire_owned().await {
                Ok(permit) => permit,
                Err(_) => return,
            };
            let request = build_request(&inner, &session, &model, &excluded_ids);
            let result = match request {
                Ok(request) => {
                    let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
                    let provider_task = tokio::spawn(async move {
                        provider.stream_chat(request, delta_tx, cancel_rx).await
                    });
                    let mut sequence = 0u64;
                    while let Some(ChatDelta::Text(text)) = delta_rx.recv().await {
                        if inner.store.append_message_delta(&message_id, &text).is_ok() {
                            sequence += 1;
                            inner.events.emit(AiMessageEvent::Delta {
                                session_id: session.id.clone(),
                                message_id: message_id.clone(),
                                sequence,
                                text,
                            });
                        }
                    }
                    let provider_result = provider_task.await.unwrap_or_else(|_| {
                        Err(ProviderError::Network("Provider task failed".into()))
                    });
                    finish(
                        &inner,
                        &session.id,
                        &message_id,
                        sequence,
                        provider_result.map_err(AiChatError::from),
                    )
                }
                Err(error) => finish(&inner, &session.id, &message_id, 0, Err(error)),
            };
            let _ = result;
            if let Ok(mut tasks) = inner.tasks.lock() {
                tasks.remove(&message_id);
            }
            let _ = completion.send(true);
        });
    }
}

fn build_request(
    inner: &EngineInner,
    session: &SessionRow,
    model: &ModelRow,
    excluded_ids: &[String],
) -> Result<ChatRequest, AiChatError> {
    let mut messages = Vec::new();
    for message in inner.store.list_messages(&session.id)? {
        if excluded_ids.contains(&message.id)
            || !matches!(message.role.as_str(), "user" | "assistant")
            || message.status != "done"
        {
            continue;
        }
        let content: Vec<ContentPart> = serde_json::from_str(&message.content_json)
            .map_err(|_| AiChatError::new("AI_CONTENT_INVALID", "Stored message is invalid"))?;
        let mut provider_content = Vec::new();
        for part in content {
            match part {
                ContentPart::Text { text } => provider_content.push(ChatContentPart::Text(text)),
                ContentPart::Image {
                    attachment_id,
                    mime,
                    ..
                } => provider_content.push(ChatContentPart::Image {
                    bytes: inner.attachments.load(&attachment_id)?,
                    mime,
                }),
            }
        }
        messages.push(ChatMessage {
            role: message.role,
            content: provider_content,
        });
    }
    Ok(ChatRequest {
        model_id: model.model_id.clone(),
        messages,
        system_prompt: (!session.system_prompt.is_empty()).then(|| session.system_prompt.clone()),
        temperature: model.temperature,
        max_tokens: model.max_tokens,
    })
}

fn finish(
    inner: &EngineInner,
    session_id: &str,
    message_id: &str,
    sequence: u64,
    result: Result<crate::providers::ChatFinal, AiChatError>,
) -> Result<(), AiChatError> {
    let (status, prompt_tokens, completion_tokens, error) = match result {
        Ok(final_result) => (
            "done",
            final_result.prompt_tokens.unwrap_or(0),
            final_result.completion_tokens.unwrap_or(0),
            None,
        ),
        Err(error) if error.code == "AI_CANCELLED" => ("cancelled", 0, 0, None),
        Err(error) => ("error", 0, 0, Some(error.code.to_string())),
    };
    inner.store.update_message_status(
        message_id,
        status,
        error.as_deref(),
        (prompt_tokens != 0).then_some(prompt_tokens),
        (completion_tokens != 0).then_some(completion_tokens),
        Some(now_ms()),
    )?;
    inner.events.emit(AiMessageEvent::Finished {
        session_id: session_id.into(),
        message_id: message_id.into(),
        sequence: sequence + 1,
        status: status.into(),
        prompt_tokens,
        completion_tokens,
        error,
    });
    Ok(())
}

fn serialize_content(content: &[ContentPart]) -> Result<String, AiChatError> {
    serde_json::to_string(content)
        .map_err(|_| AiChatError::new("AI_CONTENT_INVALID", "Unable to store message"))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}
