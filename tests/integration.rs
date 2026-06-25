use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use async_trait::async_trait;
use claude_agent_sdk::control::*;
use claude_agent_sdk::*;
use futures::Stream;
use futures::StreamExt;

// ============================================================================
// Mock Transport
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

    fn written_messages(&self) -> Vec<String> {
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
                        "initialize" => {
                            serde_json::json!({
                                "type": "control_response",
                                "response": {
                                    "subtype": "success",
                                    "request_id": request_id,
                                    "response": null
                                }
                            })
                        }
                        _ => {
                            serde_json::json!({
                                "type": "control_response",
                                "response": {
                                    "subtype": "success",
                                    "request_id": request_id,
                                    "response": null
                                }
                            })
                        }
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

fn make_assistant_message(text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "assistant",
        "content": [{"type": "text", "text": text}],
        "model": "claude-sonnet-4-6"
    })
}

fn make_result_message(session_id: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "result",
        "subtype": "completed",
        "duration_ms": 1000,
        "duration_api_ms": 500,
        "is_error": false,
        "num_turns": 1,
        "session_id": session_id
    })
}

fn make_user_message(text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "user",
        "content": text
    })
}

fn make_system_message(subtype: &str) -> serde_json::Value {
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

// ============================================================================
// Tests
// ============================================================================

#[test]
fn test_mock_transport_basic() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let messages = vec![
            make_assistant_message("Hello!"),
            make_result_message("test-session"),
        ];

        let mut transport = MockTransport::new(messages);
        transport.connect().await.unwrap();
        assert!(transport.is_ready());

        let mut stream = transport.read_messages();
        let msg1 = stream.next().await.unwrap().unwrap();
        assert_eq!(msg1["type"], "assistant");

        let msg2 = stream.next().await.unwrap().unwrap();
        assert_eq!(msg2["type"], "result");

        assert!(stream.next().await.is_none());

        transport.close().await.unwrap();
        assert!(!transport.is_ready());
    });
}

#[test]
fn test_message_parser_assistant() {
    let json = make_assistant_message("Hello!");
    let msg = message_parser::parse_message(&json).unwrap().unwrap();

    match msg {
        Message::Assistant(a) => {
            assert_eq!(a.model, "claude-sonnet-4-6");
            assert_eq!(a.content.len(), 1);
            match &a.content[0] {
                ContentBlock::Text(t) => assert_eq!(t.text, "Hello!"),
                _ => panic!("Expected TextBlock"),
            }
        }
        _ => panic!("Expected AssistantMessage"),
    }
}

#[test]
fn test_message_parser_result() {
    let json = make_result_message("test-session");
    let msg = message_parser::parse_message(&json).unwrap().unwrap();

    match msg {
        Message::Result(r) => {
            assert_eq!(r.session_id, "test-session");
            assert!(!r.is_error);
            assert_eq!(r.num_turns, 1);
        }
        _ => panic!("Expected ResultMessage"),
    }
}

#[test]
fn test_message_parser_user() {
    let json = make_user_message("Hello!");
    let msg = message_parser::parse_message(&json).unwrap().unwrap();

    match msg {
        Message::User(u) => match u.content {
            UserMessageContent::Text(t) => assert_eq!(t, "Hello!"),
            _ => panic!("Expected Text content"),
        },
        _ => panic!("Expected UserMessage"),
    }
}

#[test]
fn test_message_parser_system() {
    let json = make_system_message("task_started");
    let msg = message_parser::parse_message(&json).unwrap().unwrap();

    match msg {
        Message::System(s) => {
            assert_eq!(s.subtype, "task_started");
        }
        _ => panic!("Expected SystemMessage"),
    }
}

#[test]
fn test_message_parser_unknown_type() {
    let json = serde_json::json!({
        "type": "unknown_future_type",
        "data": "something"
    });
    let msg = message_parser::parse_message(&json).unwrap();
    assert!(msg.is_none(), "Unknown types should return None");
}

#[test]
fn test_message_parser_missing_type() {
    let json = serde_json::json!({
        "data": "something"
    });
    let result = message_parser::parse_message(&json);
    assert!(result.is_err(), "Missing type should return error");
}

