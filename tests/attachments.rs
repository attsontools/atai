use std::sync::Arc;

use atai::attachments::AttachmentStore;
use atai::storage::AiStore;

fn png_bytes() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(b"private image payload");
    bytes
}

#[test]
fn imports_images_as_random_private_copies_without_path_leakage() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("picked.png");
    std::fs::write(&source, png_bytes()).unwrap();
    let store = Arc::new(AiStore::new(temporary.path().join("service")).unwrap());
    let attachments =
        AttachmentStore::new(temporary.path().join("service"), store.clone()).unwrap();

    let first = attachments
        .import(&source, "picked.png", "image/png")
        .unwrap();
    let second = attachments
        .import(&source, "picked.png", "image/png")
        .unwrap();

    assert_ne!(first.id, second.id);
    assert_eq!(first.name, "picked.png");
    assert_eq!(first.mime, "image/png");
    assert_eq!(attachments.load(&first.id).unwrap(), png_bytes());
    let first_row = store.get_attachment(&first.id).unwrap().unwrap();
    let second_row = store.get_attachment(&second.id).unwrap().unwrap();
    assert_ne!(first_row.stored_name, second_row.stored_name);
    assert_ne!(first_row.stored_name, "picked.png");
    assert!(temporary
        .path()
        .join("service/attachments")
        .join(&first_row.stored_name)
        .is_file());
    let public_json = serde_json::to_string(&first).unwrap();
    assert!(!public_json.contains("sourcePath"));
    assert!(!public_json.contains("storedName"));
    assert!(!public_json.contains(&temporary.path().to_string_lossy().to_string()));
}

#[test]
fn rejects_mismatched_extensions_mime_and_image_signatures() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("service");
    let store = Arc::new(AiStore::new(&root).unwrap());
    let attachments = AttachmentStore::new(&root, store).unwrap();
    let spoofed = temporary.path().join("spoofed.png");
    std::fs::write(&spoofed, b"not an image").unwrap();
    let jpeg_named_png = temporary.path().join("photo.png");
    std::fs::write(&jpeg_named_png, b"\xff\xd8\xffpayload").unwrap();

    assert_eq!(
        attachments
            .import(&spoofed, "spoofed.png", "image/png")
            .unwrap_err()
            .code,
        "AI_ATTACHMENT_INVALID"
    );
    assert_eq!(
        attachments
            .import(&jpeg_named_png, "photo.png", "image/png")
            .unwrap_err()
            .code,
        "AI_ATTACHMENT_INVALID"
    );
}

#[test]
fn rejects_images_larger_than_twenty_mebibytes() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("service");
    let store = Arc::new(AiStore::new(&root).unwrap());
    let attachments = AttachmentStore::new(&root, store).unwrap();
    let source = temporary.path().join("large.png");
    let file = std::fs::File::create(&source).unwrap();
    file.set_len(20 * 1024 * 1024 + 1).unwrap();

    assert_eq!(
        attachments
            .import(&source, "large.png", "image/png")
            .unwrap_err()
            .code,
        "AI_ATTACHMENT_TOO_LARGE"
    );
}
