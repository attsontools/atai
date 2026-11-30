use std::net::IpAddr;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::models::{ConfigExport, ContentPart, ModelRow, ProviderRow};

pub const AI_METHODS: [&str; 19] = [
    "ai.providers.list",
    "ai.providers.upsert",
    "ai.providers.delete",
    "ai.providers.models.fetch",
    "ai.models.list",
    "ai.models.upsert",
    "ai.models.delete",
    "ai.sessions.list",
    "ai.sessions.create",
    "ai.sessions.get",
    "ai.sessions.update",
    "ai.sessions.delete",
    "ai.messages.send",
    "ai.messages.cancel",
    "ai.messages.retry",
    "ai.sessions.export",
    "ai.config.export",
    "ai.config.import",
    "ai.attachments.import",
];

pub const AI_INVALID_PARAMS: &str = "AI_INVALID_PARAMS";
pub const NATIVE_SERVICE_METHOD_NOT_FOUND: &str = "NATIVE_SERVICE_METHOD_NOT_FOUND";

const MAX_ID_CHARS: usize = 128;
const MAX_NAME_CHARS: usize = 256;
const MAX_SEARCH_CHARS: usize = 256;
const MAX_URL_CHARS: usize = 2048;
const MAX_API_KEY_CHARS: usize = 8192;
const MAX_JSON_BYTES: usize = 64 * 1024;
const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;
const MAX_MESSAGE_PARTS: usize = 32;
const MAX_MESSAGE_TEXT_CHARS: usize = 1024 * 1024;
const MAX_SOURCE_PATH_CHARS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolError {
    pub code: &'static str,
    pub message: String,
}