#[test]
fn test_message_serde_roundtrip() {
    // Note: SystemMessage roundtrip is lossy because the generic SystemMessage wrapper
    // stores the entire message in `data`, so re-parsing loses the top-level fields.
    let messages = vec![
        make_assistant_message("Hello!"),
        make_result_message("test-session"),
        make_user_message("Hi!"),
    ];

    for json in messages {
        let msg = message_parser::parse_message(&json).unwrap().unwrap();
        let serialized = serde_json::to_value(&msg).unwrap();
        // Re-parse to verify roundtrip
        let msg2 = message_parser::parse_message(&serialized).unwrap().unwrap();
        assert_eq!(msg, msg2);
    }
}

#[test]
fn test_content_block_types() {
    // Test text block
    let text_json = serde_json::json!({"type": "text", "text": "hello"});
    let block: ContentBlock = serde_json::from_value(text_json).unwrap();
    match block {
        ContentBlock::Text(t) => assert_eq!(t.text, "hello"),
        _ => panic!("Expected Text"),
    }

    // Test tool_use block
    let tool_json = serde_json::json!({
        "type": "tool_use",
        "id": "test-id",
        "name": "Bash",
        "input": {"command": "ls"}
    });
    let block: ContentBlock = serde_json::from_value(tool_json).unwrap();
    match block {
        ContentBlock::ToolUse(t) => {
            assert_eq!(t.id, "test-id");
            assert_eq!(t.name, "Bash");
        }
        _ => panic!("Expected ToolUse"),
    }

    // Test thinking block
    let think_json = serde_json::json!({
        "type": "thinking",
        "thinking": "Let me think...",
        "signature": "sig123"
    });
    let block: ContentBlock = serde_json::from_value(think_json).unwrap();
    match block {
        ContentBlock::Thinking(t) => {
            assert_eq!(t.thinking, "Let me think...");
            assert_eq!(t.signature, "sig123");
        }
        _ => panic!("Expected Thinking"),
    }
}

#[test]
fn test_builder_validation() {
    // Valid config
    let options = ClaudeAgentOptions::builder()
        .model("claude-sonnet-4-6")
        .max_turns(10)
        .build();
    assert!(options.is_ok());

    // Conflict: continue_conversation + resume
    let options = ClaudeAgentOptions::builder()
        .continue_conversation()
        .resume("session-123")
        .build();
    assert!(options.is_err());

    // Conflict: continue_conversation + session_id
    let options = ClaudeAgentOptions::builder()
        .continue_conversation()
        .session_id("session-123")
        .build();
    assert!(options.is_err());
}

#[test]
fn test_permission_mode_serde() {
    let modes = vec![
        (PermissionMode::Default, "default"),
        (PermissionMode::AcceptEdits, "acceptEdits"),
        (PermissionMode::Plan, "plan"),
        (PermissionMode::BypassPermissions, "bypassPermissions"),
        (PermissionMode::DontAsk, "dontAsk"),
        (PermissionMode::Auto, "auto"),
    ];

    for (mode, expected) in modes {
        let json = serde_json::to_value(&mode).unwrap();
        assert_eq!(json.as_str().unwrap(), expected);
        let deserialized: PermissionMode = serde_json::from_value(json).unwrap();
        assert_eq!(deserialized, mode);
    }
}

#[test]
fn test_thinking_config_serde() {
    let configs = vec![
        ThinkingConfig::Adaptive { display: None },
        ThinkingConfig::Enabled {
            budget_tokens: 10000,
            display: Some(ThinkingDisplay::Summarized),
        },
        ThinkingConfig::Disabled,
    ];

    for config in configs {
        let json = serde_json::to_value(&config).unwrap();
        let deserialized: ThinkingConfig = serde_json::from_value(json).unwrap();
        assert_eq!(deserialized, config);
    }
}

#[test]
fn test_effort_level_serde() {
    let levels = vec![
        EffortLevel::Low,
        EffortLevel::Medium,
        EffortLevel::High,
        EffortLevel::Xhigh,
        EffortLevel::Max,
    ];

    for level in levels {
        let json = serde_json::to_value(&level).unwrap();
        let deserialized: EffortLevel = serde_json::from_value(json).unwrap();
        assert_eq!(deserialized, level);
    }
}

