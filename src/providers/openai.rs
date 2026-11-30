use futures_util::StreamExt;
use tokio::sync::{mpsc, oneshot};

use super::{
    assemble_utf8_frames, bounded_error_body, image_base64, ChatContentPart, ChatDelta, ChatFinal,
    ChatProvider, ChatRequest, ProviderError, ProviderFuture, ProviderModelInfo,
};

pub struct OpenAiProvider {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl OpenAiProvider {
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
        if let Some(system_prompt) = request.system_prompt.filter(|value| !value.is_empty()) {
            messages.push(serde_json::json!({ "role": "system", "content": system_prompt }));
        }
        for message in request.messages {
            let mut parts = Vec::new();
            for part in message.content {
                match part {
                    ChatContentPart::Text(text) => {
                        parts.push(serde_json::json!({ "type": "text", "text": text }));
                    }
                    ChatContentPart::Image { bytes, mime } => {
                        let data = image_base64(&bytes);
                        parts.push(serde_json::json!({
                            "type": "image_url",
                            "image_url": { "url": format!("data:{mime};base64,{data}") }
                        }));
                    }
                }
            }
            let content = if parts.len() == 1 && parts[0]["type"] == "text" {
                parts[0]["text"].clone()
            } else {
                serde_json::Value::Array(parts)
            };
            messages.push(serde_json::json!({ "role": message.role, "content": content }));
        }
        let mut body = serde_json::json!({
            "model": request.model_id,
            "messages": messages,
            "stream": true,
            "stream_options": { "include_usage": true }
        });
        if let Some(temperature) = request.temperature {
            body["temperature"] = temperature.into();
        }
        if let Some(max_tokens) = request.max_tokens {
            body["max_tokens"] = max_tokens.into();
        }

        let send = self
            .client
            .post(format!(
                "{}/chat/completions",
                self.base_url.trim_end_matches('/')
            ))
            .bearer_auth(&self.api_key)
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
            let body = bounded_error_body(response).await;
            return Err(ProviderError::http(status, body));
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
                        for line in event.lines() {
                            match parse_sse_frame(line) {
                                OpenAiFrame::Text(text) => {
                                    let _ = delta_tx.send(ChatDelta::Text(text));
                                }
                                OpenAiFrame::Usage { prompt, completion } => {
                                    final_result.prompt_tokens = Some(prompt);
                                    final_result.completion_tokens = Some(completion);
                                }
                                OpenAiFrame::Done => return Ok(final_result),
                                OpenAiFrame::Ignore => {}
                            }
                        }
                    }
                }
            }
        }
        Ok(final_result)
    }

    async fn fetch_models(&self) -> Result<Vec<ProviderModelInfo>, ProviderError> {
        let response = self
            .client
            .get(format!("{}/models", self.base_url.trim_end_matches('/')))
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(ProviderError::reqwest)?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            let body = bounded_error_body(response).await;
            return Err(ProviderError::http(status, body));
        }
        let value: serde_json::Value = response.json().await.map_err(|error| {
            if error.is_timeout() {
                ProviderError::Timeout
            } else {
                ProviderError::parse(error.to_string())
            }
        })?;
        Ok(value["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["id"].as_str())
            .map(|id| ProviderModelInfo {
                id: id.into(),
                display_name: id.into(),
            })
            .collect())
    }
}

impl ChatProvider for OpenAiProvider {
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
        Box::pin(self.fetch_models())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenAiFrame {
    Text(String),
    Usage { prompt: i64, completion: i64 },
    Done,
    Ignore,
}

pub fn parse_sse_frame(line: &str) -> OpenAiFrame {
    let Some(payload) = line
        .trim_end()
        .strip_prefix("data: ")
        .or_else(|| line.trim_end().strip_prefix("data:"))
    else {
        return OpenAiFrame::Ignore;
    };
    let payload = payload.trim();
    if payload == "[DONE]" {
        return OpenAiFrame::Done;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return OpenAiFrame::Ignore;
    };
    if let Some(text) = value["choices"][0]["delta"]["content"]
        .as_str()
        .filter(|text| !text.is_empty())
    {
        return OpenAiFrame::Text(text.into());
    }
    match (
        value["usage"]["prompt_tokens"].as_i64(),
        value["usage"]["completion_tokens"].as_i64(),
    ) {
        (Some(prompt), Some(completion)) => OpenAiFrame::Usage { prompt, completion },
        _ => OpenAiFrame::Ignore,
    }
}
