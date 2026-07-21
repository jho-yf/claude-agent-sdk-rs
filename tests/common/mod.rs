//! Shared test utilities for Claude Agent SDK tests.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use async_trait::async_trait;
use claude_agent_sdk::*;
use futures::Stream;

// ============================================================================
// Mock Transport
// ============================================================================

pub struct MockTransport {
    messages: Arc<Mutex<VecDeque<serde_json::Value>>>,
    pub written: Arc<Mutex<Vec<String>>>,
    connected: bool,
}

impl MockTransport {
    pub fn new(messages: Vec<serde_json::Value>) -> Self {
        Self {
            messages: Arc::new(Mutex::new(VecDeque::from(messages))),
            written: Arc::new(Mutex::new(Vec::new())),
            connected: false,
        }
    }

    pub fn written_messages(&self) -> Vec<String> {
        self.written.lock().unwrap().clone()
    }
}

struct MockMessageStream {
    messages: Arc<Mutex<VecDeque<serde_json::Value>>>,
}

impl Stream for MockMessageStream {
    type Item = Result<serde_json::Value, ClaudeSdkError>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let mut msgs = self.messages.lock().unwrap();
        if let Some(msg) = msgs.pop_front() {
            Poll::Ready(Some(Ok(msg)))
        } else {
            Poll::Ready(None)
        }
    }
}

#[async_trait]
impl Transport for MockTransport {
    async fn connect(&mut self) -> Result<(), ClaudeSdkError> {
        self.connected = true;
        Ok(())
    }

    async fn write(&mut self, data: &str) -> Result<(), ClaudeSdkError> {
        self.written.lock().unwrap().push(data.to_string());

        // Auto-respond to control requests
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(data) {
            if json.get("type").and_then(|v| v.as_str()) == Some("control_request") {
                if let Some(subtype) = json
                    .get("request")
                    .and_then(|r| r.get("subtype"))
                    .and_then(|v| v.as_str())
                {
                    let request_id = json
                        .get("request_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let response = match subtype {
                        "initialize" => serde_json::json!({
                            "type": "control_response",
                            "response": {
                                "subtype": "success",
                                "request_id": request_id,
                                "response": {"commands": []}
                            }
                        }),
                        _ => serde_json::json!({
                            "type": "control_response",
                            "response": {
                                "subtype": "success",
                                "request_id": request_id,
                                "response": null
                            }
                        }),
                    };
                    self.messages.lock().unwrap().push_back(response);
                }
            }
        }

        Ok(())
    }

    fn read_messages(
        &mut self,
    ) -> Pin<Box<dyn Stream<Item = Result<serde_json::Value, ClaudeSdkError>> + Send>> {
        Box::pin(MockMessageStream {
            messages: self.messages.clone(),
        })
    }

    async fn close(&mut self) -> Result<(), ClaudeSdkError> {
        self.connected = false;
        Ok(())
    }

    fn is_ready(&self) -> bool {
        self.connected
    }

    async fn end_input(&mut self) -> Result<(), ClaudeSdkError> {
        Ok(())
    }
}

// ============================================================================
// Helper functions
// ============================================================================

pub fn make_assistant_message(text: &str, model: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "assistant",
        "content": [{"type": "text", "text": text}],
        "model": model
    })
}

pub fn make_result_message(session_id: &str, cost_usd: f64) -> serde_json::Value {
    serde_json::json!({
        "type": "result",
        "subtype": "success",
        "duration_ms": 1000,
        "duration_api_ms": 800,
        "is_error": false,
        "num_turns": 1,
        "session_id": session_id,
        "total_cost_usd": cost_usd
    })
}

pub fn make_user_message(text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "user",
        "content": text
    })
}

pub fn make_system_message(subtype: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "system",
        "subtype": subtype,
        "data": {},
        "task_id": "task-123",
        "description": "Test task",
        "uuid": "uuid-123",
        "session_id": "session-123"
    })
}

pub fn make_tool_use_message(
    tool_name: &str,
    tool_id: &str,
    input: serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "type": "assistant",
        "content": [{
            "type": "tool_use",
            "id": tool_id,
            "name": tool_name,
            "input": input
        }],
        "model": "claude-sonnet-4-6"
    })
}

pub fn make_tool_result_message(tool_id: &str, content: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "user",
        "content": [{
            "type": "tool_result",
            "tool_use_id": tool_id,
            "content": content
        }]
    })
}

pub fn make_thinking_message(thinking: &str, text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "assistant",
        "content": [
            {"type": "thinking", "thinking": thinking, "signature": "sig123"},
            {"type": "text", "text": text}
        ],
        "model": "claude-sonnet-4-6"
    })
}