#[test]
fn test_rate_limit_status_serde() {
    let statuses = vec![
        RateLimitStatus::Allowed,
        RateLimitStatus::AllowedWarning,
        RateLimitStatus::Rejected,
    ];

    for status in statuses {
        let json = serde_json::to_value(&status).unwrap();
        let deserialized: RateLimitStatus = serde_json::from_value(json).unwrap();
        assert_eq!(deserialized, status);
    }
}

#[test]
fn test_hook_event_serde() {
    let events = vec![
        HookEvent::PreToolUse,
        HookEvent::PostToolUse,
        HookEvent::PostToolUseFailure,
        HookEvent::UserPromptSubmit,
        HookEvent::Stop,
        HookEvent::SubagentStop,
        HookEvent::PreCompact,
        HookEvent::Notification,
        HookEvent::SubagentStart,
        HookEvent::PermissionRequest,
    ];

    for event in events {
        let json = serde_json::to_value(&event).unwrap();
        let deserialized: HookEvent = serde_json::from_value(json).unwrap();
        assert_eq!(deserialized, event);
    }
}

#[test]
fn test_agent_definition_serde() {
    let agent = AgentDefinition {
        description: "Code reviewer".into(),
        prompt: "Review code for bugs".into(),
        tools: Some(vec!["Read".into()]),
        disallowed_tools: Some(vec!["Write".into()]),
        model: Some("claude-sonnet-4-6".into()),
        skills: None,
        memory: None,
        mcp_servers: None,
        initial_prompt: None,
        max_turns: Some(5),
        background: Some(false),
        effort: Some(EffortOrLevel::Level(EffortLevel::High)),
        permission_mode: Some(PermissionMode::AcceptEdits),
    };

    let json = serde_json::to_value(&agent).unwrap();
    assert_eq!(json["description"], "Code reviewer");
    assert_eq!(json["prompt"], "Review code for bugs");
    assert_eq!(json["maxTurns"], 5);
    assert_eq!(json["background"], false);

    let deserialized: AgentDefinition = serde_json::from_value(json).unwrap();
    assert_eq!(deserialized.description, "Code reviewer");
    assert_eq!(deserialized.max_turns, Some(5));
}

#[test]
fn test_mcp_server_config_serde() {
    // Stdio
    let config = McpServerConfig::Stdio {
        command: "node".into(),
        args: Some(vec!["server.js".into()]),
        env: None,
    };
    let json = serde_json::to_value(&config).unwrap();
    assert_eq!(json["type"], "stdio");
    assert_eq!(json["command"], "node");

    // SSE
    let config = McpServerConfig::Sse {
        url: "http://localhost:3000".into(),
        headers: None,
    };
    let json = serde_json::to_value(&config).unwrap();
    assert_eq!(json["type"], "sse");
    assert_eq!(json["url"], "http://localhost:3000");
}

#[test]
fn test_control_request_serde() {
    let request = SdkControlRequest {
        type_name: "control_request".into(),
        request_id: "test-123".into(),
        request: ControlRequestPayload::Initialize {
            hooks: None,
            agents: None,
        },
    };

    let json = serde_json::to_value(&request).unwrap();
    assert_eq!(json["type"], "control_request");
    assert_eq!(json["request_id"], "test-123");
    assert_eq!(json["request"]["subtype"], "initialize");
}

#[test]
fn test_control_response_serde() {
    let json = serde_json::json!({
        "type": "control_response",
        "response": {
            "subtype": "success",
            "request_id": "test-123",
            "response": {"key": "value"}
        }
    });

    let response: SdkControlResponse = serde_json::from_value(json).unwrap();
    match response.response {
        ControlResponsePayload::Success {
            request_id,
            response,
        } => {
            assert_eq!(request_id, "test-123");
            assert!(response.is_some());
        }
        _ => panic!("Expected Success"),
    }
}

#[test]
fn test_result_message_with_optional_fields() {
    let json = serde_json::json!({
        "type": "result",
        "subtype": "completed",
        "duration_ms": 5000,
        "duration_api_ms": 3000,
        "is_error": false,
        "num_turns": 3,
        "session_id": "session-abc",
        "total_cost_usd": 0.05,
        "result": "Task completed successfully"
    });

    let msg = message_parser::parse_message(&json).unwrap().unwrap();
    match msg {
        Message::Result(r) => {
            assert_eq!(r.total_cost_usd, Some(0.05));
            assert_eq!(r.result.as_deref(), Some("Task completed successfully"));
            assert_eq!(r.stop_reason, None);
        }
        _ => panic!("Expected ResultMessage"),
    }
}

