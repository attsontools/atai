use atnetwork::models::{ContentPart, ProviderRow};
use atnetwork::protocol::{parse_request, AiRequest, AI_METHODS, NATIVE_SERVICE_METHOD_NOT_FOUND};
use serde_json::json;

fn provider(kind: &str, base_url: &str) -> ProviderRow {
    ProviderRow {
        id: "provider-1".into(),
        name: "Provider".into(),
        kind: kind.into(),
        base_url: base_url.into(),
        api_key: "secret".into(),
        extra_json: "{}".into(),
        sort_order: 0,
        created_at: 1,
        updated_at: 1,
    }
}

#[test]
fn parses_the_exact_nineteen_method_contract() {
    let cases = [
        ("ai.providers.list", json!({})),
        (
            "ai.providers.upsert",
            json!({ "provider": provider("openai", "https://api.example.com/v1") }),
        ),
        ("ai.providers.delete", json!({ "id": "provider-1" })),
        (
            "ai.providers.models.fetch",
            json!({ "providerId": "provider-1" }),
        ),
        ("ai.models.list", json!({ "providerId": null })),
        (
            "ai.models.upsert",
            json!({ "model": {
            "id": "model-1", "providerId": "provider-1", "modelId": "gpt-5",
            "displayName": "GPT-5", "capabilities": "[\"text\"]",
            "temperature": 0.7, "maxTokens": 4096, "sortOrder": 0,
            "createdAt": 1, "updatedAt": 1
        } }),
        ),
        ("ai.models.delete", json!({ "id": "model-1" })),
        ("ai.sessions.list", json!({ "search": null })),
        (
            "ai.sessions.create",
            json!({ "title": null, "modelId": null }),
        ),
        ("ai.sessions.get", json!({ "id": "session-1" })),
        (
            "ai.sessions.update",
            json!({
                "id": "session-1", "title": "Title", "systemPrompt": null, "modelId": null
            }),
        ),
        ("ai.sessions.delete", json!({ "id": "session-1" })),
        (
            "ai.messages.send",
            json!({
                "sessionId": "session-1",
                "userContent": [{ "type": "text", "text": "Hello" }]
            }),
        ),
        (
            "ai.messages.cancel",
            json!({ "assistantMessageId": "message-1" }),
        ),
        (
            "ai.messages.retry",
            json!({ "assistantMessageId": "message-1" }),
        ),
        (
            "ai.sessions.export",
            json!({ "sessionId": "session-1", "format": "markdown" }),
        ),
        ("ai.config.export", json!({ "includeKeys": false })),
        (
            "ai.config.import",
            json!({ "json": "{\"version\":1,\"providers\":[],\"models\":[]}" }),
        ),
        (
            "ai.attachments.import",
            json!({
                "sourcePath": "/selected/diagram.png", "name": "diagram.png", "mime": "image/png"
            }),
        ),
    ];

    assert_eq!(AI_METHODS.len(), 19);
    let methods: Vec<_> = cases.iter().map(|(method, _)| *method).collect();
    assert_eq!(AI_METHODS.as_slice(), methods.as_slice());
    for (method, params) in cases {
        let request = parse_request(method, params)
            .unwrap_or_else(|error| panic!("{method} rejected: {error}"));
        assert_eq!(request.method(), method);
    }
}

#[test]
fn rejects_unknown_methods_fields_and_oversized_values() {
    let unknown = parse_request("ai.sessions.clone", json!({})).unwrap_err();
    assert_eq!(unknown.code, NATIVE_SERVICE_METHOD_NOT_FOUND);

    assert!(parse_request("ai.providers.list", json!({ "extra": true })).is_err());
    assert!(parse_request("ai.sessions.get", json!({ "id": "x", "extra": true })).is_err());
    assert!(parse_request("ai.sessions.get", json!({ "id": "x".repeat(129) })).is_err());
    assert!(parse_request("ai.sessions.list", json!({ "search": "x".repeat(257) })).is_err());
    assert!(parse_request("ai.messages.send", json!({
        "sessionId": "session-1",
        "userContent": (0..33).map(|_| json!({ "type": "text", "text": "x" })).collect::<Vec<_>>()
    })).is_err());
    assert!(parse_request(
        "ai.config.import",
        json!({ "json": "x".repeat(2 * 1024 * 1024 + 1) })
    )
    .is_err());
}

#[test]
fn enforces_provider_kind_and_url_policy() {
    assert!(parse_request(
        "ai.providers.upsert",
        json!({
            "provider": provider("openai", "https://api.example.com/v1")
        })
    )
    .is_ok());
    assert!(parse_request(
        "ai.providers.upsert",
        json!({
            "provider": provider("ollama", "http://127.0.0.1:11434")
        })
    )
    .is_ok());

    for invalid in [
        provider("gemini", "https://api.example.com"),
        provider("openai", "http://api.example.com"),
        provider("ollama", "http://example.com:11434"),
        provider("openai", "https://user:pass@api.example.com"),
        provider("anthropic", "file:///tmp/provider"),
    ] {
        assert!(parse_request("ai.providers.upsert", json!({ "provider": invalid })).is_err());
    }
}

#[test]
fn message_content_is_path_free_and_strict() {
    let request = parse_request(
        "ai.messages.send",
        json!({
            "sessionId": "session-1",
            "userContent": [
                { "type": "text", "text": "Describe this" },
                {
                    "type": "image", "attachmentId": "attachment-1",
                    "name": "diagram.webp", "mime": "image/webp"
                }
            ]
        }),
    )
    .unwrap();
    let AiRequest::MessagesSend(params) = request else {
        panic!("expected send request");
    };
    assert!(matches!(params.user_content[1], ContentPart::Image { .. }));

    assert!(parse_request(
        "ai.messages.send",
        json!({
            "sessionId": "session-1",
            "userContent": [{
                "type": "image", "path": "/private/image.png", "mime": "image/png"
            }]
        })
    )
    .is_err());
    assert!(parse_request(
        "ai.messages.send",
        json!({
            "sessionId": "session-1",
            "userContent": [{
                "type": "image", "attachmentId": "attachment-1",
                "name": "diagram.gif", "mime": "image/gif"
            }]
        })
    )
    .is_err());
}

#[test]
fn public_errors_are_bounded() {
    let error = atnetwork::protocol::ProtocolError::new("AI_TEST", "x".repeat(4096));
    assert_eq!(error.message.chars().count(), 2048);
}
