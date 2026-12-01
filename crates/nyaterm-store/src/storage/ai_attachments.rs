//! Device-local attachment bodies, intentionally absent from portable/sync exports.
use std::collections::HashSet;

use nyaterm_core::ai::{
    AiAttachment, AiMessage,
    attachments::{AttachmentContent, MAX_STORED_BYTES, validate_content},
};
use redb::{ReadableDatabase, ReadableTable, TableDefinition};

use super::{ConnectionStore, StorageError};

const BODIES: TableDefinition<&str, &[u8]> = TableDefinition::new("ai_attachment_blobs");
// Updated atomically with bodies; assistant-message saves must not scan image payloads.
const SIZES: TableDefinition<&str, u64> = TableDefinition::new("ai_attachment_sizes");

pub(super) fn write_bodies(
    txn: &redb::WriteTransaction,
    history: &serde_json::Value,
    bodies: &[AiAttachment],
) -> Result<(), StorageError> {
    write_bodies_with_limit(txn, history, bodies, MAX_STORED_BYTES)
}

fn write_bodies_with_limit(
    txn: &redb::WriteTransaction,
    history: &serde_json::Value,
    bodies: &[AiAttachment],
    limit: u64,
) -> Result<(), StorageError> {
    // Read references from the merged document, including fields unknown to this version.
    let ids: HashSet<&str> = history["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|message| message["attachments"].as_array().into_iter().flatten())
        .filter_map(|attachment| attachment["id"].as_str())
        .collect();
    let mut table = txn.open_table(BODIES)?;
    let mut sizes = txn.open_table(SIZES)?;
    let mut obsolete = Vec::new();
    let mut size = 0u64;
    for entry in sizes.iter()? {
        let (id, bytes) = entry?;
        if ids.contains(id.value()) {
            size = size
                .checked_add(bytes.value())
                .ok_or_else(|| StorageError::InvalidData("Invalid attachment size index".into()))?;
        } else {
            obsolete.push(id.value().to_string());
        }
    }
    for id in obsolete {
        table.remove(id.as_str())?;
        sizes.remove(id.as_str())?;
    }
    for attachment in bodies {
        if !ids.contains(attachment.id.as_str()) {
            continue;
        }
        validate_content(attachment).map_err(|e| StorageError::InvalidData(e.to_string()))?;
        let bytes = &attachment.content.as_ref().expect("validated").0;
        let previous_matches = table
            .get(attachment.id.as_str())?
            .map(|v| v.value() == bytes.as_ref());
        if let Some(matches) = previous_matches {
            if !matches {
                return Err(StorageError::InvalidData(
                    "Attachment identity already contains different data".into(),
                ));
            }
            if sizes
                .get(attachment.id.as_str())?
                .map(|value| value.value())
                != Some(bytes.len() as u64)
            {
                return Err(StorageError::InvalidData(
                    "Invalid attachment size index".into(),
                ));
            }
        } else {
            if sizes.get(attachment.id.as_str())?.is_some() {
                return Err(StorageError::InvalidData(
                    "Invalid attachment size index".into(),
                ));
            }
            size = size
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| StorageError::InvalidData("Invalid attachment size index".into()))?;
            if size > limit {
                return Err(StorageError::InvalidData("AI attachments have reached 512 MiB; delete old conversations before adding more".into()));
            }
            table.insert(attachment.id.as_str(), bytes.as_ref())?;
            sizes.insert(attachment.id.as_str(), bytes.len() as u64)?;
        }
    }
    Ok(())
}

