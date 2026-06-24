//! # Claude Agent SDK (Rust)
//!
//! Programmatic access to Claude Code CLI's agentic capabilities.
//!
//! ## Quick Start
//!
//! ```rust,no_run
//! use claude_agent_sdk::{query, Message, ContentBlock};
//! use futures::StreamExt;
//!
//! # async fn example() {
//! let mut stream = query("What is 2+2?", None, None);
//!
//! while let Some(result) = stream.next().await {
//!     match result {
//!         Ok(Message::Assistant(msg)) => {
//!             for block in &msg.content {
//!                 if let ContentBlock::Text(text) = block {
//!                     println!("{}", text.text);
//!                 }
//!             }
//!         }
//!         Ok(Message::Result(r)) => {
//!             println!("Cost: ${:.4}", r.total_cost_usd.unwrap_or(0.0));
//!             break;
//!         }
//!         Err(e) => eprintln!("Error: {e}"),
//!         _ => {}
//!     }
//! }
//! # }
//! ```

// Module declarations
pub mod client;
pub mod control;
pub mod error;
pub mod hooks;
pub mod mcp;
pub mod message;
pub mod options;
pub mod permission;
pub mod query;
pub mod session;
pub mod types;

// Internal modules
#[doc(hidden)]
pub mod internal;

// Re-export main public API
pub use client::{ClaudeSDKClient, MessageStream, Prompt, ResponseStream};
pub use error::{ClaudeSdkError, ConfigError};
pub use message::{
    AssistantMessage, ContentBlock, Message, ResultMessage, StreamEvent, SystemMessage, TextBlock,
    ThinkingBlock, ToolResultBlock, ToolResultContent, ToolUseBlock, UserMessage,
    UserMessageContent,
};
pub use options::{ClaudeAgentOptions, ClaudeAgentOptionsBuilder, StderrCallback};
pub use query::{query, QueryStream};
pub use types::{
    AgentDefinition, AssistantMessageError, CompactTrigger, DeferredToolUse, EffortLevel,
    EffortOrLevel, HookEvent, McpServerConfig, McpServerConnectionStatus, McpToolAnnotations,
    PermissionBehavior, PermissionDecision, PermissionMode, PermissionRuleValue, PermissionUpdate,
    PermissionUpdateDestination, PermissionUpdateType, RateLimitStatus, RateLimitType,
    SandboxSettings, SdkBeta, SdkPluginConfig, ServerToolName, SessionStoreFlushMode,
    SettingSource, TaskBudget, TaskNotificationStatus, TaskUpdatedStatus, TaskUsage,
    ThinkingConfig, ThinkingDisplay, TERMINAL_TASK_STATUSES,
};

// Re-export hooks and permission types
pub use hooks::{
    AsyncHookOutput, BaseHookInput, HookCallback, HookContext, HookInput, HookJsonOutput,
    HookMatcher, HookSpecificOutput, NotificationInput, PermissionRequestInput,
    PostToolUseFailureInput, PostToolUseInput, PreCompactInput, PreToolUseInput, StopInput,
    SubagentStartInput, SubagentStopInput, SyncHookOutput, UserPromptSubmitInput,
};
pub use permission::{CanUseTool, PermissionResult, ToolPermissionContext};

// Re-export MCP types
pub use mcp::{
    create_sdk_mcp_server, McpServerInfo, McpServerStatus, McpStatusResponse, McpToolHandler,
    McpToolInfo, SdkMcpTool,
};

// Re-export session types
pub use session::{
    ContextUsageCategory, ContextUsageResponse, ForkSessionResult, SdkSessionInfo, SessionError,
    SessionKey, SessionListSubkeysKey, SessionMessage, SessionStoreEntry, SessionStoreListEntry,
    SessionSummaryEntry,
};

#[cfg(feature = "session")]
pub use session::{InMemorySessionStore, SessionStore, StoreError};

// Re-export Transport trait for custom implementations
pub use internal::transport::Transport;