#[test]
fn test_error_types_display() {
    // Connection error
    let err = ClaudeSdkError::Connection("test error".into());
    assert!(err.to_string().contains("connection error"));
    assert!(err.to_string().contains("test error"));

    // NotFound error
    let err = ClaudeSdkError::NotFound {
        message: "CLI not found".into(),
        cli_path: Some("/usr/bin/claude".into()),
    };
    assert!(err.to_string().contains("CLI not found"));

    // Process error
    let err = ClaudeSdkError::Process {
        message: "exited".into(),
        exit_code: Some(1),
        stderr: Some("error output".into()),
    };
    assert!(err.to_string().contains("process error"));
    assert!(err.to_string().contains("1"));

    // JsonDecode error
    let err = ClaudeSdkError::JsonDecode {
        truncated_line: "{bad json".into(),
        source: serde_json::from_str::<serde_json::Value>("{bad").unwrap_err(),
    };
    assert!(err.to_string().contains("JSON decode error"));

    // MessageParse error
    let err = ClaudeSdkError::MessageParse {
        message: "missing field".into(),
        data: None,
    };
    assert!(err.to_string().contains("message parse error"));
}

#[test]
fn test_config_error_display() {
    let err = ConfigError::Conflict("conflict".into());
    assert!(err.to_string().contains("conflicting options"));

    let err = ConfigError::InvalidValue("bad value".into());
    assert!(err.to_string().contains("invalid value"));
}

#[test]
fn test_assistant_message_error_serde() {
    let errors = vec![
        AssistantMessageError::AuthenticationFailed,
        AssistantMessageError::BillingError,
        AssistantMessageError::RateLimit,
        AssistantMessageError::InvalidRequest,
        AssistantMessageError::ServerError,
        AssistantMessageError::Unknown,
    ];

    for err in errors {
        let json = serde_json::to_value(&err).unwrap();
        let deserialized: AssistantMessageError = serde_json::from_value(json).unwrap();
        assert_eq!(deserialized, err);
    }
}

#[test]
fn test_task_notification_status_serde() {
    let statuses = vec![
        TaskNotificationStatus::Completed,
        TaskNotificationStatus::Failed,
        TaskNotificationStatus::Stopped,
    ];

    for status in statuses {
        let json = serde_json::to_value(&status).unwrap();
        let deserialized: TaskNotificationStatus = serde_json::from_value(json).unwrap();
        assert_eq!(deserialized, status);
    }
}

#[test]
fn test_terminal_task_statuses() {
    assert!(TERMINAL_TASK_STATUSES.contains(&"completed"));
    assert!(TERMINAL_TASK_STATUSES.contains(&"failed"));
    assert!(TERMINAL_TASK_STATUSES.contains(&"stopped"));
    assert!(TERMINAL_TASK_STATUSES.contains(&"killed"));
    assert_eq!(TERMINAL_TASK_STATUSES.len(), 4);
}

#[test]
fn test_mock_transport_write_captures() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let messages = vec![];
        let mut transport = MockTransport::new(messages);
        transport.connect().await.unwrap();

        transport.write("test message 1").await.unwrap();
        transport.write("test message 2").await.unwrap();

        let written = transport.written_messages();
        assert_eq!(written.len(), 2);
        assert_eq!(written[0], "test message 1");
        assert_eq!(written[1], "test message 2");
    });
}

#[test]
fn test_mock_transport_auto_responds_initialize() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let messages = vec![];
        let mut transport = MockTransport::new(messages);
        transport.connect().await.unwrap();

        // Write a control request
        let request = serde_json::json!({
            "type": "control_request",
            "request_id": "test-init",
            "request": {
                "subtype": "initialize",
                "hooks": null,
                "agents": null
            }
        });
        transport.write(&request.to_string()).await.unwrap();

        // The mock should have auto-responded
        let mut stream = transport.read_messages();
        let response = stream.next().await.unwrap().unwrap();
        assert_eq!(response["type"], "control_response");
        assert_eq!(response["response"]["subtype"], "success");
        assert_eq!(response["response"]["request_id"], "test-init");
    });
}

