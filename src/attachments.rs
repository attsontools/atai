use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::chat::{AiChatError, AttachmentLoader};
use crate::models::{AttachmentDto, AttachmentRow, ContentPart};
use crate::storage::AiStore;

const MAX_ATTACHMENT_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentError {
    pub code: &'static str,
    pub message: String,
}

impl AttachmentError {
    fn new(code: &'static str, message: &'static str) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for AttachmentError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AttachmentError {}

pub struct AttachmentStore {
    directory: PathBuf,
    store: Arc<AiStore>,
}

impl AttachmentStore {
    pub fn new(
        root_directory: impl AsRef<Path>,
        store: Arc<AiStore>,
    ) -> Result<Self, AttachmentError> {
        let directory = root_directory.as_ref().join("attachments");
        fs::create_dir_all(&directory).map_err(|_| io_error())?;
        restrict_directory(&directory)?;
        Ok(Self { directory, store })
    }

    pub fn import(
        &self,
        source_path: impl AsRef<Path>,
        name: &str,
        declared_mime: &str,
    ) -> Result<AttachmentDto, AttachmentError> {
        let source_path = source_path.as_ref();
        let metadata = fs::metadata(source_path).map_err(|_| invalid_error())?;
        if !metadata.is_file() {
            return Err(invalid_error());
        }
        if metadata.len() > MAX_ATTACHMENT_BYTES {
            return Err(AttachmentError::new(
                "AI_ATTACHMENT_TOO_LARGE",
                "Attachment exceeds 20 MiB",
            ));
        }
        if Path::new(name).file_name().and_then(|value| value.to_str()) != Some(name) {
            return Err(invalid_error());
        }
        let bytes = fs::read(source_path).map_err(|_| invalid_error())?;
        let (mime, extension) = detect_image(&bytes).ok_or_else(invalid_error)?;
        if declared_mime != mime
            || normalized_extension(Path::new(name)) != Some(extension)
            || normalized_extension(source_path) != Some(extension)
        {
            return Err(invalid_error());
        }

        let id = uuid::Uuid::new_v4().to_string();
        let stored_name = format!("{}.{}", uuid::Uuid::new_v4(), extension);
        let destination = self.directory.join(&stored_name);
        write_private_file(&destination, &bytes)?;
        let row = AttachmentRow {
            id: id.clone(),
            stored_name,
            display_name: name.into(),
            mime: mime.into(),
            size_bytes: bytes.len() as i64,
            created_at: now_ms(),
        };
        if self.store.upsert_attachment(row).is_err() {
            let _ = fs::remove_file(&destination);
            return Err(database_error());
        }
        Ok(AttachmentDto {
            id,
            name: name.into(),
            mime: mime.into(),
            size_bytes: bytes.len() as i64,
        })
    }

    pub fn load(&self, attachment_id: &str) -> Result<Vec<u8>, AttachmentError> {
        let row = self
            .store
            .get_attachment(attachment_id)
            .map_err(|_| database_error())?
            .ok_or_else(not_found_error)?;
        if Path::new(&row.stored_name).components().count() != 1
            || !matches!(
                Path::new(&row.stored_name).components().next(),
                Some(Component::Normal(_))
            )
        {
            return Err(invalid_error());
        }
        let path = self.directory.join(row.stored_name);
        let metadata = fs::metadata(&path).map_err(|_| not_found_error())?;
        if metadata.len() > MAX_ATTACHMENT_BYTES {
            return Err(invalid_error());
        }
        fs::read(path).map_err(|_| not_found_error())
    }

    pub fn referenced_by_session(
        &self,
        session_id: &str,
    ) -> Result<HashSet<String>, AttachmentError> {
        let mut ids = HashSet::new();
        for message in self
            .store
            .list_messages(session_id)
            .map_err(|_| database_error())?
        {
            let parts: Vec<ContentPart> =
                serde_json::from_str(&message.content_json).map_err(|_| database_error())?;
            for part in parts {
                if let ContentPart::Image { attachment_id, .. } = part {
                    ids.insert(attachment_id);
                }
            }
        }
        Ok(ids)
    }

    pub fn remove_unreferenced(
        &self,
        attachment_ids: &HashSet<String>,
    ) -> Result<(), AttachmentError> {
        for id in attachment_ids {
            if self
                .store
                .is_attachment_referenced(id)
                .map_err(|_| database_error())?
            {
                continue;
            }
            let Some(row) = self
                .store
                .get_attachment(id)
                .map_err(|_| database_error())?
            else {
                continue;
            };
            self.store
                .delete_attachment(id)
                .map_err(|_| database_error())?;
            match fs::remove_file(self.directory.join(row.stored_name)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(io_error()),
            }
        }
        Ok(())
    }
}

impl AttachmentLoader for AttachmentStore {
    fn load(&self, attachment_id: &str) -> Result<Vec<u8>, AiChatError> {
        AttachmentStore::load(self, attachment_id)
            .map_err(|error| AiChatError::new(error.code, error.message))
    }
}

fn detect_image(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("image/png", "png"))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(("image/jpeg", "jpg"))
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("image/webp", "webp"))
    } else {
        None
    }
}

fn normalized_extension(path: &Path) -> Option<&str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpg"),
        "webp" => Some("webp"),
        _ => None,
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), AttachmentError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|_| io_error())?;
    file.write_all(bytes).map_err(|_| io_error())?;
    file.sync_all().map_err(|_| io_error())
}

#[cfg(unix)]
fn restrict_directory(path: &Path) -> Result<(), AttachmentError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|_| io_error())
}

#[cfg(not(unix))]
fn restrict_directory(_path: &Path) -> Result<(), AttachmentError> {
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

fn invalid_error() -> AttachmentError {
    AttachmentError::new("AI_ATTACHMENT_INVALID", "Attachment is not a valid image")
}

fn not_found_error() -> AttachmentError {
    AttachmentError::new("AI_ATTACHMENT_NOT_FOUND", "Attachment is unavailable")
}

fn io_error() -> AttachmentError {
    AttachmentError::new("AI_ATTACHMENT_IO", "Unable to store attachment")
}

fn database_error() -> AttachmentError {
    AttachmentError::new("AI_DATABASE_ERROR", "Unable to store attachment metadata")
}
