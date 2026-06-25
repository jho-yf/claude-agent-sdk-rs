//! End-to-end tests for Claude Agent SDK.
//!
//! These tests verify the complete flow from query() to message parsing,
//! using MockTransport to simulate CLI responses (matching Python SDK's test pattern).

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use async_trait::async_trait;
use claude_agent_sdk::*;
use futures::Stream;
use futures::StreamExt;

// ============================================================================
// Mock Transport (same as integration tests)
// ============================================================================

struct MockTransport {
    messages: Arc<Mutex<VecDeque<serde_json::Value>>>,
    written: Arc<Mutex<Vec<String>>>,
    connected: bool,
}

impl MockTransport {
    fn new(messages: Vec<serde_json::Value>) -> Self {
        Self {
            messages: Arc::new(Mutex::new(VecDeque::from(messages))),
            written: Arc::new(Mutex::new(Vec::new())),
            connected: false,
        }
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
// Helper functions (matching Python SDK test patterns)
// ============================================================================

fn make_assistant_message(text: &str, model: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "assistant",
        "content": [{"type": "text", "text": text}],
        "model": model
    })
}

fn make_result_message(session_id: &str, cost_usd: f64) -> serde_json::Value {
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

fn make_tool_use_message(tool_name: &str, tool_id: &str, input: serde_json::Value) -> serde_json::Value {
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

fn make_tool_result_message(tool_id: &str, content: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "user",
        "content": [{
            "type": "tool_result",
            "tool_use_id": tool_id,
            "content": content
        }]
    })
}

fn make_thinking_message(thinking: &str, text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "assistant",
        "content": [
            {"type": "thinking", "thinking": thinking, "signature": "sig123"},
            {"type": "text", "text": text}
        ],
        "model": "claude-sonnet-4-6"
    })
}

// ============================================================================
// E2E Tests (matching Python SDK test patterns)
// ============================================================================