impl ConnectionStore {
    /// Missing/corrupt content stays metadata-only; never fall back to a source path.
    pub fn resolve_ai_attachment(
        &self,
        mut attachment: AiAttachment,
    ) -> Result<AiAttachment, StorageError> {
        attachment.content = None;
        attachment.content_unavailable = true;
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(BODIES) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(attachment),
            Err(error) => return Err(error.into()),
        };
        if let Some(bytes) = table.get(attachment.id.as_str())?
            && bytes.value().len() <= nyaterm_core::ai::attachments::MAX_IMAGE_BYTES
        {
            attachment.content = Some(AttachmentContent(bytes.value().into()));
            if validate_content(&attachment).is_err() {
                attachment.content = None;
            }
            attachment.content_unavailable = attachment.content.is_none();
        }
        Ok(attachment)
    }

    pub fn resolve_ai_message_attachments(
        &self,
        messages: &mut [AiMessage],
    ) -> Result<(), StorageError> {
        for message in messages {
            for attachment in &mut message.attachments {
                if attachment.content.is_none() {
                    *attachment = self.resolve_ai_attachment(attachment.clone())?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{BODIES, ConnectionStore};
    use crate::storage::tests::unique_temp_dir;
    use nyaterm_core::ai::{AiAgentKind, AiSessionScope, attachments::prepared};
    use redb::{ReadableDatabase, ReadableTableMetadata};

    #[test]
    fn attachments_survive_restart_deduplicate_retries_and_follow_session_deletion() {
        let root = unique_temp_dir("ai-attachment-roundtrip");
        let original = prepared(
            "fixture-id".into(),
            "log.txt".into(),
            "text/plain",
            b"fixture body".to_vec(),
        );
        {
            let store = ConnectionStore::open(&root).unwrap();
            for _ in 0..2 {
                store
                    .append_ai_user_message_with_attachments(
                        "session",
                        None,
                        String::new(),
                        AiAgentKind::Nyaterm,
                        AiSessionScope::default(),
                        Some("message".into()),
                        vec![original.clone()],
                    )
                    .unwrap();
            }
            assert_eq!(store.list_ai_messages("session").unwrap().len(), 1);
            assert_eq!(store.list_ai_sessions().unwrap()[0].title, "log.txt");
            let raw = store.load_ai_history().unwrap();
            assert!(raw.messages[0].attachments[0].content.is_none());
            assert!(
                !serde_json::to_string(&raw)
                    .unwrap()
                    .contains("fixture body")
            );
            let snapshot = store
                .build_raw_portable_snapshot(
                    nyaterm_core::portable_snapshot::PortableSnapshotKind::Backup,
                    "fixture",
                    "test",
                )
                .unwrap();
            assert!(
                !serde_json::to_string(&snapshot)
                    .unwrap()
                    .contains("fixture body")
            );
        }
        let store = ConnectionStore::open(&root).unwrap();
        let metadata = store.list_ai_messages("session").unwrap()[0].attachments[0].clone();
        assert_eq!(
            store
                .resolve_ai_attachment(metadata.clone())
                .unwrap()
                .content,
            original.content
        );
        store.delete_ai_session("session").unwrap();
        assert!(
            store
                .resolve_ai_attachment(metadata)
                .unwrap()
                .content
                .is_none()
        );
        assert_eq!(
            store
                .db
                .begin_read()
                .unwrap()
                .open_table(BODIES)
                .unwrap()
                .len()
                .unwrap(),
            0
        );
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_body_cannot_partially_overwrite_existing_history() {
        let root = unique_temp_dir("ai-attachment-atomic");
        let store = ConnectionStore::open(&root).unwrap();
        store
            .append_ai_user_message("session", None, "old text".into())
            .unwrap();
        let before = store.load_ai_history().unwrap();
        let mut attachment = prepared("id".into(), "file".into(), "text/plain", b"body".to_vec());
        attachment.sha256 = Some("corrupt".into());
        assert!(
            store
                .append_ai_user_message_with_attachments(
                    "session",
                    None,
                    "new text".into(),
                    AiAgentKind::Nyaterm,
                    AiSessionScope::default(),
                    None,
                    vec![attachment]
                )
                .is_err()
        );
        assert_eq!(store.load_ai_history().unwrap(), before);
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missing_or_corrupted_blobs_never_fall_back_to_the_original_file() {
        let root = unique_temp_dir("ai-attachment-missing");
        let store = ConnectionStore::open(&root).unwrap();
        let mut attachment = prepared("id".into(), "file".into(), "text/plain", b"body".to_vec());
        store
            .append_ai_user_message_with_attachments(
                "session",
                None,
                "text".into(),
                AiAgentKind::Nyaterm,
                AiSessionScope::default(),
                None,
                vec![attachment.clone()],
            )
            .unwrap();
        let txn = store.db.begin_write().unwrap();
        txn.open_table(BODIES)
            .unwrap()
            .insert("id", b"oops".as_slice())
            .unwrap();
        txn.commit().unwrap();
        attachment.path = Some("/must/not/read".into());
        assert!(
            store
                .resolve_ai_attachment(attachment)
                .unwrap()
                .content
                .is_none()
        );
        store.clear_ai_history().unwrap();
        assert_eq!(
            store
                .db
                .begin_read()
                .unwrap()
                .open_table(BODIES)
                .unwrap()
                .len()
                .unwrap(),
            0
        );
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn capacity_failure_rolls_back_new_bodies_and_garbage_collection() {
        let root = unique_temp_dir("ai-attachment-quota");
        let store = ConnectionStore::open(&root).unwrap();
        let attachment = prepared(
            "old".into(),
            "old.txt".into(),
            "text/plain",
            b"1234".to_vec(),
        );
        store
            .append_ai_user_message_with_attachments(
                "session",
                None,
                "text".into(),
                AiAgentKind::Nyaterm,
                AiSessionScope::default(),
                None,
                vec![attachment.clone()],
            )
            .unwrap();
        let next = prepared(
            "new".into(),
            "new.txt".into(),
            "text/plain",
            b"12345".to_vec(),
        );
        let history = serde_json::json!({"messages":[{"attachments":[next]}]});
        {
            let txn = store.db.begin_write().unwrap();
            assert!(super::write_bodies_with_limit(&txn, &history, &[next], 4).is_err());
        }
        assert!(
            store
                .resolve_ai_attachment(attachment)
                .unwrap()
                .content
                .is_some()
        );
        assert_eq!(
            store
                .db
                .begin_read()
                .unwrap()
                .open_table(BODIES)
                .unwrap()
                .len()
                .unwrap(),
            1
        );
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn removing_rejected_image_replaces_message_and_reclaims_body() {
        let root = unique_temp_dir("ai-attachment-retry-remove");
        let store = ConnectionStore::open(&root).unwrap();
        let image = prepared(
            "image".into(),
            "screen.png".into(),
            "image/png",
            b"fixture".to_vec(),
        );
        store
            .append_ai_user_message_with_attachments(
                "session",
                None,
                "question".into(),
                AiAgentKind::Nyaterm,
                AiSessionScope::default(),
                Some("user-1".into()),
                vec![image.clone()],
            )
            .unwrap();
        store
            .append_ai_user_message_with_attachments(
                "session",
                None,
                "edited question".into(),
                AiAgentKind::Nyaterm,
                AiSessionScope::default(),
                Some("user-1".into()),
                Vec::new(),
            )
            .unwrap();
        let messages = store.list_ai_messages("session").unwrap();
        assert_eq!(messages.len(), 1);
        assert!(messages[0].attachments.is_empty());
        assert!(
            store
                .resolve_ai_attachment(image)
                .unwrap()
                .content
                .is_none()
        );
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }
}
