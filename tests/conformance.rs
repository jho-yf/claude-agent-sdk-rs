//! SessionStore conformance tests.
//!
//! These tests verify that a SessionStore implementation correctly handles
//! all required behaviors. Run with `--features session`.

#![cfg(feature = "session")]

use claude_agent_sdk::{
    InMemorySessionStore, SessionKey, SessionListSubkeysKey, SessionStore, SessionStoreEntry,
};

fn make_key(project: &str, session: &str) -> SessionKey {
    SessionKey {
        project_key: project.into(),
        session_id: session.into(),
        subpath: None,
    }
}

fn make_subkey(project: &str, session: &str, subpath: &str) -> SessionKey {
    SessionKey {
        project_key: project.into(),
        session_id: session.into(),
        subpath: Some(subpath.into()),
    }
}

fn make_entry(entry_type: &str, uuid: &str) -> SessionStoreEntry {
    SessionStoreEntry {
        entry_type: entry_type.into(),
        uuid: Some(uuid.into()),
        timestamp: None,
        extra: serde_json::json!({}),
    }
}

// ============================================================================
// Conformance Tests
// ============================================================================

#[tokio::test]
async fn test_append_and_load() {
    let store = InMemorySessionStore::new();
    let key = make_key("project1", "session1");

    let entries = vec![
        make_entry("user", "uuid-1"),
        make_entry("assistant", "uuid-2"),
    ];

    store.append(&key, entries).await.unwrap();

    let loaded = store.load(&key).await.unwrap();
    assert!(loaded.is_some());
    let loaded = loaded.unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].uuid.as_deref(), Some("uuid-1"));
    assert_eq!(loaded[1].uuid.as_deref(), Some("uuid-2"));
}

#[tokio::test]
async fn test_idempotency() {
    let store = InMemorySessionStore::new();
    let key = make_key("project1", "session1");

    let entries = vec![make_entry("user", "uuid-1")];

    // Append same entry twice
    store.append(&key, entries.clone()).await.unwrap();
    store.append(&key, entries).await.unwrap();

    let size = store.size(&key).await;
    assert_eq!(size, 1, "Duplicate UUID should be skipped");
}

#[tokio::test]
async fn test_load_nonexistent() {
    let store = InMemorySessionStore::new();
    let key = make_key("project1", "nonexistent");

    let loaded = store.load(&key).await.unwrap();
    assert!(loaded.is_none(), "Non-existent key should return None");
}

#[tokio::test]
async fn test_list_sessions() {
    let store = InMemorySessionStore::new();

    let key1 = make_key("project1", "session1");
    let key2 = make_key("project1", "session2");
    let key3 = make_key("project2", "session3");

    store
        .append(&key1, vec![make_entry("user", "u1")])
        .await
        .unwrap();
    store
        .append(&key2, vec![make_entry("user", "u2")])
        .await
        .unwrap();
    store
        .append(&key3, vec![make_entry("user", "u3")])
        .await
        .unwrap();

    let sessions = store.list_sessions("project1").await.unwrap();
    assert_eq!(sessions.len(), 2);

    let session_ids: Vec<&str> = sessions.iter().map(|s| s.session_id.as_str()).collect();
    assert!(session_ids.contains(&"session1"));
    assert!(session_ids.contains(&"session2"));
}

#[tokio::test]
async fn test_delete_cascade() {
    let store = InMemorySessionStore::new();

    let main_key = make_key("project1", "session1");
    let sub_key = make_subkey("project1", "session1", "subagents/agent-1");

    store
        .append(&main_key, vec![make_entry("user", "u1")])
        .await
        .unwrap();
    store
        .append(&sub_key, vec![make_entry("assistant", "a1")])
        .await
        .unwrap();

    // Verify both exist
    assert_eq!(store.size(&main_key).await, 1);
    assert_eq!(store.size(&sub_key).await, 1);

    // Delete main - should cascade to sub-keys
    store.delete(&main_key).await.unwrap();

    assert_eq!(store.size(&main_key).await, 0);
    assert_eq!(store.size(&sub_key).await, 0);
}

