use std::fs;

use atnetwork::models::{ConfigExport, MessageRow, ModelRow, ProviderRow, SessionRow};
use atnetwork::storage::AiStore;

fn provider(id: &str, api_key: &str) -> ProviderRow {
    ProviderRow {
        id: id.into(),
        name: "OpenAI".into(),
        kind: "openai".into(),
        base_url: "https://api.example.com/v1".into(),
        api_key: api_key.into(),
        extra_json: "{}".into(),
        sort_order: 0,
        created_at: 1,
        updated_at: 1,
    }
}

fn model(id: &str, provider_id: &str) -> ModelRow {
    ModelRow {
        id: id.into(),
        provider_id: provider_id.into(),
        model_id: "gpt-5".into(),
        display_name: "GPT-5".into(),
        capabilities: "[\"text\"]".into(),
        temperature: Some(0.7),
        max_tokens: Some(4096),
        sort_order: 0,
        created_at: 1,
        updated_at: 1,
    }
}

fn session(id: &str, model_id: Option<&str>, title: &str) -> SessionRow {
    SessionRow {
        id: id.into(),
        title: title.into(),
        system_prompt: String::new(),
        current_model_id: model_id.map(str::to_owned),
        created_at: 1,
        updated_at: 1,
    }
}

fn message(id: &str, session_id: &str, status: &str) -> MessageRow {
    MessageRow {
        id: id.into(),
        session_id: session_id.into(),
        role: "assistant".into(),
        content_json: "[{\"type\":\"text\",\"text\":\"\"}]".into(),
        model_id: None,
        status: status.into(),
        error_message: None,
        prompt_tokens: None,
        completion_tokens: None,
        created_at: 1,
        finished_at: None,
    }
}

#[test]
fn creates_only_the_new_service_database_and_leaves_legacy_data_untouched() {
    let temporary = tempfile::tempdir().unwrap();
    let app_data = temporary.path().join("attool-data");
    let legacy_ai = app_data.join("ai");
    let legacy_attachments = app_data.join("ai-attachments");
    fs::create_dir_all(&legacy_ai).unwrap();
    fs::create_dir_all(&legacy_attachments).unwrap();
    fs::write(legacy_ai.join("marker"), b"legacy database").unwrap();
    fs::write(legacy_attachments.join("marker"), b"legacy attachment").unwrap();
    let service_root = app_data.join("native-services/com.attson.ai");

    let store = AiStore::new(&service_root).unwrap();

    assert_eq!(store.database_path(), service_root.join("ai.sqlite3"));
    assert!(store.database_path().is_file());
    assert_eq!(
        fs::read(legacy_ai.join("marker")).unwrap(),
        b"legacy database"
    );
    assert_eq!(
        fs::read(legacy_attachments.join("marker")).unwrap(),
        b"legacy attachment"
    );
}

#[test]
fn provider_model_session_and_message_crud_obeys_foreign_keys() {
    let store = AiStore::new_in_memory().unwrap();
    store
        .upsert_provider(provider("provider-1", "secret"))
        .unwrap();
    store.upsert_model(model("model-1", "provider-1")).unwrap();
    store
        .create_session(session("session-1", Some("model-1"), "Architecture"))
        .unwrap();
    store
        .insert_message(message("message-1", "session-1", "streaming"))
        .unwrap();
    store.append_message_delta("message-1", "Hello").unwrap();

    assert_eq!(store.list_providers().unwrap().len(), 1);
    assert_eq!(store.list_models(Some("provider-1")).unwrap().len(), 1);
    assert_eq!(store.list_sessions(Some("chitec")).unwrap().len(), 1);
    assert!(store
        .get_message("message-1")
        .unwrap()
        .unwrap()
        .content_json
        .contains("Hello"));

    store.delete_model("model-1").unwrap();
    assert_eq!(
        store
            .get_session("session-1")
            .unwrap()
            .unwrap()
            .current_model_id,
        None
    );
    store.delete_session("session-1").unwrap();
    assert!(store.get_message("message-1").unwrap().is_none());

    store.upsert_model(model("model-2", "provider-1")).unwrap();
    store.delete_provider("provider-1").unwrap();
    assert!(store.list_models(None).unwrap().is_empty());
}

#[test]
fn rejects_duplicate_provider_model_ids_after_trimming() {
    let store = AiStore::new_in_memory().unwrap();
    store
        .upsert_provider(provider("provider-1", "secret"))
        .unwrap();
    store.upsert_model(model("model-1", "provider-1")).unwrap();
    let mut duplicate = model("model-2", "provider-1");
    duplicate.model_id = "  gpt-5  ".into();

    assert!(store.upsert_model(duplicate).is_err());
}

#[test]
fn config_export_redacts_keys_by_default_and_explicit_export_can_include_them() {
    let store = AiStore::new_in_memory().unwrap();
    store
        .upsert_provider(provider("provider-1", "secret-key"))
        .unwrap();
    store.upsert_model(model("model-1", "provider-1")).unwrap();

    let redacted = store.export_config(false).unwrap();
    let explicit = store.export_config(true).unwrap();

    assert_eq!(redacted.providers[0].api_key, "");
    assert_eq!(explicit.providers[0].api_key, "secret-key");
    assert_eq!(redacted.models.len(), 1);
}

#[test]
fn importing_redacted_config_preserves_an_existing_key() {
    let store = AiStore::new_in_memory().unwrap();
    store
        .upsert_provider(provider("provider-1", "secret-key"))
        .unwrap();
    let export = ConfigExport {
        version: 1,
        providers: vec![provider("provider-1", "")],
        models: vec![],
    };

    let summary = store.import_config(export).unwrap();

    assert_eq!(summary.providers_upserted, 1);
    assert_eq!(summary.models_upserted, 0);
    assert_eq!(store.list_providers().unwrap()[0].api_key, "secret-key");
}

#[test]
fn reopening_storage_recovers_stale_streaming_messages() {
    let temporary = tempfile::tempdir().unwrap();
    {
        let store = AiStore::new(temporary.path()).unwrap();
        store
            .create_session(session("session-1", None, "Chat"))
            .unwrap();
        store
            .insert_message(message("message-1", "session-1", "streaming"))
            .unwrap();
    }

    let reopened = AiStore::new(temporary.path()).unwrap();
    let recovered = reopened.get_message("message-1").unwrap().unwrap();

    assert_eq!(recovered.status, "error");
    assert_eq!(
        recovered.error_message.as_deref(),
        Some("AI_STREAM_INTERRUPTED")
    );
    assert!(recovered.finished_at.is_some());
}
