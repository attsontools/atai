use std::future::Future;
use std::pin::Pin;

use futures_util::StreamExt;
use tokio::sync::{mpsc, oneshot};

pub mod anthropic;
pub mod ollama;
pub mod openai;

pub type ProviderFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderModelInfo {
    pub id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatContentPart {
    Text(String),
    Image { bytes: Vec<u8>, mime: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: Vec<ChatContentPart>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub model_id: String,
    pub messages: Vec<ChatMessage>,
    pub system_prompt: Option<String>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatDelta {
    Text(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatFinal {
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    Http { status: u16, body: String },
    Network(String),
    Parse(String),
    Timeout,
    Cancelled,
}

impl ProviderError {
    pub fn http(status: u16, body: impl Into<String>) -> Self {
        Self::Http {
            status,
            body: body.into().chars().take(4096).collect(),
        }
    }

    pub(crate) fn reqwest(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else {
            Self::Network(error.to_string().chars().take(2048).collect())
        }
    }

    pub(crate) fn parse(message: impl Into<String>) -> Self {
        Self::Parse(message.into().chars().take(2048).collect())
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::Http { status, body } => format!("Provider HTTP {status}: {body}"),
            Self::Network(message) => format!("Provider network error: {message}"),
            Self::Parse(message) => format!("Provider response error: {message}"),
            Self::Timeout => "Provider request timed out".into(),
            Self::Cancelled => "Provider request cancelled".into(),
        };
        write!(
            formatter,
            "{}",
            message.chars().take(2048).collect::<String>()
        )
    }
}

impl std::error::Error for ProviderError {}

pub trait ChatProvider: Send + Sync {
    fn stream_chat<'a>(
        &'a self,
        request: ChatRequest,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
        cancel_rx: oneshot::Receiver<()>,
    ) -> ProviderFuture<'a, Result<ChatFinal, ProviderError>>;

    fn list_models<'a>(
        &'a self,
    ) -> ProviderFuture<'a, Result<Vec<ProviderModelInfo>, ProviderError>>;
}

pub fn assemble_utf8_frames(buffer: &mut Vec<u8>, delimiter: &[u8]) -> Vec<String> {
    let mut frames = Vec::new();
    while let Some(position) = find_subslice(buffer, delimiter) {
        let end = position + delimiter.len();
        let bytes: Vec<u8> = buffer.drain(..end).collect();
        if let Ok(frame) = String::from_utf8(bytes) {
            frames.push(frame);
        }
    }
    frames
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

pub(crate) fn image_base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub(crate) async fn bounded_error_body(response: reqwest::Response) -> String {
    const LIMIT: usize = 4096;

    let mut body = Vec::with_capacity(LIMIT);
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else { break };
        let remaining = LIMIT - body.len();
        body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if body.len() == LIMIT {
            break;
        }
    }
    String::from_utf8_lossy(&body).into_owned()
}