#[tokio::test]
async fn test_list_subkeys() {
    let store = InMemorySessionStore::new();

    let main_key = make_key("project1", "session1");
    let sub1 = make_subkey("project1", "session1", "subagents/agent-1");
    let sub2 = make_subkey("project1", "session1", "subagents/agent-2");

    store
        .append(&main_key, vec![make_entry("user", "u1")])
        .await
        .unwrap();
    store
        .append(&sub1, vec![make_entry("assistant", "a1")])
        .await
        .unwrap();
    store
        .append(&sub2, vec![make_entry("assistant", "a2")])
        .await
        .unwrap();

    let list_key = SessionListSubkeysKey {
        project_key: "project1".into(),
        session_id: "session1".into(),
    };

    let subkeys = store.list_subkeys(&list_key).await.unwrap();
    assert_eq!(subkeys.len(), 2);
    assert!(subkeys.contains(&"subagents/agent-1".to_string()));
    assert!(subkeys.contains(&"subagents/agent-2".to_string()));
}

#[tokio::test]
async fn test_append_empty() {
    let store = InMemorySessionStore::new();
    let key = make_key("project1", "session1");

    store.append(&key, vec![]).await.unwrap();

    let loaded = store.load(&key).await.unwrap();
    assert!(loaded.is_some());
    assert!(loaded.unwrap().is_empty());
}

#[tokio::test]
async fn test_multiple_projects() {
    let store = InMemorySessionStore::new();

    let key1 = make_key("project-a", "session1");
    let key2 = make_key("project-b", "session1");

    store
        .append(&key1, vec![make_entry("user", "u1")])
        .await
        .unwrap();
    store
        .append(&key2, vec![make_entry("user", "u2")])
        .await
        .unwrap();

    let a_sessions = store.list_sessions("project-a").await.unwrap();
    let b_sessions = store.list_sessions("project-b").await.unwrap();

    assert_eq!(a_sessions.len(), 1);
    assert_eq!(b_sessions.len(), 1);
    assert_eq!(a_sessions[0].session_id, "session1");
    assert_eq!(b_sessions[0].session_id, "session1");
}

#[tokio::test]
async fn test_delete_nonexistent() {
    let store = InMemorySessionStore::new();
    let key = make_key("project1", "nonexistent");

    // Deleting non-existent key should succeed (no-op)
    store.delete(&key).await.unwrap();
}

#[tokio::test]
async fn test_concurrent_append() {
    let store = InMemorySessionStore::new();
    let key = make_key("project1", "session1");

    // Spawn multiple concurrent appends using tokio::spawn
    // InMemorySessionStore uses Arc internally, so we can share it
    let store = std::sync::Arc::new(store);
    let key = std::sync::Arc::new(key);

    let mut handles = vec![];
    for i in 0..10 {
        let store_clone = store.clone();
        let key_clone = key.clone();
        let handle = tokio::spawn(async move {
            let entry = make_entry("user", &format!("uuid-{i}"));
            store_clone.append(&key_clone, vec![entry]).await.unwrap();
        });
        handles.push(handle);
    }

    for handle in handles {
        handle.await.unwrap();
    }

    let size = store.size(&key).await;
    assert_eq!(size, 10, "All 10 entries should be stored");
}

#[tokio::test]
async fn test_subpath_isolation() {
    let store = InMemorySessionStore::new();

    let main_key = make_key("project1", "session1");
    let sub_key = make_subkey("project1", "session1", "subagents/agent-1");

    // Main and sub are different keys
    store
        .append(&main_key, vec![make_entry("user", "u1")])
        .await
        .unwrap();
    store
        .append(&sub_key, vec![make_entry("assistant", "a1")])
        .await
        .unwrap();

    // Loading main doesn't include sub
    let main_entries = store.load(&main_key).await.unwrap().unwrap();
    assert_eq!(main_entries.len(), 1);
    assert_eq!(main_entries[0].entry_type, "user");

    // Loading sub doesn't include main
    let sub_entries = store.load(&sub_key).await.unwrap().unwrap();
    assert_eq!(sub_entries.len(), 1);
    assert_eq!(sub_entries[0].entry_type, "assistant");
}

#[tokio::test]
async fn test_list_sessions_excludes_subpaths() {
    let store = InMemorySessionStore::new();

    let main_key = make_key("project1", "session1");
    let sub_key = make_subkey("project1", "session1", "subagents/agent-1");

    store
        .append(&main_key, vec![make_entry("user", "u1")])
        .await
        .unwrap();
    store
        .append(&sub_key, vec![make_entry("assistant", "a1")])
        .await
        .unwrap();

    let sessions = store.list_sessions("project1").await.unwrap();
    // Should only list the main session, not sub-keys
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session_id, "session1");
}
