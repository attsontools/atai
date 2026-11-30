use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};

use crate::models::{
    AttachmentRow, ConfigExport, ImportSummary, MessageRow, ModelRow, ProviderRow, SessionRow,
    SessionSummary,
};

const MIGRATION_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS ai_providers (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  base_url TEXT NOT NULL,
  api_key TEXT NOT NULL DEFAULT '',
  extra_json TEXT NOT NULL DEFAULT '{}',
  sort_order INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ai_models (
  id TEXT PRIMARY KEY,
  provider_id TEXT NOT NULL REFERENCES ai_providers(id) ON DELETE CASCADE,
  model_id TEXT NOT NULL,
  display_name TEXT NOT NULL,
  capabilities TEXT NOT NULL DEFAULT '["text"]',
  temperature REAL,
  max_tokens INTEGER,
  sort_order INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  UNIQUE(provider_id, model_id)
);
CREATE INDEX IF NOT EXISTS idx_ai_models_provider
  ON ai_models(provider_id, sort_order, updated_at);

CREATE TABLE IF NOT EXISTS ai_sessions (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  system_prompt TEXT NOT NULL DEFAULT '',
  current_model_id TEXT REFERENCES ai_models(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ai_sessions_updated ON ai_sessions(updated_at DESC);

CREATE TABLE IF NOT EXISTS ai_messages (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES ai_sessions(id) ON DELETE CASCADE,
  role TEXT NOT NULL,
  content_json TEXT NOT NULL,
  model_id TEXT,
  status TEXT NOT NULL,
  error_message TEXT,
  prompt_tokens INTEGER,
  completion_tokens INTEGER,
  created_at INTEGER NOT NULL,
  finished_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_ai_messages_session
  ON ai_messages(session_id, created_at, id);

CREATE TABLE IF NOT EXISTS ai_attachments (
  id TEXT PRIMARY KEY,
  stored_name TEXT NOT NULL UNIQUE,
  display_name TEXT NOT NULL,
  mime TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageError {
    pub code: &'static str,
    pub message: String,
}

impl StorageError {
    fn io(message: &'static str) -> Self {
        Self {
            code: "AI_STORAGE_IO",
            message: message.into(),
        }
    }

    fn database() -> Self {
        Self {
            code: "AI_STORAGE_DATABASE",
            message: "AI database operation failed".into(),
        }
    }

    fn not_found(entity: &'static str) -> Self {
        Self {
            code: "AI_NOT_FOUND",
            message: format!("{entity} was not found"),
        }
    }
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for StorageError {}

pub struct AiStore {
    connection: Mutex<Connection>,
    database_path: PathBuf,
}

impl AiStore {
    pub fn new(root_directory: impl AsRef<Path>) -> Result<Self, StorageError> {
        let root_directory = root_directory.as_ref();
        fs::create_dir_all(root_directory)
            .map_err(|_| StorageError::io("Unable to create AI service data directory"))?;
        let database_path = root_directory.join("ai.sqlite3");
        let connection = Connection::open(&database_path)
            .map_err(|_| StorageError::io("Unable to open AI database"))?;
        initialize(&connection)?;
        restrict_database_permissions(&database_path)?;
        let store = Self {
            connection: Mutex::new(connection),
            database_path,
        };
        store.recover_interrupted_messages()?;
        Ok(store)
    }

    pub fn new_in_memory() -> Result<Self, StorageError> {
        let connection = Connection::open_in_memory().map_err(|_| StorageError::database())?;
        initialize(&connection)?;
        Ok(Self {
            connection: Mutex::new(connection),
            database_path: PathBuf::from(":memory:"),
        })
    }

    pub fn database_path(&self) -> PathBuf {
        self.database_path.clone()
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>, StorageError> {
        self.connection.lock().map_err(|_| StorageError::database())
    }

    pub fn list_providers(&self) -> Result<Vec<ProviderRow>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, kind, base_url, api_key, extra_json, sort_order, created_at, updated_at
                 FROM ai_providers ORDER BY sort_order, updated_at, id",
            )
            .map_err(|_| StorageError::database())?;
        let rows = statement
            .query_map([], map_provider)
            .map_err(|_| StorageError::database())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| StorageError::database())?;
        Ok(rows)
    }

    pub fn get_provider(&self, id: &str) -> Result<Option<ProviderRow>, StorageError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT id, name, kind, base_url, api_key, extra_json, sort_order, created_at, updated_at
                 FROM ai_providers WHERE id = ?1",
                params![id],
                map_provider,
            )
            .optional()
            .map_err(|_| StorageError::database())
    }

    pub fn upsert_provider(&self, provider: ProviderRow) -> Result<ProviderRow, StorageError> {
        let connection = self.connection()?;
        connection
            .execute(
                "INSERT INTO ai_providers
                 (id, name, kind, base_url, api_key, extra_json, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                   name=excluded.name, kind=excluded.kind, base_url=excluded.base_url,
                   api_key=excluded.api_key, extra_json=excluded.extra_json,
                   sort_order=excluded.sort_order, updated_at=excluded.updated_at",
                params![
                    provider.id,
                    provider.name,
                    provider.kind,
                    provider.base_url,
                    provider.api_key,
                    provider.extra_json,
                    provider.sort_order,
                    provider.created_at,
                    provider.updated_at,
                ],
            )
            .map_err(|_| StorageError::database())?;
        Ok(provider)
    }

    pub fn delete_provider(&self, id: &str) -> Result<(), StorageError> {
        self.connection()?
            .execute("DELETE FROM ai_providers WHERE id = ?1", params![id])
            .map_err(|_| StorageError::database())?;
        Ok(())
    }

    pub fn list_models(&self, provider_id: Option<&str>) -> Result<Vec<ModelRow>, StorageError> {
        let connection = self.connection()?;
        let sql = "SELECT id, provider_id, model_id, display_name, capabilities, temperature,
                          max_tokens, sort_order, created_at, updated_at
                   FROM ai_models";
        if let Some(provider_id) = provider_id {
            let mut statement = connection
                .prepare(&format!(
                    "{sql} WHERE provider_id = ?1 ORDER BY sort_order, id"
                ))
                .map_err(|_| StorageError::database())?;
            return statement
                .query_map(params![provider_id], map_model)
                .map_err(|_| StorageError::database())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| StorageError::database());
        }
        let mut statement = connection
            .prepare(&format!("{sql} ORDER BY provider_id, sort_order, id"))
            .map_err(|_| StorageError::database())?;
        let rows = statement
            .query_map([], map_model)
            .map_err(|_| StorageError::database())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| StorageError::database())?;
        Ok(rows)
    }

    pub fn get_model(&self, id: &str) -> Result<Option<ModelRow>, StorageError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT id, provider_id, model_id, display_name, capabilities, temperature,
                        max_tokens, sort_order, created_at, updated_at
                 FROM ai_models WHERE id = ?1",
                params![id],
                map_model,
            )
            .optional()
            .map_err(|_| StorageError::database())
    }

    pub fn upsert_model(&self, mut model: ModelRow) -> Result<ModelRow, StorageError> {
        model.model_id = model.model_id.trim().to_owned();
        let connection = self.connection()?;
        connection
            .execute(
                "INSERT INTO ai_models
                 (id, provider_id, model_id, display_name, capabilities, temperature,
                  max_tokens, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                   provider_id=excluded.provider_id, model_id=excluded.model_id,
                   display_name=excluded.display_name, capabilities=excluded.capabilities,
                   temperature=excluded.temperature, max_tokens=excluded.max_tokens,
                   sort_order=excluded.sort_order, updated_at=excluded.updated_at",
                params![
                    model.id,
                    model.provider_id,
                    model.model_id,
                    model.display_name,
                    model.capabilities,
                    model.temperature,
                    model.max_tokens,
                    model.sort_order,
                    model.created_at,
                    model.updated_at,
                ],
            )
            .map_err(|_| StorageError::database())?;
        Ok(model)
    }

    pub fn delete_model(&self, id: &str) -> Result<(), StorageError> {
        self.connection()?
            .execute("DELETE FROM ai_models WHERE id = ?1", params![id])
            .map_err(|_| StorageError::database())?;
        Ok(())
    }

    pub fn list_sessions(&self, search: Option<&str>) -> Result<Vec<SessionRow>, StorageError> {
        let connection = self.connection()?;
        if let Some(search) = search.filter(|value| !value.is_empty()) {
            let mut statement = connection
                .prepare(
                    "SELECT id, title, system_prompt, current_model_id, created_at, updated_at
                     FROM ai_sessions WHERE title LIKE '%' || ?1 || '%'
                     ORDER BY updated_at DESC, id",
                )
                .map_err(|_| StorageError::database())?;
            return statement
                .query_map(params![search], map_session)
                .map_err(|_| StorageError::database())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| StorageError::database());
        }
        let mut statement = connection
            .prepare(
                "SELECT id, title, system_prompt, current_model_id, created_at, updated_at
                 FROM ai_sessions ORDER BY updated_at DESC, id",
            )
            .map_err(|_| StorageError::database())?;
        let rows = statement
            .query_map([], map_session)
            .map_err(|_| StorageError::database())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| StorageError::database())?;
        Ok(rows)
    }

    pub fn get_session(&self, id: &str) -> Result<Option<SessionRow>, StorageError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT id, title, system_prompt, current_model_id, created_at, updated_at
                 FROM ai_sessions WHERE id = ?1",
                params![id],
                map_session,
            )
            .optional()
            .map_err(|_| StorageError::database())
    }

    pub fn create_session(&self, session: SessionRow) -> Result<SessionRow, StorageError> {
        self.connection()?
            .execute(
                "INSERT INTO ai_sessions
                 (id, title, system_prompt, current_model_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    session.id,
                    session.title,
                    session.system_prompt,
                    session.current_model_id,
                    session.created_at,
                    session.updated_at,
                ],
            )
            .map_err(|_| StorageError::database())?;
        Ok(session)
    }

    pub fn update_session(
        &self,
        id: &str,
        title: Option<String>,
        system_prompt: Option<String>,
        current_model_id: Option<Option<String>>,
    ) -> Result<SessionRow, StorageError> {
        let existing = self
            .get_session(id)?
            .ok_or_else(|| StorageError::not_found("Session"))?;
        let updated = SessionRow {
            id: existing.id,
            title: title.unwrap_or(existing.title),
            system_prompt: system_prompt.unwrap_or(existing.system_prompt),
            current_model_id: current_model_id.unwrap_or(existing.current_model_id),
            created_at: existing.created_at,
            updated_at: now_ms(),
        };
        self.connection()?
            .execute(
                "UPDATE ai_sessions SET title=?1, system_prompt=?2, current_model_id=?3,
                 updated_at=?4 WHERE id=?5",
                params![
                    updated.title,
                    updated.system_prompt,
                    updated.current_model_id,
                    updated.updated_at,
                    updated.id,
                ],
            )
            .map_err(|_| StorageError::database())?;
        Ok(updated)
    }

    pub fn touch_session(&self, id: &str) -> Result<(), StorageError> {
        self.connection()?
            .execute(
                "UPDATE ai_sessions SET updated_at=?1 WHERE id=?2",
                params![now_ms(), id],
            )
            .map_err(|_| StorageError::database())?;
        Ok(())
    }

    pub fn delete_session(&self, id: &str) -> Result<(), StorageError> {
        self.connection()?
            .execute("DELETE FROM ai_sessions WHERE id=?1", params![id])
            .map_err(|_| StorageError::database())?;
        Ok(())
    }

    pub fn session_summary(&self, id: &str) -> Result<SessionSummary, StorageError> {
        Ok(SessionSummary {
            session: self
                .get_session(id)?
                .ok_or_else(|| StorageError::not_found("Session"))?,
            messages: self.list_messages(id)?,
        })
    }

    pub fn list_messages(&self, session_id: &str) -> Result<Vec<MessageRow>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(
                "SELECT id, session_id, role, content_json, model_id, status, error_message,
                        prompt_tokens, completion_tokens, created_at, finished_at
                 FROM ai_messages WHERE session_id=?1 ORDER BY created_at, id",
            )
            .map_err(|_| StorageError::database())?;
        let rows = statement
            .query_map(params![session_id], map_message)
            .map_err(|_| StorageError::database())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| StorageError::database())?;
        Ok(rows)
    }

    pub fn get_message(&self, id: &str) -> Result<Option<MessageRow>, StorageError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT id, session_id, role, content_json, model_id, status, error_message,
                        prompt_tokens, completion_tokens, created_at, finished_at
                 FROM ai_messages WHERE id=?1",
                params![id],
                map_message,
            )
            .optional()
            .map_err(|_| StorageError::database())
    }

    pub fn insert_message(&self, message: MessageRow) -> Result<MessageRow, StorageError> {
        self.connection()?
            .execute(
                "INSERT INTO ai_messages
                 (id, session_id, role, content_json, model_id, status, error_message,
                  prompt_tokens, completion_tokens, created_at, finished_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    message.id,
                    message.session_id,
                    message.role,
                    message.content_json,
                    message.model_id,
                    message.status,
                    message.error_message,
                    message.prompt_tokens,
                    message.completion_tokens,
                    message.created_at,
                    message.finished_at,
                ],
            )
            .map_err(|_| StorageError::database())?;
        Ok(message)
    }

    pub fn update_message_status(
        &self,
        id: &str,
        status: &str,
        error_message: Option<&str>,
        prompt_tokens: Option<i64>,
        completion_tokens: Option<i64>,
        finished_at: Option<i64>,
    ) -> Result<(), StorageError> {
        self.connection()?
            .execute(
                "UPDATE ai_messages SET status=?1, error_message=?2, prompt_tokens=?3,
                 completion_tokens=?4, finished_at=?5 WHERE id=?6",
                params![
                    status,
                    error_message,
                    prompt_tokens,
                    completion_tokens,
                    finished_at,
                    id,
                ],
            )
            .map_err(|_| StorageError::database())?;
        Ok(())
    }

    pub fn append_message_delta(&self, id: &str, delta: &str) -> Result<(), StorageError> {
        let message = self
            .get_message(id)?
            .ok_or_else(|| StorageError::not_found("Message"))?;
        let mut parts: Vec<serde_json::Value> =
            serde_json::from_str(&message.content_json).map_err(|_| StorageError::database())?;
        if let Some(text) = parts
            .iter_mut()
            .find(|part| part.get("type").and_then(ValueExt::string) == Some("text"))
        {
            let current = text
                .get("text")
                .and_then(ValueExt::string)
                .unwrap_or_default();
            text["text"] = serde_json::Value::String(format!("{current}{delta}"));
        } else {
            parts.push(serde_json::json!({ "type": "text", "text": delta }));
        }
        let content = serde_json::to_string(&parts).map_err(|_| StorageError::database())?;
        self.connection()?
            .execute(
                "UPDATE ai_messages SET content_json=?1 WHERE id=?2",
                params![content, id],
            )
            .map_err(|_| StorageError::database())?;
        Ok(())
    }

    pub fn upsert_attachment(
        &self,
        attachment: AttachmentRow,
    ) -> Result<AttachmentRow, StorageError> {
        self.connection()?
            .execute(
                "INSERT INTO ai_attachments
                 (id, stored_name, display_name, mime, size_bytes, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                   stored_name=excluded.stored_name, display_name=excluded.display_name,
                   mime=excluded.mime, size_bytes=excluded.size_bytes",
                params![
                    attachment.id,
                    attachment.stored_name,
                    attachment.display_name,
                    attachment.mime,
                    attachment.size_bytes,
                    attachment.created_at,
                ],
            )
            .map_err(|_| StorageError::database())?;
        Ok(attachment)
    }

    pub fn get_attachment(&self, id: &str) -> Result<Option<AttachmentRow>, StorageError> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT id, stored_name, display_name, mime, size_bytes, created_at
                 FROM ai_attachments WHERE id=?1",
                params![id],
                map_attachment,
            )
            .optional()
            .map_err(|_| StorageError::database())
    }

    pub fn is_attachment_referenced(&self, id: &str) -> Result<bool, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare("SELECT content_json FROM ai_messages")
            .map_err(|_| StorageError::database())?;
        let content = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|_| StorageError::database())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| StorageError::database())?;
        for content_json in content {
            let parts: Vec<crate::models::ContentPart> =
                serde_json::from_str(&content_json).map_err(|_| StorageError::database())?;
            if parts.iter().any(|part| {
                matches!(
                    part,
                    crate::models::ContentPart::Image { attachment_id, .. }
                        if attachment_id == id
                )
            }) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn delete_attachment(&self, id: &str) -> Result<(), StorageError> {
        self.connection()?
            .execute("DELETE FROM ai_attachments WHERE id=?1", params![id])
            .map_err(|_| StorageError::database())?;
        Ok(())
    }

    pub fn export_config(&self, include_keys: bool) -> Result<ConfigExport, StorageError> {
        let mut providers = self.list_providers()?;
        if !include_keys {
            for provider in &mut providers {
                provider.api_key.clear();
            }
        }
        Ok(ConfigExport {
            version: 1,
            providers,
            models: self.list_models(None)?,
        })
    }

    pub fn import_config(&self, config: ConfigExport) -> Result<ImportSummary, StorageError> {
        let existing = self.list_providers()?;
        let providers_upserted = config.providers.len();
        let models_upserted = config.models.len();
        for mut provider in config.providers {
            if provider.api_key.is_empty() {
                if let Some(current) = existing.iter().find(|current| current.id == provider.id) {
                    provider.api_key.clone_from(&current.api_key);
                }
            }
            self.upsert_provider(provider)?;
        }
        for model in config.models {
            self.upsert_model(model)?;
        }
        Ok(ImportSummary {
            providers_upserted,
            models_upserted,
        })
    }

    fn recover_interrupted_messages(&self) -> Result<(), StorageError> {
        self.connection()?
            .execute(
                "UPDATE ai_messages SET status='error', error_message='AI_STREAM_INTERRUPTED',
                 finished_at=?1 WHERE status IN ('pending', 'streaming')",
                params![now_ms()],
            )
            .map_err(|_| StorageError::database())?;
        Ok(())
    }
}