#[test]
fn test_unknown_message_type_skipped() {
    let json = serde_json::json!({
        "type": "some_future_type",
        "data": {"key": "value"}
    });
    let result = message_parser::parse_message(&json).unwrap();
    assert!(
        result.is_none(),
        "Unknown types should return None for forward compatibility"
    );
}

#[test]
fn test_builder_default_values() {
    let options = ClaudeAgentOptions::builder().build().unwrap();
    assert!(options.model.is_none());
    assert!(options.max_turns.is_none());
    assert!(options.cwd.is_none());
    assert!(!options.continue_conversation);
    assert!(options.add_dirs.is_empty());
    assert!(options.env.is_empty());
    assert!(!options.include_partial_messages);
}

#[test]
fn test_builder_all_core_fields() {
    use std::collections::HashMap;

    let mut env = HashMap::new();
    env.insert("KEY".into(), "VALUE".into());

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
        .env(env)
        .effort(EffortLevel::High)
        .include_partial_messages()
        .build()
        .unwrap();

    assert_eq!(options.model, Some("claude-sonnet-4-6".into()));
    assert_eq!(
        options.fallback_model,
        Some("claude-haiku-4-5-20251001".into())
    );
    assert_eq!(options.max_turns, Some(5));
    assert_eq!(options.max_budget_usd, Some(1.0));
    assert_eq!(options.permission_mode, Some(PermissionMode::AcceptEdits));
    assert_eq!(options.session_id, Some("my-session".into()));
    assert!(options.include_partial_messages);
}

// Make parse_message accessible for tests
use claude_agent_sdk::internal::message_parser;

// ============================================================================
// Phase 2: Tools feature tests
// ============================================================================

