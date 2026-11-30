use std::time::Duration;

use atnetwork::providers::anthropic::{parse_anthropic_event, AnthropicEvent, AnthropicProvider};
use atnetwork::providers::ollama::{parse_ollama_line, OllamaLine};
use atnetwork::providers::openai::{parse_sse_frame, OpenAiFrame, OpenAiProvider};
use atnetwork::providers::{assemble_utf8_frames, ChatProvider, ChatRequest, ProviderError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

async fn fixture_server(status: u16, body: Vec<u8>, delay: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 4096];
        let _ = socket.read(&mut request).await;
        let reason = if status == 200 { "OK" } else { "Error" };
        let headers = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        socket.write_all(headers.as_bytes()).await.unwrap();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        let _ = socket.write_all(&body).await;
    });
    format!("http://{address}")
}

async fn fixture_slow_error_body() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 4096];
        let _ = socket.read(&mut request).await;
        socket
            .write_all(
                b"HTTP/1.1 500 Error\r\nContent-Type: text/plain\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        socket.write_all(&vec![b'x'; 4096]).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
    });
    format!("http://{address}")
}

fn empty_request() -> ChatRequest {
    ChatRequest {
        model_id: "gpt-5".into(),
        messages: vec![],
        system_prompt: None,
        temperature: None,
        max_tokens: None,
    }
}

#[test]
fn parses_all_three_stream_formats_and_split_utf8() {
    assert_eq!(
        parse_sse_frame(r#"data: {"choices":[{"delta":{"content":"hello"}}]}"#),
        OpenAiFrame::Text("hello".into())
    );
    assert_eq!(
        parse_sse_frame(
            r#"data: {"choices":[{"delta":{}}],"usage":{"prompt_tokens":3,"completion_tokens":7}}"#
        ),
        OpenAiFrame::Usage {
            prompt: 3,
            completion: 7
        }
    );
    assert_eq!(parse_sse_frame("data: [DONE]"), OpenAiFrame::Done);
    assert_eq!(
        parse_anthropic_event(
            "content_block_delta",
            r#"{"delta":{"type":"text_delta","text":"world"}}"#
        ),
        AnthropicEvent::Text("world".into())
    );
    assert_eq!(
        parse_anthropic_event(
            "message_start",
            r#"{"message":{"usage":{"input_tokens":12}}}"#
        ),
        AnthropicEvent::InputTokens(12)
    );
    assert_eq!(
        parse_anthropic_event("message_delta", r#"{"usage":{"output_tokens":50}}"#),
        AnthropicEvent::OutputTokens(50)
    );
    assert_eq!(
        parse_anthropic_event("message_stop", "{}"),
        AnthropicEvent::Done
    );
    assert_eq!(
        parse_ollama_line(r#"{"message":{"content":"local"},"done":false}"#),
        OllamaLine::Text("local".into())
    );
    assert_eq!(
        parse_ollama_line(r#"{"done":true,"prompt_eval_count":10,"eval_count":20}"#),
        OllamaLine::Final {
            prompt: 10,
            completion: 20
        }
    );

    let bytes = "data: 你好\n\n".as_bytes();
    let mut buffer = bytes[..4].to_vec();
    assert!(assemble_utf8_frames(&mut buffer, b"\n\n").is_empty());
    buffer.extend_from_slice(&bytes[4..]);
    assert_eq!(
        assemble_utf8_frames(&mut buffer, b"\n\n"),
        vec!["data: 你好\n\n"]
    );
}

#[tokio::test]
async fn anthropic_preserves_the_migrated_model_catalog() {
    let provider = AnthropicProvider::new(
        "https://api.anthropic.com/v1".into(),
        "secret".into(),
        reqwest::Client::new(),
    );

    let models = provider.list_models().await.unwrap();
    let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();

    assert_eq!(
        ids,
        vec![
            "claude-opus-4-1-20250805",
            "claude-sonnet-4-5-20250929",
            "claude-3-5-haiku-20241022",
            "claude-3-5-sonnet-20241022",
            "claude-3-opus-20240229",
            "claude-3-haiku-20240307",
        ]
    );
}

#[tokio::test]
async fn openai_model_discovery_uses_the_injected_http_client() {
    let base_url = fixture_server(
        200,
        br#"{"data":[{"id":"gpt-5"},{"id":"gpt-4.1"}]}"#.to_vec(),
        Duration::ZERO,
    )
    .await;
    let provider = OpenAiProvider::new(base_url, "secret".into(), reqwest::Client::new());

    let models = provider.list_models().await.unwrap();

    assert_eq!(models.len(), 2);
    assert_eq!(models[0].id, "gpt-5");
    assert_eq!(models[1].display_name, "gpt-4.1");
}

#[tokio::test]
async fn provider_http_errors_and_public_messages_are_bounded() {
    let base_url = fixture_server(500, vec![b'x'; 5000], Duration::ZERO).await;
    let provider = OpenAiProvider::new(base_url, "secret".into(), reqwest::Client::new());

    let error = provider.list_models().await.unwrap_err();

    let ProviderError::Http { status, body } = error else {
        panic!("expected HTTP error");
    };
    assert_eq!(status, 500);
    assert_eq!(body.len(), 4096);
    assert!(ProviderError::http(500, body).to_string().chars().count() <= 2048);
}

#[tokio::test]
async fn provider_stops_reading_an_error_body_at_four_kibibytes() {
    let base_url = fixture_slow_error_body().await;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(200))
        .build()
        .unwrap();
    let provider = OpenAiProvider::new(base_url, "secret".into(), client);

    let error = provider.list_models().await.unwrap_err();

    let ProviderError::Http { status, body } = error else {
        panic!("expected HTTP error");
    };
    assert_eq!(status, 500);
    assert_eq!(body.len(), 4096);
}

#[tokio::test]
async fn provider_timeout_is_stable() {
    let base_url =
        fixture_server(200, br#"{"data":[]}"#.to_vec(), Duration::from_millis(200)).await;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(30))
        .build()
        .unwrap();
    let provider = OpenAiProvider::new(base_url, "secret".into(), client);

    match provider.list_models().await {
        Err(ProviderError::Timeout) => {}
        other => panic!("expected timeout, got {other:?}"),
    }
}

#[tokio::test]
async fn cancelling_a_stream_stops_before_the_delayed_body() {
    let body = b"data: [DONE]\n\n".to_vec();
    let base_url = fixture_server(200, body, Duration::from_secs(1)).await;
    let provider = OpenAiProvider::new(base_url, "secret".into(), reqwest::Client::new());
    let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
    let (cancel_tx, cancel_rx) = oneshot::channel();

    let generation = tokio::spawn(async move {
        provider
            .stream_chat(empty_request(), delta_tx, cancel_rx)
            .await
    });
    tokio::time::sleep(Duration::from_millis(30)).await;
    cancel_tx.send(()).unwrap();

    assert!(matches!(
        generation.await.unwrap(),
        Err(ProviderError::Cancelled)
    ));
    assert!(delta_rx.try_recv().is_err());
}