fn initialize(connection: &Connection) -> Result<(), StorageError> {
    connection
        .execute_batch("PRAGMA foreign_keys=ON;")
        .map_err(|_| StorageError::database())?;
    connection
        .execute_batch(MIGRATION_SQL)
        .map_err(|_| StorageError::database())
}

#[cfg(unix)]
fn restrict_database_permissions(path: &Path) -> Result<(), StorageError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| StorageError::io("Unable to secure AI database"))
}

#[cfg(not(unix))]
fn restrict_database_permissions(_path: &Path) -> Result<(), StorageError> {
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

fn map_provider(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProviderRow> {
    Ok(ProviderRow {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: row.get(2)?,
        base_url: row.get(3)?,
        api_key: row.get(4)?,
        extra_json: row.get(5)?,
        sort_order: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn map_model(row: &rusqlite::Row<'_>) -> rusqlite::Result<ModelRow> {
    Ok(ModelRow {
        id: row.get(0)?,
        provider_id: row.get(1)?,
        model_id: row.get(2)?,
        display_name: row.get(3)?,
        capabilities: row.get(4)?,
        temperature: row.get(5)?,
        max_tokens: row.get(6)?,
        sort_order: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn map_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRow> {
    Ok(SessionRow {
        id: row.get(0)?,
        title: row.get(1)?,
        system_prompt: row.get(2)?,
        current_model_id: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn map_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<MessageRow> {
    Ok(MessageRow {
        id: row.get(0)?,
        session_id: row.get(1)?,
        role: row.get(2)?,
        content_json: row.get(3)?,
        model_id: row.get(4)?,
        status: row.get(5)?,
        error_message: row.get(6)?,
        prompt_tokens: row.get(7)?,
        completion_tokens: row.get(8)?,
        created_at: row.get(9)?,
        finished_at: row.get(10)?,
    })
}

fn map_attachment(row: &rusqlite::Row<'_>) -> rusqlite::Result<AttachmentRow> {
    Ok(AttachmentRow {
        id: row.get(0)?,
        stored_name: row.get(1)?,
        display_name: row.get(2)?,
        mime: row.get(3)?,
        size_bytes: row.get(4)?,
        created_at: row.get(5)?,
    })
}

trait ValueExt {
    fn string(&self) -> Option<&str>;
}

impl ValueExt for serde_json::Value {
    fn string(&self) -> Option<&str> {
        self.as_str()
    }
}