#[cfg(feature = "tools")]
mod tools_tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn test_permission_callback_serde() {
        let result = PermissionResult::Allow {
            updated_input: None,
            updated_permissions: None,
        };
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["behavior"], "allow");

        let result = PermissionResult::Deny {
            message: "Not allowed".into(),
            interrupt: false,
        };
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["behavior"], "deny");
        assert_eq!(json["message"], "Not allowed");
    }

    #[test]
    fn test_hook_json_output_serde() {
        let output = HookJsonOutput::Sync(SyncHookOutput {
            r#continue: Some(true),
            ..Default::default()
        });
        let json = serde_json::to_value(&output).unwrap();
        assert_eq!(json["continue"], true);

        let output = HookJsonOutput::Sync(SyncHookOutput {
            r#continue: Some(false),
            decision: Some("block".into()),
            reason: Some("Blocked by policy".into()),
            ..Default::default()
        });
        let json = serde_json::to_value(&output).unwrap();
        assert_eq!(json["continue"], false);
        assert_eq!(json["decision"], "block");
    }

    #[test]
    fn test_hook_input_serde() {
        let json = serde_json::json!({
            "hook_event_name": "PreToolUse",
            "sessionId": "session-123",
            "transcriptPath": "/tmp/transcript.jsonl",
            "cwd": "/home/user",
            "toolName": "Bash",
            "toolInput": {"command": "ls"},
            "toolUseId": "tool-123"
        });

        let input: HookInput = serde_json::from_value(json).unwrap();
        match input {
            HookInput::PreToolUse(pre) => {
                assert_eq!(pre.tool_name, "Bash");
                assert_eq!(pre.tool_use_id, "tool-123");
                assert_eq!(pre.base.session_id, "session-123");
            }
            _ => panic!("Expected PreToolUse"),
        }
    }

    #[test]
    fn test_hook_specific_output_serde() {
        let output = HookSpecificOutput::PreToolUse {
            permission_decision: Some(PermissionDecision::Deny),
            permission_decision_reason: Some("Security policy".into()),
            updated_input: None,
            additional_context: None,
        };
        let json = serde_json::to_value(&output).unwrap();
        // The tag is "hookEventName" which adds the variant name
        // Note: serde's rename_all on tagged enums doesn't rename fields inside variants
        // Fields keep their Rust snake_case names
        assert_eq!(json["hookEventName"], "PreToolUse");
        assert_eq!(json["permission_decision"], "deny");
        assert_eq!(json["permission_decision_reason"], "Security policy");
    }

    #[test]
    fn test_tool_permission_context_serde() {
        let ctx = ToolPermissionContext {
            signal: None,
            suggestions: vec![],
            tool_use_id: Some("tool-123".into()),
            agent_id: None,
            blocked_path: None,
            decision_reason: None,
            title: Some("Execute Bash command".into()),
            display_name: Some("Bash".into()),
            description: Some("Run shell command".into()),
        };

        let json = serde_json::to_value(&ctx).unwrap();
        assert_eq!(json["toolUseId"], "tool-123");
        assert_eq!(json["title"], "Execute Bash command");
        assert_eq!(json["displayName"], "Bash");
    }

    #[test]
    fn test_mcp_server_config_types() {
        // Stdio
        let config = McpServerConfig::Stdio {
            command: "node".into(),
            args: Some(vec!["server.js".into(), "--port".into(), "3000".into()]),
            env: Some(HashMap::from([("NODE_ENV".into(), "production".into())])),
        };
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["type"], "stdio");
        assert_eq!(json["command"], "node");
        assert_eq!(json["args"][0], "server.js");

        // SSE
        let config = McpServerConfig::Sse {
            url: "http://localhost:3000/sse".into(),
            headers: Some(HashMap::from([(
                "Authorization".into(),
                "Bearer token".into(),
            )])),
        };
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["type"], "sse");
        assert_eq!(json["url"], "http://localhost:3000/sse");

        // HTTP
        let config = McpServerConfig::Http {
            url: "http://localhost:3000".into(),
            headers: None,
        };
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["type"], "http");
    }

    #[test]
    fn test_control_request_can_use_tool() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "req-123".into(),
            request: ControlRequestPayload::CanUseTool {
                tool_name: "Bash".into(),
                input: serde_json::json!({"command": "ls"}),
                permission_suggestions: None,
                blocked_path: None,
                decision_reason: None,
                title: None,
                display_name: None,
                description: None,
                tool_use_id: "tool-123".into(),
                agent_id: None,
            },
        };

        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["type"], "control_request");
        assert_eq!(json["request"]["subtype"], "can_use_tool");
        assert_eq!(json["request"]["tool_name"], "Bash");
        assert_eq!(json["request"]["tool_use_id"], "tool-123");
    }

    #[test]
    fn test_control_request_interrupt() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "req-456".into(),
            request: ControlRequestPayload::Interrupt,
        };

        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "interrupt");
    }

    #[test]
    fn test_control_request_set_permission_mode() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "req-789".into(),
            request: ControlRequestPayload::SetPermissionMode {
                mode: PermissionMode::AcceptEdits,
            },
        };

        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "set_permission_mode");
        assert_eq!(json["request"]["mode"], "acceptEdits");
    }

    #[test]
    fn test_hook_matcher_creation() {
        let matcher = HookMatcher {
            matcher: Some("Bash|Write".into()),
            hooks: vec![],
            timeout: Some(30.0),
        };

        assert_eq!(matcher.matcher.as_deref(), Some("Bash|Write"));
        assert_eq!(matcher.timeout, Some(30.0));
        assert!(matcher.hooks.is_empty());
    }

    #[test]
    fn test_builder_with_tools_config() {
        let options = ClaudeAgentOptions::builder()
            .model("claude-sonnet-4-6")
            .permission_mode(PermissionMode::AcceptEdits)
            .allowed_tools(vec!["Read".into(), "Bash".into()])
            .disallowed_tools(vec!["Write".into()])
            .build()
            .unwrap();

        assert_eq!(options.permission_mode, Some(PermissionMode::AcceptEdits));
        assert_eq!(
            options.allowed_tools,
            Some(vec!["Read".into(), "Bash".into()])
        );
        assert_eq!(options.disallowed_tools, Some(vec!["Write".into()]));
    }

    #[test]
    fn test_builder_with_mcp_config() {
        use claude_agent_sdk::types::McpServersInput;

        let mut servers = HashMap::new();
        servers.insert(
            "calc".into(),
            McpServerConfig::Stdio {
                command: "node".into(),
                args: Some(vec!["calc-server.js".into()]),
                env: None,
            },
        );

        let options = ClaudeAgentOptions::builder()
            .mcp_servers(McpServersInput::Map(servers))
            .strict_mcp_config()
            .build()
            .unwrap();

        assert!(options.mcp_servers.is_some());
        assert!(options.strict_mcp_config);
    }

    #[test]
    fn test_permission_result_roundtrip() {
        let allow = PermissionResult::Allow {
            updated_input: Some(serde_json::json!({"command": "ls -la"})),
            updated_permissions: None,
        };
        let json = serde_json::to_value(&allow).unwrap();
        let deserialized: PermissionResult = serde_json::from_value(json).unwrap();
        match deserialized {
            PermissionResult::Allow { updated_input, .. } => {
                assert!(updated_input.is_some());
                assert_eq!(updated_input.unwrap()["command"], "ls -la");
            }
            _ => panic!("Expected Allow"),
        }

        let deny = PermissionResult::Deny {
            message: "Blocked by policy".into(),
            interrupt: true,
        };
        let json = serde_json::to_value(&deny).unwrap();
        let deserialized: PermissionResult = serde_json::from_value(json).unwrap();
        match deserialized {
            PermissionResult::Deny { message, interrupt } => {
                assert_eq!(message, "Blocked by policy");
                assert!(interrupt);
            }
            _ => panic!("Expected Deny"),
        }
    }

    #[test]
    fn test_hook_json_output_async() {
        let output = HookJsonOutput::Async(AsyncHookOutput {
            r#async: true,
            async_timeout: Some(60),
        });
        let json = serde_json::to_value(&output).unwrap();
        assert_eq!(json["async"], true);
        assert_eq!(json["asyncTimeout"], 60);
    }

    #[test]
    fn test_control_request_hook_callback() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "hook-req-1".into(),
            request: ControlRequestPayload::HookCallback {
                callback_id: "cb-123".into(),
                input: serde_json::json!({
                    "hook_event_name": "PreToolUse",
                    "sessionId": "s1",
                    "transcriptPath": "/tmp/t.jsonl",
                    "cwd": "/home/user",
                    "toolName": "Bash",
                    "toolInput": {"command": "ls"},
                    "toolUseId": "tu-1"
                }),
                tool_use_id: Some("tu-1".into()),
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "hook_callback");
        assert_eq!(json["request"]["callback_id"], "cb-123");
    }

    #[test]
    fn test_control_request_mcp_message() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "mcp-req-1".into(),
            request: ControlRequestPayload::McpMessage {
                server_name: "calc".into(),
                message: serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": "tools/list",
                    "id": 1
                }),
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "mcp_message");
        assert_eq!(json["request"]["server_name"], "calc");
    }

    #[test]
    fn test_control_request_rewind_files() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "rewind-1".into(),
            request: ControlRequestPayload::RewindFiles {
                user_message_id: "msg-uuid-123".into(),
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "rewind_files");
        assert_eq!(json["request"]["user_message_id"], "msg-uuid-123");
    }

    #[test]
    fn test_control_request_stop_task() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "stop-1".into(),
            request: ControlRequestPayload::StopTask {
                task_id: "task-abc".into(),
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "stop_task");
        assert_eq!(json["request"]["task_id"], "task-abc");
    }

    #[test]
    fn test_control_request_set_model() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "model-1".into(),
            request: ControlRequestPayload::SetModel {
                model: Some("claude-opus-4-8".into()),
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "set_model");
        assert_eq!(json["request"]["model"], "claude-opus-4-8");
    }

    #[test]
    fn test_control_request_mcp_reconnect() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "reconnect-1".into(),
            request: ControlRequestPayload::McpReconnect {
                server_name: "calc".into(),
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "mcp_reconnect");
        assert_eq!(json["request"]["serverName"], "calc");
    }

    #[test]
    fn test_control_request_mcp_toggle() {
        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: "toggle-1".into(),
            request: ControlRequestPayload::McpToggle {
                server_name: "calc".into(),
                enabled: false,
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["request"]["subtype"], "mcp_toggle");
        assert_eq!(json["request"]["serverName"], "calc");
        assert_eq!(json["request"]["enabled"], false);
    }

    #[test]
    fn test_control_response_error() {
        let json = serde_json::json!({
            "type": "control_response",
            "response": {
                "subtype": "error",
                "request_id": "req-err-1",
                "error": "Permission denied"
            }
        });

        let response: SdkControlResponse = serde_json::from_value(json).unwrap();
        match response.response {
            ControlResponsePayload::Error { request_id, error } => {
                assert_eq!(request_id, "req-err-1");
                assert_eq!(error, "Permission denied");
            }
            _ => panic!("Expected Error"),
        }
    }
}
