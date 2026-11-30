use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast;

use crate::attachments::{AttachmentError, AttachmentStore};
use crate::chat::{
    AiChatEngine, AiChatError, AiMessageEvent, EventSink, HttpProviderFactory, ProviderFactory,
};
use crate::models::{ConfigExport, ContentPart, SessionRow, SessionSummary};
use crate::protocol::{parse_request, AiRequest, ProtocolError, SessionExportFormat};
use crate::providers::ProviderError;
use crate::storage::{AiStore, StorageError};
use crate::transport::ServiceError;

pub struct AiService {
    store: Arc<AiStore>,
    engine: AiChatEngine,
    providers: Arc<dyn ProviderFactory>,
    attachments: Arc<AttachmentStore>,
    events: broadcast::Sender<AiMessageEvent>,
}

impl AiService {
    pub fn new(root_directory: impl AsRef<Path>) -> Result<Self, ServiceError> {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .read_timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|_| {
                ServiceError::new("AI_SERVICE_START_FAILED", "Unable to create AI HTTP client")
            })?;
        Self::with_dependencies(root_directory, Arc::new(HttpProviderFactory::new(client)))
    }

    pub fn with_dependencies(
        root_directory: impl AsRef<Path>,
        providers: Arc<dyn ProviderFactory>,
    ) -> Result<Self, ServiceError> {
        let root_directory = root_directory.as_ref();
        let store = Arc::new(AiStore::new(root_directory).map_err(service_error)?);
        let attachments =
            Arc::new(AttachmentStore::new(root_directory, store.clone()).map_err(service_error)?);
        let (events, _) = broadcast::channel(256);
        let engine = AiChatEngine::with_attachment_loader(
            store.clone(),
            providers.clone(),
            Arc::new(ServiceEventSink(events.clone())),
            attachments.clone(),
        );
        Ok(Self {
            store,
            engine,
            providers,
            attachments,
            events,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AiMessageEvent> {
        self.events.subscribe()
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value, ServiceError> {
        let response = match parse_request(method, params).map_err(service_error)? {
            AiRequest::ProvidersList(_) => to_value(self.store.list_providers()?)?,
            AiRequest::ProvidersUpsert(params) => {
                to_value(self.store.upsert_provider(params.provider)?)?
            }
            AiRequest::ProvidersDelete(params) => {
                self.store.delete_provider(&params.id)?;
                Value::Null
            }
            AiRequest::ProviderModelsFetch(params) => {
                let provider = self
                    .store
                    .get_provider(&params.provider_id)?
                    .ok_or_else(|| {
                        ServiceError::new("AI_PROVIDER_NOT_FOUND", "Provider was not found")
                    })?;
                let client = self.providers.create(&provider).map_err(service_error)?;
                to_value(client.list_models().await.map_err(service_error)?)?
            }
            AiRequest::ModelsList(params) => {
                to_value(self.store.list_models(params.provider_id.as_deref())?)?
            }
            AiRequest::ModelsUpsert(params) => to_value(self.store.upsert_model(params.model)?)?,
            AiRequest::ModelsDelete(params) => {
                self.store.delete_model(&params.id)?;
                Value::Null
            }
            AiRequest::SessionsList(params) => {
                to_value(self.store.list_sessions(params.search.as_deref())?)?
            }
            AiRequest::SessionsCreate(params) => {
                let now = now_ms();
                to_value(self.store.create_session(SessionRow {
                    id: uuid::Uuid::new_v4().to_string(),
                    title: params.title.unwrap_or_else(|| "New chat".into()),
                    system_prompt: String::new(),
                    current_model_id: params.model_id,
                    created_at: now,
                    updated_at: now,
                })?)?
            }
            AiRequest::SessionsGet(params) => to_value(self.store.session_summary(&params.id)?)?,
            AiRequest::SessionsUpdate(params) => to_value(self.store.update_session(
                &params.id,
                params.title,
                params.system_prompt,
                params.model_id.map(Some),
            )?)?,
            AiRequest::SessionsDelete(params) => {
                let attachment_ids = self.attachments.referenced_by_session(&params.id)?;
                self.engine.delete_session(&params.id).await?;
                self.attachments.remove_unreferenced(&attachment_ids)?;
                Value::Null
            }
            AiRequest::MessagesSend(params) => to_value(
                self.engine
                    .send(&params.session_id, params.user_content)
                    .await?,
            )?,
            AiRequest::MessagesCancel(params) => {
                to_value(self.engine.cancel(&params.assistant_message_id))?
            }
            AiRequest::MessagesRetry(params) => {
                to_value(self.engine.retry(&params.assistant_message_id).await?)?
            }
            AiRequest::SessionsExport(params) => {
                let summary = self.store.session_summary(&params.session_id)?;
                let exported = match params.format {
                    SessionExportFormat::Json => {
                        serde_json::to_string_pretty(&summary).map_err(|_| serialization_error())?
                    }
                    SessionExportFormat::Markdown => export_markdown(&summary)?,
                };
                to_value(exported)?
            }
            AiRequest::ConfigExport(params) => {
                let config = self.store.export_config(params.include_keys)?;
                let json =
                    serde_json::to_string_pretty(&config).map_err(|_| serialization_error())?;
                to_value(json)?
            }
            AiRequest::ConfigImport(params) => {
                let config: ConfigExport = serde_json::from_str(&params.json).map_err(|_| {
                    ServiceError::new("AI_INVALID_PARAMS", "Invalid AI configuration")
                })?;
                to_value(self.store.import_config(config)?)?
            }
            AiRequest::AttachmentsImport(params) => to_value(self.attachments.import(
                params.source_path,
                &params.name,
                &params.mime,
            )?)?,
        };
        Ok(response)
    }

    pub async fn shutdown(&self) {
        self.engine.shutdown().await;
    }
}

struct ServiceEventSink(broadcast::Sender<AiMessageEvent>);

impl EventSink for ServiceEventSink {
    fn emit(&self, event: AiMessageEvent) {
        let _ = self.0.send(event);
    }
}

fn export_markdown(summary: &SessionSummary) -> Result<String, ServiceError> {
    let mut output = format!("# {}\n\n", summary.session.title);
    for message in &summary.messages {
        let role = if message.role == "user" {
            "User"
        } else {
            "Assistant"
        };
        output.push_str(&format!("## {role}\n\n"));
        let content: Vec<ContentPart> =
            serde_json::from_str(&message.content_json).map_err(|_| serialization_error())?;
        for part in content {
            match part {
                ContentPart::Text { text } => {
                    output.push_str(&text);
                    output.push_str("\n\n");
                }
                ContentPart::Image { name, .. } => {
                    output.push_str(&format!("[Image: {name}]\n\n"));
                }
            }
        }
        if let Some(error) = &message.error_message {
            output.push_str(&format!("Error: {error}\n\n"));
        }
    }
    Ok(output)
}

fn to_value<T: Serialize>(value: T) -> Result<Value, ServiceError> {
    serde_json::to_value(value).map_err(|_| serialization_error())
}

fn serialization_error() -> ServiceError {
    ServiceError::new("AI_RESPONSE_INVALID", "Unable to serialize AI response")
}

fn service_error<E: IntoServiceError>(error: E) -> ServiceError {
    error.into_service_error()
}

trait IntoServiceError {
    fn into_service_error(self) -> ServiceError;
}

impl IntoServiceError for StorageError {
    fn into_service_error(self) -> ServiceError {
        ServiceError::new(self.code, self.message)
    }
}

impl IntoServiceError for ProtocolError {
    fn into_service_error(self) -> ServiceError {
        ServiceError::new(self.code, self.message)
    }
}

impl IntoServiceError for AiChatError {
    fn into_service_error(self) -> ServiceError {
        ServiceError::new(self.code, self.message)
    }
}

impl IntoServiceError for AttachmentError {
    fn into_service_error(self) -> ServiceError {
        ServiceError::new(self.code, self.message)
    }
}

impl IntoServiceError for ProviderError {
    fn into_service_error(self) -> ServiceError {
        let error = AiChatError::from(self);
        ServiceError::new(error.code, error.message)
    }
}

impl From<StorageError> for ServiceError {
    fn from(error: StorageError) -> Self {
        error.into_service_error()
    }
}

impl From<AiChatError> for ServiceError {
    fn from(error: AiChatError) -> Self {
        error.into_service_error()
    }
}

impl From<AttachmentError> for ServiceError {
    fn from(error: AttachmentError) -> Self {
        error.into_service_error()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}
