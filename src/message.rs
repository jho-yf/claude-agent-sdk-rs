use serde::{Deserialize, Serialize};

use crate::types::{
    AssistantMessageError, DeferredToolUse, ServerToolName, TaskNotificationStatus, TaskUsage,
};

// ============================================================================
// Top-level message type (spec §3.2)
// ============================================================================

/// Top-level message type. Each JSON line from CLI is parsed into one variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Message {
    #[serde(rename = "user")]
    User(UserMessage),
    #[serde(rename = "assistant")]
    Assistant(AssistantMessage),
    #[serde(rename = "system")]
    System(SystemMessage),
    #[serde(rename = "result")]
    Result(ResultMessage),
    #[serde(rename = "stream_event")]
    StreamEvent(StreamEvent),
    #[serde(rename = "rate_limit_event")]
    RateLimitEvent(RateLimitEvent),
}

// ============================================================================
// Content blocks (spec §3.3)
// ============================================================================

/// Content block. Carries different types of content in assistant messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ContentBlock {
    #[serde(rename = "text")]
    Text(TextBlock),
    #[serde(rename = "thinking")]
    Thinking(ThinkingBlock),
    #[serde(rename = "tool_use")]
    ToolUse(ToolUseBlock),
    #[serde(rename = "tool_result")]
    ToolResult(ToolResultBlock),
    #[serde(rename = "server_tool_use")]
    ServerToolUse(ServerToolUseBlock),
    #[serde(rename = "server_tool_result")]
    ServerToolResult(ServerToolResultBlock),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct TextBlock {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct ThinkingBlock {
    pub thinking: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct ToolUseBlock {
    pub id: String,
    pub name: String,
    pub input: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct ToolResultBlock {
    pub tool_use_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<ToolResultContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
}

/// Tool result content: plain text or structured list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolResultContent {
    Text(String),
    List(Vec<serde_json::Value>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct ServerToolUseBlock {
    pub id: String,
    pub name: ServerToolName,
    pub input: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct ServerToolResultBlock {
    pub tool_use_id: String,
    pub content: serde_json::Value,
}

// ============================================================================
// Message structures (spec §3.4)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct UserMessage {
    #[serde(default)]
    pub content: UserMessageContent,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_result: Option<serde_json::Value>,
    /// CLI may nest content inside a `message` object (same pattern as AssistantMessage)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<UserMessageInner>,
}

/// Inner message object from CLI for user messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserMessageInner {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default)]
    pub content: UserMessageContent,
}

impl UserMessage {
    /// Get content blocks, handling the CLI's nested message format.
    ///
    /// The CLI may place content at the top level or nested inside `message.content`.
    /// This method checks both locations and returns whichever has data.
    pub fn content_blocks(&self) -> &UserMessageContent {
        match &self.content {
            UserMessageContent::Blocks(blocks) if blocks.is_empty() => {
                if let Some(ref msg) = self.message {
                    &msg.content
                } else {
                    &self.content
                }
            }
            _ => &self.content,
        }
    }
}

/// User message content: plain text or content block list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UserMessageContent {
    Text(String),
    Blocks(Vec<ContentBlock>),
}

impl Default for UserMessageContent {
    fn default() -> Self {
        UserMessageContent::Blocks(vec![])
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct AssistantMessage {
    #[serde(default)]
    pub content: Vec<ContentBlock>,
    #[serde(default)]
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AssistantMessageError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    /// The raw message object from CLI (contains nested content)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<ClaudeMessage>,
}

/// Raw Claude API message object from CLI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct ClaudeMessage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub msg_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub content: Vec<ContentBlock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<serde_json::Value>,
}

impl AssistantMessage {
    /// Get content blocks, handling the CLI's nested message format.
    ///
    /// The CLI may place content at the top level or nested inside `message.content`.
    /// This method checks both locations and returns whichever has data.
    pub fn content_blocks(&self) -> &[ContentBlock] {
        if !self.content.is_empty() {
            &self.content
        } else if let Some(ref msg) = self.message {
            &msg.content
        } else {
            &[]
        }
    }

    /// Get the model name, handling the CLI's nested message format.
    pub fn effective_model(&self) -> &str {
        if !self.model.is_empty() {
            &self.model
        } else if let Some(ref msg) = self.message {
            msg.model.as_deref().unwrap_or("")
        } else {
            ""
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct SystemMessage {
    pub subtype: String,
    #[serde(default)]
    pub data: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultMessage {
    pub subtype: String,
    pub duration_ms: u64,
    pub duration_api_ms: u64,
    pub is_error: bool,
    pub num_turns: u32,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_cost_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structured_output: Option<serde_json::Value>,
    #[serde(alias = "modelUsage", skip_serializing_if = "Option::is_none")]
    pub model_usage: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_denials: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deferred_tool_use: Option<DeferredToolUse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_error_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct StreamEvent {
    pub uuid: String,
    pub session_id: String,
    pub event: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
}

// ============================================================================
// System message subtypes (spec §3.2)
// ============================================================================

/// Task started notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct TaskStartedMessage {
    pub subtype: String,
    pub data: serde_json::Value,
    pub task_id: String,
    pub description: String,
    pub uuid: String,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_type: Option<String>,
}

/// Task progress notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct TaskProgressMessage {
    pub subtype: String,
    pub data: serde_json::Value,
    pub task_id: String,
    pub description: String,
    pub usage: TaskUsage,
    pub uuid: String,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_tool_name: Option<String>,
}

/// Task completed/failed/stopped notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct TaskNotificationMessage {
    pub subtype: String,
    pub data: serde_json::Value,
    pub task_id: String,
    pub status: TaskNotificationStatus,
    pub output_file: String,
    pub summary: String,
    pub uuid: String,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<TaskUsage>,
}

/// Task updated notification. Background task status change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct TaskUpdatedMessage {
    pub subtype: String,
    pub data: serde_json::Value,
    pub task_id: String,
    pub patch: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<crate::types::TaskUpdatedStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
}

/// External storage mirror write failure notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct MirrorErrorMessage {
    pub subtype: String,
    pub data: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<crate::session::SessionKey>,
    #[serde(default)]
    pub error: String,
}

/// Hook event notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct HookEventMessage {
    pub subtype: String,
    #[serde(default)]
    pub data: serde_json::Value,
    #[serde(default)]
    pub hook_event_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
}

// ============================================================================
// Rate limit types (spec §3.5)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct RateLimitInfo {
    pub status: crate::types::RateLimitStatus,
    #[serde(alias = "resetsAt", skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
    #[serde(alias = "rateLimitType", skip_serializing_if = "Option::is_none")]
    pub rate_limit_type: Option<crate::types::RateLimitType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utilization: Option<f64>,
    #[serde(alias = "overageStatus", skip_serializing_if = "Option::is_none")]
    pub overage_status: Option<crate::types::RateLimitStatus>,
    #[serde(alias = "overageResetsAt", skip_serializing_if = "Option::is_none")]
    pub overage_resets_at: Option<i64>,
    #[serde(alias = "overageDisabledReason", skip_serializing_if = "Option::is_none")]
    pub overage_disabled_reason: Option<String>,
    #[serde(default)]
    pub raw: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]

pub struct RateLimitEvent {
    pub rate_limit_info: RateLimitInfo,
    pub uuid: String,
    pub session_id: String,
}