#[tokio::test]
async fn test_simple_query_response() {
    // Test a simple query with text response (matches Python test_simple_query_response)
    let messages = vec![
        make_assistant_message("2 + 2 equals 4", "claude-opus-4-1-20250805"),
        make_result_message("test-session", 0.001),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("What is 2 + 2?", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    // Verify results
    assert_eq!(results.len(), 2);

    // Check assistant message
    match &results[0] {
        Message::Assistant(a) => {
            assert_eq!(a.content.len(), 1);
            match &a.content[0] {
                ContentBlock::Text(t) => assert_eq!(t.text, "2 + 2 equals 4"),
                _ => panic!("Expected TextBlock"),
            }
        }
        _ => panic!("Expected AssistantMessage"),
    }

    // Check result message
    match &results[1] {
        Message::Result(r) => {
            assert_eq!(r.total_cost_usd, Some(0.001));
            assert_eq!(r.session_id, "test-session");
        }
        _ => panic!("Expected ResultMessage"),
    }
}

#[tokio::test]
async fn test_query_with_tool_use() {
    // Test query that uses tools (matches Python test_query_with_tool_use)
    let messages = vec![
        make_tool_use_message("Bash", "tool-123", serde_json::json!({"command": "echo hello"})),
        make_tool_result_message("tool-123", "hello"),
        make_assistant_message("The command output was: hello", "claude-sonnet-4-6"),
        make_result_message("test-session", 0.002),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Run echo hello", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 4);

    // Check tool use
    match &results[0] {
        Message::Assistant(a) => {
            assert_eq!(a.content.len(), 1);
            match &a.content[0] {
                ContentBlock::ToolUse(t) => {
                    assert_eq!(t.name, "Bash");
                    assert_eq!(t.id, "tool-123");
                }
                _ => panic!("Expected ToolUse"),
            }
        }
        _ => panic!("Expected AssistantMessage with tool use"),
    }
}

#[tokio::test]
async fn test_query_with_thinking() {
    // Test query with thinking block
    let messages = vec![
        make_thinking_message("Let me think about this...", "The answer is 42."),
        make_result_message("test-session", 0.003),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("What is the answer?", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 2);

    // Check thinking block
    match &results[0] {
        Message::Assistant(a) => {
            assert_eq!(a.content.len(), 2);
            match &a.content[0] {
                ContentBlock::Thinking(t) => {
                    assert_eq!(t.thinking, "Let me think about this...");
                }
                _ => panic!("Expected Thinking block"),
            }
            match &a.content[1] {
                ContentBlock::Text(t) => assert_eq!(t.text, "The answer is 42."),
                _ => panic!("Expected Text block"),
            }
        }
        _ => panic!("Expected AssistantMessage"),
    }
}

#[tokio::test]
async fn test_query_with_error_response() {
    // Test query with error result
    let messages = vec![
        make_assistant_message("Error occurred", "claude-sonnet-4-6"),
        serde_json::json!({
            "type": "result",
            "subtype": "error",
            "duration_ms": 500,
            "duration_api_ms": 0,
            "is_error": true,
            "num_turns": 0,
            "session_id": "test-session",
            "errors": ["Rate limit exceeded"]
        }),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Test query", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 2);

    match &results[1] {
        Message::Result(r) => {
            assert!(r.is_error);
            assert!(r.errors.is_some());
        }
        _ => panic!("Expected ResultMessage"),
    }
}

#[tokio::test]
async fn test_query_with_system_message() {
    // Test query with system message
    let messages = vec![
        serde_json::json!({
            "type": "system",
            "subtype": "task_started",
            "data": {},
            "task_id": "task-1",
            "description": "Processing request",
            "uuid": "uuid-1",
            "session_id": "session-1"
        }),
        make_assistant_message("Done", "claude-sonnet-4-6"),
        make_result_message("session-1", 0.001),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Test", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 3);
    assert!(matches!(&results[0], Message::System(_)));
}

#[tokio::test]
async fn test_client_multi_turn() {
    // Test ClaudeSDKClient multi-turn conversation
    let messages = vec![
        make_assistant_message("Hello! How can I help?", "claude-sonnet-4-6"),
        make_result_message("session-1", 0.001),
        make_assistant_message("I can help with that!", "claude-sonnet-4-6"),
        make_result_message("session-1", 0.002),
    ];

    let options = ClaudeAgentOptions::builder()
        .model("claude-sonnet-4-6")
        .build()
        .unwrap();

    let _client = ClaudeSDKClient::new(Some(options));
    // Note: We can't use custom transport with ClaudeSDKClient directly
    // This test demonstrates the message parsing flow
    // In real usage, SubprocessCLITransport would be used

    // Parse messages directly to verify message handling
    let test_messages = vec![
        make_assistant_message("Hello! How can I help?", "claude-sonnet-4-6"),
        make_result_message("session-1", 0.001),
    ];
    let msg1 = claude_agent_sdk::internal::message_parser::parse_message(&test_messages[0])
        .unwrap()
        .unwrap();
    let msg2 = claude_agent_sdk::internal::message_parser::parse_message(&test_messages[1])
        .unwrap()
        .unwrap();

    assert!(matches!(msg1, Message::Assistant(_)));
    assert!(matches!(msg2, Message::Result(_)));
}

#[tokio::test]
async fn test_query_with_configuration() {
    // Test query with various configuration options
    let messages = vec![
        make_assistant_message("Response with config", "claude-opus-4-8"),
        make_result_message("config-session", 0.005),
    ];

    let options = ClaudeAgentOptions::builder()
        .model("claude-opus-4-8")
        .system_prompt("You are a helpful assistant")
        .max_turns(1)
        .permission_mode(PermissionMode::AcceptEdits)
        .effort(EffortLevel::High)
        .build()
        .unwrap();

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Test with config", Some(options), Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 2);
    match &results[0] {
        Message::Assistant(a) => assert_eq!(a.model, "claude-opus-4-8"),
        _ => panic!("Expected AssistantMessage"),
    }
}

#[tokio::test]
async fn test_query_with_rate_limit_event() {
    // Test query with rate limit event
    let messages = vec![
        serde_json::json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "status": "allowed",
                "resets_at": 1234567890,
                "rate_limit_type": "five_hour",
                "utilization": 0.5
            },
            "uuid": "uuid-rl",
            "session_id": "session-1"
        }),
        make_assistant_message("OK", "claude-sonnet-4-6"),
        make_result_message("session-1", 0.001),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Test", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 3);
    assert!(matches!(&results[0], Message::RateLimitEvent(_)));
}

#[tokio::test]
async fn test_query_with_stream_event() {
    // Test query with stream event (partial messages)
    let messages = vec![
        serde_json::json!({
            "type": "stream_event",
            "uuid": "uuid-se",
            "session_id": "session-1",
            "event": {"type": "content_block_start", "index": 0}
        }),
        make_assistant_message("Final response", "claude-sonnet-4-6"),
        make_result_message("session-1", 0.001),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Test", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 3);
    assert!(matches!(&results[0], Message::StreamEvent(_)));
}

#[tokio::test]
async fn test_query_empty_response() {
    // Test query with no assistant messages before result
    let messages = vec![make_result_message("session-1", 0.0)];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Test", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 1);
    assert!(matches!(&results[0], Message::Result(_)));
}

#[tokio::test]
async fn test_query_multiple_assistant_messages() {
    // Test query with multiple assistant messages
    let messages = vec![
        make_assistant_message("First response", "claude-sonnet-4-6"),
        make_assistant_message("Second response", "claude-sonnet-4-6"),
        make_assistant_message("Third response", "claude-sonnet-4-6"),
        make_result_message("session-1", 0.003),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Test", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 4);
    for i in 0..3 {
        assert!(matches!(&results[i], Message::Assistant(_)));
    }
    assert!(matches!(&results[3], Message::Result(_)));
}

#[tokio::test]
async fn test_builder_all_options() {
    // Test ClaudeAgentOptions builder with all options
    let options = ClaudeAgentOptions::builder()
        .model("claude-sonnet-4-6")
        .fallback_model("claude-haiku-4-5-20251001")
        .system_prompt("You are helpful")
        .max_turns(5)
        .cwd("/home/user/project")
        .cli_path("/usr/local/bin/claude")
        .max_budget_usd(1.0)
        .allowed_tools(vec!["Read".into(), "Bash".into()])
        .disallowed_tools(vec!["Write".into()])
        .permission_mode(PermissionMode::AcceptEdits)
        .session_id("my-session")
        .effort(EffortLevel::High)
        .thinking(ThinkingConfig::Adaptive { display: None })
        .include_partial_messages()
        .build()
        .unwrap();

    assert_eq!(options.model, Some("claude-sonnet-4-6".into()));
    assert_eq!(options.fallback_model, Some("claude-haiku-4-5-20251001".into()));
    assert_eq!(options.max_turns, Some(5));
    assert_eq!(options.max_budget_usd, Some(1.0));
    assert_eq!(options.permission_mode, Some(PermissionMode::AcceptEdits));
    assert!(options.include_partial_messages);
}

#[tokio::test]
async fn test_all_content_block_types() {
    // Test all content block types
    let messages = vec![
        serde_json::json!({
            "type": "assistant",
            "content": [
                {"type": "text", "text": "Here's my response"},
                {"type": "thinking", "thinking": "Let me think...", "signature": "sig"},
                {"type": "tool_use", "id": "t1", "name": "Read", "input": {"path": "/tmp/file"}},
                {"type": "tool_use", "id": "t2", "name": "Bash", "input": {"command": "ls"}}
            ],
            "model": "claude-sonnet-4-6"
        }),
        serde_json::json!({
            "type": "user",
            "content": [
                {"type": "tool_result", "tool_use_id": "t1", "content": "file contents"},
                {"type": "tool_result", "tool_use_id": "t2", "content": "file1.txt\nfile2.txt"}
            ]
        }),
        make_result_message("session-1", 0.005),
    ];

    let transport = Box::new(MockTransport::new(messages));
    let mut stream = query("Read files", None, Some(transport));

    let mut results = Vec::new();
    while let Some(msg) = stream.next().await {
        results.push(msg.unwrap());
    }

    assert_eq!(results.len(), 3);

    // Verify assistant message with mixed content
    match &results[0] {
        Message::Assistant(a) => {
            assert_eq!(a.content.len(), 4);
            assert!(matches!(&a.content[0], ContentBlock::Text(_)));
            assert!(matches!(&a.content[1], ContentBlock::Thinking(_)));
            assert!(matches!(&a.content[2], ContentBlock::ToolUse(_)));
            assert!(matches!(&a.content[3], ContentBlock::ToolUse(_)));
        }
        _ => panic!("Expected AssistantMessage"),
    }
}
