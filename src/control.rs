use serde::{Deserialize, Serialize};

use crate::types::PermissionMode;

// ============================================================================
// SDK Control Protocol types (spec §3.11)
//
// Note: The control protocol uses snake_case for fields like `request_id`
// (NOT camelCase). Only the `type` field is explicitly renamed.
// We do NOT use `rename_all = "camelCase"` here.
// ============================================================================

/// SDK control request. Sent to CLI via stdin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SdkControlRequest {
    #[serde(rename = "type")]
    pub type_name: String, // Always "control_request"
    pub request_id: String,
    pub request: ControlRequestPayload,
}

/// Control request payload. Discriminated by `subtype`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "subtype")]
pub enum ControlRequestPayload {
    /// Interrupt current execution.
    #[serde(rename = "interrupt")]
    Interrupt,

    /// Tool permission query.
    #[serde(rename = "can_use_tool")]
    CanUseTool {
        tool_name: String,
        input: serde_json::Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        permission_suggestions: Option<Vec<serde_json::Value>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        blocked_path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        decision_reason: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        tool_use_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
    },

    /// Initialization handshake.
    #[serde(rename = "initialize")]
    Initialize {
        #[serde(skip_serializing_if = "Option::is_none")]
        hooks: Option<serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        agents: Option<serde_json::Value>,
    },

    /// Switch permission mode.
    #[serde(rename = "set_permission_mode")]
    SetPermissionMode { mode: PermissionMode },

    /// Switch model.
    #[serde(rename = "set_model")]
    SetModel {
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },

    /// Hook callback.
    #[serde(rename = "hook_callback")]
    HookCallback {
        callback_id: String,
        input: serde_json::Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        tool_use_id: Option<String>,
    },

    /// MCP message forwarding.
    #[serde(rename = "mcp_message")]
    McpMessage {
        server_name: String,
        message: serde_json::Value,
    },

    /// File rewind.
    #[serde(rename = "rewind_files")]
    RewindFiles { user_message_id: String },

    /// MCP server reconnect.
    #[serde(rename = "mcp_reconnect")]
    McpReconnect {
        #[serde(rename = "serverName")]
        server_name: String,
    },

    /// MCP server enable/disable.
    #[serde(rename = "mcp_toggle")]
    McpToggle {
        #[serde(rename = "serverName")]
        server_name: String,
        enabled: bool,
    },

    /// Stop task.
    #[serde(rename = "stop_task")]
    StopTask { task_id: String },

    /// Get MCP status.
    #[serde(rename = "get_mcp_status")]
    GetMcpStatus,

    /// Get context usage.
    #[serde(rename = "get_context_usage")]
    GetContextUsage,

    /// Get server info.
    #[serde(rename = "get_server_info")]
    GetServerInfo,
}

/// SDK control response. Received from CLI's stdout.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SdkControlResponse {
    #[serde(rename = "type")]
    pub type_name: String, // Always "control_response"
    pub response: ControlResponsePayload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "subtype")]
pub enum ControlResponsePayload {
    #[serde(rename = "success")]
    Success {
        request_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        response: Option<serde_json::Value>,
    },
    #[serde(rename = "error")]
    Error { request_id: String, error: String },
}
