use futures_util::StreamExt;
use tokio::sync::{mpsc, oneshot};

use super::{
    assemble_utf8_frames, bounded_error_body, image_base64, ChatContentPart, ChatDelta, ChatFinal,
    ChatProvider, ChatRequest, ProviderError, ProviderFuture, ProviderModelInfo,
};

pub struct OllamaProvider {
    base_url: String,
    client: reqwest::Client,
}

impl OllamaProvider {
    pub fn new(base_url: String, client: reqwest::Client) -> Self {
        Self { base_url, client }
    }

    async fn send_stream(
        &self,
        request: ChatRequest,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
        mut cancel_rx: oneshot::Receiver<()>,
    ) -> Result<ChatFinal, ProviderError> {
        let mut messages = Vec::new();
        if let Some(prompt) = request.system_prompt.filter(|value| !value.is_empty()) {
            messages.push(serde_json::json!({ "role": "system", "content": prompt }));
        }
        for message in request.messages {
            let mut text = String::new();
            let mut images = Vec::new();
            for part in message.content {
                match part {
                    ChatContentPart::Text(value) => text.push_str(&value),
                    ChatContentPart::Image { bytes, .. } => images.push(image_base64(&bytes)),
                }
            }
            let mut value = serde_json::json!({ "role": message.role, "content": text });
            if !images.is_empty() {
                value["images"] = images.into();
            }
            messages.push(value);
        }
        let mut options = serde_json::json!({});
        if let Some(temperature) = request.temperature {
            options["temperature"] = temperature.into();
        }
        if let Some(max_tokens) = request.max_tokens {
            options["num_predict"] = max_tokens.into();
        }
        let body = serde_json::json!({
            "model": request.model_id,
            "messages": messages,
            "stream": true,
            "options": options
        });

        let send = self
            .client
            .post(format!("{}/api/chat", self.base_url.trim_end_matches('/')))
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
        loop {
            tokio::select! {
                _ = &mut cancel_rx => return Err(ProviderError::Cancelled),
                chunk = stream.next() => {
                    let Some(chunk) = chunk else { break };
                    buffer.extend_from_slice(&chunk.map_err(ProviderError::reqwest)?);
                    for line in assemble_utf8_frames(&mut buffer, b"\n") {
                        match parse_ollama_line(&line) {
                            OllamaLine::Text(text) => {
                                let _ = delta_tx.send(ChatDelta::Text(text));
                            }
                            OllamaLine::Final { prompt, completion } => {
                                return Ok(ChatFinal {
                                    prompt_tokens: Some(prompt),
                                    completion_tokens: Some(completion),
                                });
                            }
                            OllamaLine::Ignore => {}
                        }
                    }
                }
            }
        }
        Ok(ChatFinal::default())
    }

    async fn fetch_models(&self) -> Result<Vec<ProviderModelInfo>, ProviderError> {
        let response = self
            .client
            .get(format!("{}/api/tags", self.base_url.trim_end_matches('/')))
            .send()
            .await
            .map_err(ProviderError::reqwest)?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            return Err(ProviderError::http(
                status,
                bounded_error_body(response).await,
            ));
        }
        let value: serde_json::Value = response
            .json()
            .await
            .map_err(|error| ProviderError::parse(error.to_string()))?;
        Ok(value["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["name"].as_str())
            .map(|name| ProviderModelInfo {
                id: name.into(),
                display_name: name.into(),
            })
            .collect())
    }
}

impl ChatProvider for OllamaProvider {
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
pub enum OllamaLine {
    Text(String),
    Final { prompt: i64, completion: i64 },
    Ignore,
}

pub fn parse_ollama_line(line: &str) -> OllamaLine {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
        return OllamaLine::Ignore;
    };
    if value["done"].as_bool().unwrap_or(false) {
        return OllamaLine::Final {
            prompt: value["prompt_eval_count"].as_i64().unwrap_or(0),
            completion: value["eval_count"].as_i64().unwrap_or(0),
        };
    }
    value["message"]["content"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(|text| OllamaLine::Text(text.into()))
        .unwrap_or(OllamaLine::Ignore)
}
