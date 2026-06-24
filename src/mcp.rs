//! MCP (Model Context Protocol) types and utilities.
//!
//! This module provides MCP server configuration, in-process MCP tools,
//! and related types.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::types::{McpServerConfig, McpToolAnnotations, SdkMcpServerHandle};

/// Type alias for MCP tool handler functions.
pub type McpToolHandler<T> =
    Arc<dyn Fn(T) -> Pin<Box<dyn Future<Output = serde_json::Value> + Send>> + Send + Sync>;

/// MCP tool info.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolInfo {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<McpToolAnnotations>,
}

/// MCP server info (from initialize handshake).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInfo {
    pub name: String,
    pub version: String,
}

/// MCP server status config.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum McpServerStatusConfig {
    #[serde(rename = "stdio")]
    Stdio {
        command: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        args: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        env: Option<std::collections::HashMap<String, String>>,
    },
    #[serde(rename = "sse")]
    Sse {
        url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        headers: Option<std::collections::HashMap<String, String>>,
    },
    #[serde(rename = "http")]
    Http {
        url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        headers: Option<std::collections::HashMap<String, String>>,
    },
    #[serde(rename = "sdk")]
    Sdk { name: String },
    #[serde(rename = "claudeai-proxy")]
    ClaudeAiProxy { url: String, id: String },
}

/// MCP server status.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerStatus {
    pub name: String,
    pub status: crate::types::McpServerConnectionStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_info: Option<McpServerInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<McpServerStatusConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<McpToolInfo>>,
}

/// MCP status response.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatusResponse {
    pub mcp_servers: Vec<McpServerStatus>,
}

/// In-process MCP tool definition.
pub struct SdkMcpTool<T: serde::de::DeserializeOwned + 'static> {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
    pub handler: McpToolHandler<T>,
    pub annotations: Option<McpToolAnnotations>,
}

/// Create an in-process MCP server.
pub fn create_sdk_mcp_server<T: serde::de::DeserializeOwned + 'static>(
    name: impl Into<String>,
    _version: impl Into<String>,
    _tools: Vec<SdkMcpTool<T>>,
) -> McpServerConfig {
    let name = name.into();
    McpServerConfig::Sdk {
        name: name.clone(),
        instance: Some(SdkMcpServerHandle { _inner: () }),
    }
}
