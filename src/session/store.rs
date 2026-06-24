use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::RwLock;

use super::{
    SessionKey, SessionListSubkeysKey, SessionStoreEntry, SessionStoreListEntry,
    SessionSummaryEntry,
};

/// Storage operation error.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("operation not implemented")]
    NotImplemented,
    #[error("storage error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

/// External session storage adapter.
///
/// Adapters receive copies of local records; local storage still remains.
/// Only `append` and `load` are required methods; the rest are optional.
///
/// # Use cases
/// - Multi-device sync (S3, database)
/// - Team session sharing
/// - Compliance archiving
#[async_trait]
pub trait SessionStore: Send + Sync {
    /// Append a batch of records. Called after local write succeeds.
    ///
    /// Adapters should treat `uuid` as an idempotency key.
    async fn append(
        &self,
        key: &SessionKey,
        entries: Vec<SessionStoreEntry>,
    ) -> Result<(), StoreError>;

    /// Load complete session. Called once before subprocess startup during resume.
    ///
    /// Returns None for keys that have never been written.
    async fn load(&self, key: &SessionKey) -> Result<Option<Vec<SessionStoreEntry>>, StoreError>;

    /// List sessions. Returns ID + modification time.
    ///
    /// Optional method. Returns `StoreError::NotImplemented` if not implemented.
    async fn list_sessions(
        &self,
        _project_key: &str,
    ) -> Result<Vec<SessionStoreListEntry>, StoreError> {
        Err(StoreError::NotImplemented)
    }

    /// List session summaries. Incrementally maintained summary information.
    ///
    /// Optional method. Falls back to `list_sessions` + per-session `load` if not implemented.
    async fn list_session_summaries(
        &self,
        _project_key: &str,
    ) -> Result<Vec<SessionSummaryEntry>, StoreError> {
        Err(StoreError::NotImplemented)
    }

    /// Delete a session and all its sub-keys.
    ///
    /// Optional method. No-op for WORM/append-only storage.
    async fn delete(&self, _key: &SessionKey) -> Result<(), StoreError> {
        Err(StoreError::NotImplemented)
    }

    /// List all sub-path keys (sub-agent records) for a session.
    ///
    /// Optional method. Resume only materializes the main record if not implemented.
    async fn list_subkeys(&self, _key: &SessionListSubkeysKey) -> Result<Vec<String>, StoreError> {
        Err(StoreError::NotImplemented)
    }
}

/// In-memory session store. Reference implementation and test utility.
///
/// Data is stored in process memory and lost on exit.
/// Suitable for testing and temporary scenarios that don't require persistence.
pub struct InMemorySessionStore {
    data: Arc<RwLock<HashMap<SessionKey, Vec<SessionStoreEntry>>>>,
}

impl InMemorySessionStore {
    pub fn new() -> Self {
        Self {
            data: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Get all entries for a given key (test helper).
    pub async fn get_entries(&self, key: &SessionKey) -> Vec<SessionStoreEntry> {
        let data = self.data.read().await;
        data.get(key).cloned().unwrap_or_default()
    }

    /// Get entry count for a given key (test helper).
    pub async fn size(&self, key: &SessionKey) -> usize {
        let data = self.data.read().await;
        data.get(key).map(|v| v.len()).unwrap_or(0)
    }

    /// Clear all data (test helper).
    pub async fn clear(&self) {
        let mut data = self.data.write().await;
        data.clear();
    }
}

impl Default for InMemorySessionStore {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SessionStore for InMemorySessionStore {
    async fn append(
        &self,
        key: &SessionKey,
        entries: Vec<SessionStoreEntry>,
    ) -> Result<(), StoreError> {
        let mut data = self.data.write().await;
        let existing = data.entry(key.clone()).or_insert_with(Vec::new);

        // Idempotency: skip entries with duplicate UUIDs
        for entry in entries {
            if let Some(ref uuid) = entry.uuid {
                if existing.iter().any(|e| e.uuid.as_deref() == Some(uuid)) {
                    continue;
                }
            }
            existing.push(entry);
        }

        Ok(())
    }

    async fn load(&self, key: &SessionKey) -> Result<Option<Vec<SessionStoreEntry>>, StoreError> {
        let data = self.data.read().await;
        Ok(data.get(key).cloned())
    }

    async fn list_sessions(
        &self,
        project_key: &str,
    ) -> Result<Vec<SessionStoreListEntry>, StoreError> {
        let data = self.data.read().await;
        let sessions: Vec<SessionStoreListEntry> = data
            .keys()
            .filter(|k| k.project_key == project_key && k.subpath.is_none())
            .map(|k| SessionStoreListEntry {
                session_id: k.session_id.clone(),
                mtime: 0, // In-memory store doesn't track real timestamps
            })
            .collect();
        Ok(sessions)
    }

    async fn delete(&self, key: &SessionKey) -> Result<(), StoreError> {
        let mut data = self.data.write().await;
        // Delete main record
        data.remove(key);

        // Delete sub-keys
        let prefix = SessionListSubkeysKey {
            project_key: key.project_key.clone(),
            session_id: key.session_id.clone(),
        };
        let subkeys: Vec<SessionKey> = data
            .keys()
            .filter(|k| {
                k.project_key == prefix.project_key
                    && k.session_id == prefix.session_id
                    && k.subpath.is_some()
            })
            .cloned()
            .collect();

        for subkey in subkeys {
            data.remove(&subkey);
        }

        Ok(())
    }

    async fn list_subkeys(&self, key: &SessionListSubkeysKey) -> Result<Vec<String>, StoreError> {
        let data = self.data.read().await;
        let subkeys: Vec<String> = data
            .keys()
            .filter(|k| {
                k.project_key == key.project_key
                    && k.session_id == key.session_id
                    && k.subpath.is_some()
            })
            .filter_map(|k| k.subpath.clone())
            .collect();
        Ok(subkeys)
    }
}
