use futures_util::StreamExt;
use tokio::sync::{mpsc, oneshot};

use super::{
    assemble_utf8_frames, bounded_error_body, image_base64, ChatContentPart, ChatDelta, ChatFinal,
    ChatProvider, ChatRequest, ProviderError, ProviderFuture, ProviderModelInfo,
};

pub struct AnthropicProvider {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(base_url: String, api_key: String, client: reqwest::Client) -> Self {
        Self {
            base_url,
            api_key,
            client,
        }
    }

    async fn send_stream(
        &self,
        request: ChatRequest,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
        mut cancel_rx: oneshot::Receiver<()>,
    ) -> Result<ChatFinal, ProviderError> {
        let mut messages = Vec::new();
        for message in request.messages {
            let content: Vec<_> = message
                .content
                .into_iter()
                .map(|part| match part {
                    ChatContentPart::Text(text) => {
                        serde_json::json!({ "type": "text", "text": text })
                    }
                    ChatContentPart::Image { bytes, mime } => serde_json::json!({
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": mime,
                            "data": image_base64(&bytes)
                        }
                    }),
                })
                .collect();
            messages.push(serde_json::json!({ "role": message.role, "content": content }));
        }
        let mut body = serde_json::json!({
            "model": request.model_id,
            "messages": messages,
            "stream": true,
            "max_tokens": request.max_tokens.unwrap_or(4096)
        });
        if let Some(prompt) = request.system_prompt.filter(|value| !value.is_empty()) {
            body["system"] = prompt.into();
        }
        if let Some(temperature) = request.temperature {
            body["temperature"] = temperature.into();
        }

        let send = self
            .client
            .post(format!("{}/messages", self.base_url.trim_end_matches('/')))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .header("accept", "text/event-stream")
            .json(&body)
            .send();
        tokio::pin!(send);
        let response = tokio::select! {
            _ = &mut cancel_rx => return Err(ProviderError::Cancelled),
            response = &mut send => response.map_err(ProviderError::reqwest)?,
        };
        if !response.status().is_success() {
            let status = response.status().as_u16();
            return Err(ProviderError::http(
                status,
                bounded_error_body(response).await,
            ));
        }

        let mut stream = response.bytes_stream();
        let mut buffer = Vec::new();
        let mut final_result = ChatFinal::default();
        loop {
            tokio::select! {
                _ = &mut cancel_rx => return Err(ProviderError::Cancelled),
                chunk = stream.next() => {
                    let Some(chunk) = chunk else { break };
                    buffer.extend_from_slice(&chunk.map_err(ProviderError::reqwest)?);
                    for event in assemble_utf8_frames(&mut buffer, b"\n\n") {
                        let mut event_type = "";
                        let mut data = String::new();
                        for line in event.lines() {
                            if let Some(value) = line.strip_prefix("event: ") {
                                event_type = value.trim();
                            } else if let Some(value) = line.strip_prefix("data: ") {
                                data.push_str(value.trim());
                            }
                        }
                        match parse_anthropic_event(event_type, &data) {
                            AnthropicEvent::Text(text) => {
                                let _ = delta_tx.send(ChatDelta::Text(text));
                            }
                            AnthropicEvent::InputTokens(value) => {
                                final_result.prompt_tokens = Some(value);
                            }
                            AnthropicEvent::OutputTokens(value) => {
                                final_result.completion_tokens = Some(value);
                            }
                            AnthropicEvent::Done => return Ok(final_result),
                            AnthropicEvent::Ignore => {}
                        }
                    }
                }
            }
        }
        Ok(final_result)
    }
}

impl ChatProvider for AnthropicProvider {
    fn stream_chat<'a>(
        &'a self,
        request: ChatRequest,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
        cancel_rx: oneshot::Receiver<()>,
    ) -> ProviderFuture<'a, Result<ChatFinal, ProviderError>> {
        Box::pin(self.send_stream(request, delta_tx, cancel_rx))
    }

    fn list_models<'a>(
        &'a self,
    ) -> ProviderFuture<'a, Result<Vec<ProviderModelInfo>, ProviderError>> {
        Box::pin(async {
            Ok([
                "claude-opus-4-1-20250805",
                "claude-sonnet-4-5-20250929",
                "claude-3-5-haiku-20241022",
                "claude-3-5-sonnet-20241022",
                "claude-3-opus-20240229",
                "claude-3-haiku-20240307",
            ]
            .into_iter()
            .map(|id| ProviderModelInfo {
                id: id.into(),
                display_name: id.into(),
            })
            .collect())
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnthropicEvent {
    Text(String),
    InputTokens(i64),
    OutputTokens(i64),
    Done,
    Ignore,
}

pub fn parse_anthropic_event(event_type: &str, data: &str) -> AnthropicEvent {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
        return AnthropicEvent::Ignore;
    };
    match event_type {
        "content_block_delta" => value["delta"]["text"]
            .as_str()
            .filter(|_| value["delta"]["type"] == "text_delta")
            .map(|text| AnthropicEvent::Text(text.into()))
            .unwrap_or(AnthropicEvent::Ignore),
        "message_start" => value["message"]["usage"]["input_tokens"]
            .as_i64()
            .map(AnthropicEvent::InputTokens)
            .unwrap_or(AnthropicEvent::Ignore),
        "message_delta" => value["usage"]["output_tokens"]
            .as_i64()
            .map(AnthropicEvent::OutputTokens)
            .unwrap_or(AnthropicEvent::Ignore),
        "message_stop" => AnthropicEvent::Done,
        _ => AnthropicEvent::Ignore,
    }
}