impl ProtocolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into().chars().take(2048).collect(),
        }
    }

    fn invalid() -> Self {
        Self::new(AI_INVALID_PARAMS, "Invalid AI request parameters")
    }
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ProtocolError {}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EmptyParams {}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IdParams {
    pub id: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProviderUpsertParams {
    pub provider: ProviderRow,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderModelsFetchParams {
    pub provider_id: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelsListParams {
    pub provider_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ModelUpsertParams {
    pub model: ModelRow,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SessionsListParams {
    pub search: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionCreateParams {
    pub title: Option<String>,
    pub model_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionUpdateParams {
    pub id: String,
    pub title: Option<String>,
    pub system_prompt: Option<String>,
    pub model_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MessagesSendParams {
    pub session_id: String,
    pub user_content: Vec<ContentPart>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssistantMessageParams {
    pub assistant_message_id: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SessionExportFormat {
    Markdown,
    Json,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionExportParams {
    pub session_id: String,
    pub format: SessionExportFormat,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigExportParams {
    pub include_keys: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConfigImportParams {
    pub json: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachmentImportParams {
    pub source_path: String,
    pub name: String,
    pub mime: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AiRequest {
    ProvidersList(EmptyParams),
    ProvidersUpsert(ProviderUpsertParams),
    ProvidersDelete(IdParams),
    ProviderModelsFetch(ProviderModelsFetchParams),
    ModelsList(ModelsListParams),
    ModelsUpsert(ModelUpsertParams),
    ModelsDelete(IdParams),
    SessionsList(SessionsListParams),
    SessionsCreate(SessionCreateParams),
    SessionsGet(IdParams),
    SessionsUpdate(SessionUpdateParams),
    SessionsDelete(IdParams),
    MessagesSend(MessagesSendParams),
    MessagesCancel(AssistantMessageParams),
    MessagesRetry(AssistantMessageParams),
    SessionsExport(SessionExportParams),
    ConfigExport(ConfigExportParams),
    ConfigImport(ConfigImportParams),
    AttachmentsImport(AttachmentImportParams),
}

impl AiRequest {
    pub fn method(&self) -> &'static str {
        match self {
            Self::ProvidersList(_) => AI_METHODS[0],
            Self::ProvidersUpsert(_) => AI_METHODS[1],
            Self::ProvidersDelete(_) => AI_METHODS[2],
            Self::ProviderModelsFetch(_) => AI_METHODS[3],
            Self::ModelsList(_) => AI_METHODS[4],
            Self::ModelsUpsert(_) => AI_METHODS[5],
            Self::ModelsDelete(_) => AI_METHODS[6],
            Self::SessionsList(_) => AI_METHODS[7],
            Self::SessionsCreate(_) => AI_METHODS[8],
            Self::SessionsGet(_) => AI_METHODS[9],
            Self::SessionsUpdate(_) => AI_METHODS[10],
            Self::SessionsDelete(_) => AI_METHODS[11],
            Self::MessagesSend(_) => AI_METHODS[12],
            Self::MessagesCancel(_) => AI_METHODS[13],
            Self::MessagesRetry(_) => AI_METHODS[14],
            Self::SessionsExport(_) => AI_METHODS[15],
            Self::ConfigExport(_) => AI_METHODS[16],
            Self::ConfigImport(_) => AI_METHODS[17],
            Self::AttachmentsImport(_) => AI_METHODS[18],
        }
    }
}

pub fn parse_request(method: &str, params: Value) -> Result<AiRequest, ProtocolError> {
    let request = match method {
        "ai.providers.list" => AiRequest::ProvidersList(decode(params)?),
        "ai.providers.upsert" => AiRequest::ProvidersUpsert(decode(params)?),
        "ai.providers.delete" => AiRequest::ProvidersDelete(decode(params)?),
        "ai.providers.models.fetch" => AiRequest::ProviderModelsFetch(decode(params)?),
        "ai.models.list" => AiRequest::ModelsList(decode(params)?),
        "ai.models.upsert" => AiRequest::ModelsUpsert(decode(params)?),
        "ai.models.delete" => AiRequest::ModelsDelete(decode(params)?),
        "ai.sessions.list" => AiRequest::SessionsList(decode(params)?),
        "ai.sessions.create" => AiRequest::SessionsCreate(decode(params)?),
        "ai.sessions.get" => AiRequest::SessionsGet(decode(params)?),
        "ai.sessions.update" => AiRequest::SessionsUpdate(decode(params)?),
        "ai.sessions.delete" => AiRequest::SessionsDelete(decode(params)?),
        "ai.messages.send" => AiRequest::MessagesSend(decode(params)?),
        "ai.messages.cancel" => AiRequest::MessagesCancel(decode(params)?),
        "ai.messages.retry" => AiRequest::MessagesRetry(decode(params)?),
        "ai.sessions.export" => AiRequest::SessionsExport(decode(params)?),
        "ai.config.export" => AiRequest::ConfigExport(decode(params)?),
        "ai.config.import" => AiRequest::ConfigImport(decode(params)?),
        "ai.attachments.import" => AiRequest::AttachmentsImport(decode(params)?),
        _ => {
            return Err(ProtocolError::new(
                NATIVE_SERVICE_METHOD_NOT_FOUND,
                "AI service method not found",
            ))
        }
    };
    validate(&request)?;
    Ok(request)
}

fn decode<T: DeserializeOwned>(params: Value) -> Result<T, ProtocolError> {
    serde_json::from_value(params).map_err(|_| ProtocolError::invalid())
}

fn validate(request: &AiRequest) -> Result<(), ProtocolError> {
    match request {
        AiRequest::ProvidersList(_) | AiRequest::ConfigExport(_) => Ok(()),
        AiRequest::ProvidersUpsert(params) => validate_provider(&params.provider),
        AiRequest::ProvidersDelete(params)
        | AiRequest::ModelsDelete(params)
        | AiRequest::SessionsGet(params)
        | AiRequest::SessionsDelete(params) => validate_id(&params.id),
        AiRequest::ProviderModelsFetch(params) => validate_id(&params.provider_id),
        AiRequest::ModelsList(params) => validate_optional_id(params.provider_id.as_deref()),
        AiRequest::ModelsUpsert(params) => validate_model(&params.model),
        AiRequest::SessionsList(params) => {
            validate_optional_text(params.search.as_deref(), MAX_SEARCH_CHARS, true)
        }
        AiRequest::SessionsCreate(params) => {
            validate_optional_text(params.title.as_deref(), MAX_NAME_CHARS, false)?;
            validate_optional_id(params.model_id.as_deref())
        }
        AiRequest::SessionsUpdate(params) => {
            validate_id(&params.id)?;
            validate_optional_text(params.title.as_deref(), MAX_NAME_CHARS, false)?;
            validate_optional_text(params.system_prompt.as_deref(), 64 * 1024, true)?;
            validate_optional_id(params.model_id.as_deref())
        }
        AiRequest::MessagesSend(params) => validate_message(params),
        AiRequest::MessagesCancel(params) | AiRequest::MessagesRetry(params) => {
            validate_id(&params.assistant_message_id)
        }
        AiRequest::SessionsExport(params) => validate_id(&params.session_id),
        AiRequest::ConfigImport(params) => validate_config_import(&params.json),
        AiRequest::AttachmentsImport(params) => validate_attachment_import(params),
    }
}

fn validate_provider(provider: &ProviderRow) -> Result<(), ProtocolError> {
    validate_id(&provider.id)?;
    validate_text(&provider.name, MAX_NAME_CHARS, false)?;
    validate_text(&provider.base_url, MAX_URL_CHARS, false)?;
    validate_text(&provider.api_key, MAX_API_KEY_CHARS, true)?;
    if !matches!(provider.kind.as_str(), "openai" | "anthropic" | "ollama") {
        return Err(ProtocolError::invalid());
    }
    let parsed = Url::parse(&provider.base_url).map_err(|_| ProtocolError::invalid())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ProtocolError::invalid());
    }
    match parsed.scheme() {
        "https" => {}
        "http" if provider.kind == "ollama" && is_loopback(&parsed) => {}
        _ => return Err(ProtocolError::invalid()),
    }
    let extra: Value =
        serde_json::from_str(&provider.extra_json).map_err(|_| ProtocolError::invalid())?;
    if !extra.is_object() || provider.extra_json.len() > MAX_JSON_BYTES {
        return Err(ProtocolError::invalid());
    }
    Ok(())
}

fn is_loopback(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

fn validate_model(model: &ModelRow) -> Result<(), ProtocolError> {
    validate_id(&model.id)?;
    validate_id(&model.provider_id)?;
    validate_text(&model.model_id, MAX_NAME_CHARS, false)?;
    validate_text(&model.display_name, MAX_NAME_CHARS, false)?;
    let capabilities: Vec<String> =
        serde_json::from_str(&model.capabilities).map_err(|_| ProtocolError::invalid())?;
    if capabilities.is_empty()
        || capabilities.len() > 4
        || capabilities
            .iter()
            .any(|value| !matches!(value.as_str(), "text" | "image" | "audio" | "video"))
    {
        return Err(ProtocolError::invalid());
    }
    if model
        .temperature
        .is_some_and(|value| !(0.0..=2.0).contains(&value))
        || model
            .max_tokens
            .is_some_and(|value| !(1..=1_000_000).contains(&value))
    {
        return Err(ProtocolError::invalid());
    }
    Ok(())
}

fn validate_message(params: &MessagesSendParams) -> Result<(), ProtocolError> {
    validate_id(&params.session_id)?;
    if params.user_content.is_empty() || params.user_content.len() > MAX_MESSAGE_PARTS {
        return Err(ProtocolError::invalid());
    }
    for part in &params.user_content {
        match part {
            ContentPart::Text { text } => {
                validate_text(text, MAX_MESSAGE_TEXT_CHARS, true)?;
            }
            ContentPart::Image {
                attachment_id,
                name,
                mime,
            } => {
                validate_id(attachment_id)?;
                validate_text(name, MAX_NAME_CHARS, false)?;
                validate_image_mime(mime)?;
            }
        }
    }
    Ok(())
}

fn validate_config_import(json: &str) -> Result<(), ProtocolError> {
    if json.len() > MAX_IMPORT_BYTES {
        return Err(ProtocolError::invalid());
    }
    let config: ConfigExport = serde_json::from_str(json).map_err(|_| ProtocolError::invalid())?;
    if config.version != 1 || config.providers.len() > 100 || config.models.len() > 1000 {
        return Err(ProtocolError::invalid());
    }
    for provider in &config.providers {
        validate_provider(provider)?;
    }
    for model in &config.models {
        validate_model(model)?;
    }
    Ok(())
}

fn validate_attachment_import(params: &AttachmentImportParams) -> Result<(), ProtocolError> {
    validate_text(&params.source_path, MAX_SOURCE_PATH_CHARS, false)?;
    validate_text(&params.name, MAX_NAME_CHARS, false)?;
    validate_image_mime(&params.mime)
}

fn validate_image_mime(mime: &str) -> Result<(), ProtocolError> {
    if matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
        Ok(())
    } else {
        Err(ProtocolError::invalid())
    }
}

fn validate_id(value: &str) -> Result<(), ProtocolError> {
    validate_text(value, MAX_ID_CHARS, false)
}

fn validate_optional_id(value: Option<&str>) -> Result<(), ProtocolError> {
    value.map_or(Ok(()), validate_id)
}

fn validate_optional_text(
    value: Option<&str>,
    maximum: usize,
    allow_empty: bool,
) -> Result<(), ProtocolError> {
    value.map_or(Ok(()), |value| validate_text(value, maximum, allow_empty))
}

fn validate_text(value: &str, maximum: usize, allow_empty: bool) -> Result<(), ProtocolError> {
    let length = value.chars().count();
    if (!allow_empty && length == 0)
        || length > maximum
        || value.chars().any(|character| character == '\0')
    {
        return Err(ProtocolError::invalid());
    }
    Ok(())
}
