# Claude Agent SDK (Rust) — 技术规范

> 基于 `specs/001-claude-agent-sdk-prd.md` PRD 文档和 `claude-agent-sdk-python` v0.2.103
>
> 本文档仅包含 Rust trait 定义、类型声明和使用示例，**不含具体实现代码**。

---

## 1. 概述

### 1.1 定位

本文档是 Claude Agent SDK Rust 实现的技术规范，定义了：

- **架构层次**与模块划分
- **类型系统**：所有公共类型的 Rust 映射
- **公共 API**：用 trait 和函数签名描述
- **内部组件**：职责和协作关系
- **错误处理**和**测试策略**

### 1.2 环境要求

| 项目 | 要求 |
|------|------|
| MSRV | Rust 1.80+（支持 `async fn` in trait，无需 `async-trait` crate） |
| 异步运行时 | tokio 1.x（多线程） |

### 1.3 核心依赖

| Crate | 用途 |
|-------|------|
| `tokio` | 异步运行时、子进程管理、I/O |
| `serde` + `serde_json` | JSON 序列化/反序列化（与 CLI 通信） |
| `futures` | `Stream` trait、异步工具 |
| `thiserror` | 错误类型派生 |
| `uuid` | 会话 UUID 生成与解析 |
| `tracing` | 结构化日志 |
| `async-trait` | 异步 trait 方法（如需要兼容旧 MSRV） |
| `tokio-util` | `Codec` 支持（JSONL 行解码） |

### 1.4 约定

- 所有公共类型实现 `Debug`, `Clone`, `Send`, `Sync`
- 所有 serde 边界使用 `#[serde(rename_all = "camelCase")]` 或显式 `#[serde(rename = "...")]`
- 异步回调使用 `Arc<dyn Fn(...) -> Pin<Box<dyn Future<Output = ...> + Send>> + Send + Sync>`（支持 Clone）
- Builder 模式用于配置项众多的类型

---

## 2. 架构设计

### 2.1 模块布局

```
claude-agent-sdk/
├── src/
│   ├── lib.rs                  # Crate 入口，re-export 公共 API
│   ├── query.rs                # 一次性查询函数
│   ├── client.rs               # 双向交互客户端
│   ├── types.rs                # 公共类型定义
│   ├── error.rs                # 错误类型
│   ├── permission.rs           # 权限相关类型和回调
│   ├── hooks.rs                # 钩子类型和回调
│   ├── mcp.rs                  # MCP 相关类型
│   ├── message.rs              # 消息和内容块类型
│   ├── control.rs              # SDK 控制协议类型（内部通信）
│   ├── session/
│   │   ├── mod.rs              # 会话管理公共 API
│   │   ├── store.rs            # SessionStore trait
│   │   ├── info.rs             # 会话信息查询类型
│   │   ├── mutations.rs        # 会话变更（重命名、标签、删除、分叉）
│   │   ├── import.rs           # 会话导入
│   │   └── summary.rs          # 会话摘要推导
│   └── internal/
│       ├── mod.rs              # 内部模块（通过 #[doc(hidden)] + pub(crate) 控制可见性）
│       ├── query_engine.rs     # 控制协议引擎
│       ├── message_parser.rs   # 消息解析器
│       ├── mirror.rs           # Transcript 镜像批量写入器
│       ├── session_resume.rs   # 会话恢复物化
│       └── transport/
│           ├── mod.rs          # Transport trait
│           └── subprocess.rs   # CLI 子进程 Transport
```

### 2.2 层次图

```
┌──────────────────────────────────────────────────────────┐
│                      应用程序                              │
├──────────────────────────────────────────────────────────┤
│  公共 API 层                                              │
│  ┌──────────┐  ┌────────────────┐  ┌──────────────────┐ │
│  │ query()  │  │ ClaudeSDKClient│  │ Session 管理 API  │ │
│  └────┬─────┘  └───────┬────────┘  └───────┬──────────┘ │
│       │                │                    │             │
├───────┼────────────────┼────────────────────┼─────────────┤
│  内部引擎层                                               │
│  ┌────┴────────────────┴────────────────────┴──────────┐ │
│  │              QueryEngine (控制协议引擎)                │ │
│  │  · 消息路由 · Hook 分发 · 权限回调 · MCP 桥接         │ │
│  └─────────────────────┬───────────────────────────────┘ │
├────────────────────────┼─────────────────────────────────┤
│  传输层                                                  │
│  ┌─────────────────────┴───────────────────────────────┐ │
│  │              Transport trait                         │ │
│  │  ┌────────────────────────────────────────────────┐ │ │
│  │  │  SubprocessCLITransport (默认实现)               │ │ │
│  │  │  · CLI 发现 · 进程管理 · JSONL I/O              │ │ │
│  │  └────────────────────────────────────────────────┘ │ │
│  └─────────────────────────────────────────────────────┘ │
├──────────────────────────────────────────────────────────┤
│               Claude Code CLI 子进程                       │
└──────────────────────────────────────────────────────────┘
```

### 2.3 关键设计决策

| # | 决策 | 理由 |
|---|------|------|
| 1 | **仅支持 tokio** | Rust 生态中无 anyio 等价的运行时无关层；tokio 的子进程管理和 I/O 生态最成熟 |
| 2 | **回调用 `Arc<dyn Fn>`** | Rust 的 async closure 尚未稳定，`Arc<dyn Fn() -> Pin<Box<dyn Future>>>` 支持 Clone，适合需要复用的回调场景 |
| 3 | **Serde tagged enum** | 用 `#[serde(tag = "type")]` 或 `#[serde(tag = "subtype")]` 表示 CLI 的 JSON 判别联合 |
| 4 | **Builder 模式** | `ClaudeAgentOptions` 有 35+ 个配置项，Builder 提供编译时字段验证和良好的 IDE 补全 |
| 5 | **`futures::Stream`** | 而非自定义 `AsyncIterator`，与 Rust 生态一致，支持 `StreamExt` 组合子 |
| 6 | **`Option<T>`** | 映射 Python 的 `NotRequired[T]`，语义一致 |
| 7 | **Trait 默认返回 `Err(NotImplemented)`** | `SessionStore` 的可选方法提供默认实现，避免调用方需要运行时 duck-typing |
| 8 | **`tokio::select!` + `CancellationToken`** | 替代 Python anyio 的 cancel scope，用于优雅关闭和中断 |

---

## 3. 类型系统设计

> 以下类型均派生 `Debug`, `Clone`, `Serialize`, `Deserialize`（消息类型额外实现 ` PartialEq`）。
> 为简洁起见，derive 宏不再逐个标注。

### 3.1 枚举类型

从 Python `Literal` 类型映射而来的枚举：

```rust
/// 权限模式。控制 Claude 对工具的访问策略。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionMode {
    /// 标准行为，危险操作需确认
    Default,
    /// 自动接受文件编辑
    AcceptEdits,
    /// 仅规划模式，不执行工具
    Plan,
    /// 绕过所有权限检查
    BypassPermissions,
    /// 未预批准的操作直接拒绝
    DontAsk,
    /// 模型分类器自动决策
    Auto,
}

/// 推理努力级别。影响思考深度和响应速度。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffortLevel {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

/// 推理努力级别，支持枚举值或整数。
/// Python SDK 的 `EffortLevel | int` 映射。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EffortOrLevel {
    Level(EffortLevel),
    Integer(u32),
}

/// 设置来源。控制从哪些位置加载配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingSource {
    /// 全局用户设置 (~/.claude/settings.json)
    User,
    /// 项目设置 (.claude/settings.json)
    Project,
    /// 本地设置 (.claude/settings.local.json)
    Local,
}

/// Beta 功能标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SdkBeta {
    #[serde(rename = "context-1m-2025-08-07")]
    Context1m,
}

/// 权限更新目标位置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionUpdateDestination {
    UserSettings,
    ProjectSettings,
    LocalSettings,
    Session,
}

/// 权限行为。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionBehavior {
    Allow,
    Deny,
    Ask,
}

/// 钩子事件类型。标识 10 种生命周期事件。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum HookEvent {
    PreToolUse,
    PostToolUse,
    PostToolUseFailure,
    UserPromptSubmit,
    Stop,
    SubagentStop,
    PreCompact,
    Notification,
    SubagentStart,
    PermissionRequest,
}

/// MCP 服务器连接状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpServerConnectionStatus {
    Connected,
    Failed,
    NeedsAuth,
    Pending,
    Disabled,
}

/// 服务端工具名称。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerToolName {
    Advisor,
    WebSearch,
    WebFetch,
    CodeExecution,
    BashCodeExecution,
    TextEditorCodeExecution,
    ToolSearchToolRegex,
    ToolSearchToolBm25,
}

/// 助手消息错误分类。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantMessageError {
    AuthenticationFailed,
    BillingError,
    RateLimit,
    InvalidRequest,
    ServerError,
    Unknown,
}

/// 任务通知状态。序列化为小写，与 `TERMINAL_TASK_STATUSES` 常量一致。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskNotificationStatus {
    Completed,
    Failed,
    Stopped,
}

/// 任务更新状态。`TaskUpdatedMessage` 中使用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskUpdatedStatus {
    Pending,
    Running,
    Paused,
    Completed,
    Failed,
    Killed,
}

/// 终态任务状态集合。可用于判断后台任务是否已结束。
pub const TERMINAL_TASK_STATUSES: &[&str] = &["completed", "failed", "stopped", "killed"];

/// 速率限制状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateLimitStatus {
    Allowed,
    AllowedWarning,
    Rejected,
}

/// 速率限制类型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateLimitType {
    FiveHour,
    SevenDay,
    SevenDayOpus,
    SevenDaySonnet,
    Overage,
}

/// 会话存储刷新模式。序列化为小写，与 Python `Literal["batched", "eager"]` 一致。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStoreFlushMode {
    Batched,
    Eager,
}

/// 钩子权限决策。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionDecision {
    Allow,
    Deny,
    Ask,
    Defer,
}

/// 思考推理显示方式。序列化为小写，与 Python `Literal["summarized", "omitted"]` 一致。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingDisplay {
    Summarized,
    Omitted,
}

/// 权限更新操作类型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionUpdateType {
    AddRules,
    ReplaceRules,
    RemoveRules,
    SetMode,
    AddDirectories,
    RemoveDirectories,
}

/// 思考配置类型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ThinkingConfig {
    /// Claude 自主决定思考深度（Opus 4.6+ 默认）
    Adaptive {
        #[serde(skip_serializing_if = "Option::is_none")]
        display: Option<ThinkingDisplay>,
    },
    /// 固定思考 token 预算
    Enabled {
        budget_tokens: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        display: Option<ThinkingDisplay>,
    },
    /// 禁用扩展思考
    Disabled,
}
```

### 3.2 消息类型

消息系统是 SDK 的核心数据模型，所有 CLI 通信都被解析为 `Message` 枚举：

```rust
/// 顶层消息类型。CLI 输出的每一行 JSON 被解析为此枚举的一个变体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Message {
    /// 用户发送的消息
    #[serde(rename = "user")]
    User(UserMessage),
    /// Claude 的回复
    #[serde(rename = "assistant")]
    Assistant(AssistantMessage),
    /// 系统通知（任务进度、错误报告等）
    #[serde(rename = "system")]
    System(SystemMessage),
    /// 响应结果，标识一轮对话的结束
    #[serde(rename = "result")]
    Result(ResultMessage),
    /// 流式部分消息更新（需启用 include_partial_messages）
    #[serde(rename = "stream_event")]
    StreamEvent(StreamEvent),
    /// 速率限制状态变化
    #[serde(rename = "rate_limit_event")]
    RateLimitEvent(RateLimitEvent),
}

/// 内容块。助手消息中承载不同类型的内容。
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

/// 系统消息。按 subtype 进一步区分为不同的子类型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMessage {
    pub subtype: String,
    pub data: serde_json::Value,
}
```

**系统消息子类型** — Python 使用继承，Rust 使用扁平结构体 + 匹配 `subtype`：

```rust
/// 任务启动通知
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskStartedMessage {
    pub subtype: String,        // "task_started"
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

/// 任务进度通知
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgressMessage {
    pub subtype: String,        // "task_progress"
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

/// 任务完成/失败/停止通知
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskNotificationMessage {
    pub subtype: String,        // "task_notification"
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

/// 任务更新通知。后台任务状态变更时发送。
/// 注意：后台任务可能仅通过此消息完成，而不发送 `TaskNotificationMessage`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUpdatedMessage {
    pub subtype: String,        // "task_updated"
    pub data: serde_json::Value,
    pub task_id: String,
    pub patch: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<TaskUpdatedStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
}

/// 外部存储镜像写入失败通知
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorErrorMessage {
    pub subtype: String,        // "mirror_error"
    pub data: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<SessionKey>,
    #[serde(default)]
    pub error: String,
}

/// 钩子事件通知（需启用 include_hook_events）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookEventMessage {
    pub subtype: String,        // "hook_started" | "hook_response"
    pub data: serde_json::Value,
    #[serde(default)]
    pub hook_event_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
}
```

### 3.3 内容块结构体

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextBlock {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThinkingBlock {
    pub thinking: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUseBlock {
    pub id: String,
    pub name: String,
    pub input: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResultBlock {
    pub tool_use_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<ToolResultContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
}

/// 工具结果内容，可以是纯文本或结构化列表。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolResultContent {
    Text(String),
    List(Vec<serde_json::Value>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerToolUseBlock {
    pub id: String,
    pub name: ServerToolName,
    pub input: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerToolResultBlock {
    pub tool_use_id: String,
    pub content: serde_json::Value,
}
```

### 3.4 消息结构体

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserMessage {
    pub content: UserMessageContent,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_result: Option<serde_json::Value>,
}

/// 用户消息内容：纯文本或内容块列表。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UserMessageContent {
    Text(String),
    Blocks(Vec<ContentBlock>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantMessage {
    pub content: Vec<ContentBlock>,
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
    #[serde(skip_serializing_if = "Option::is_none")]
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

/// PreToolUse 钩子返回 "defer" 时携带的延迟工具调用。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeferredToolUse {
    pub id: String,
    pub name: String,
    pub input: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamEvent {
    pub uuid: String,
    pub session_id: String,
    pub event: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
}

/// 任务资源使用统计。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUsage {
    pub total_tokens: u64,
    pub tool_uses: u32,
    pub duration_ms: u64,
}
```

### 3.5 速率限制类型

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitInfo {
    pub status: RateLimitStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_limit_type: Option<RateLimitType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utilization: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overage_status: Option<RateLimitStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overage_resets_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overage_disabled_reason: Option<String>,
    #[serde(default)]
    pub raw: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitEvent {
    pub rate_limit_info: RateLimitInfo,
    pub uuid: String,
    pub session_id: String,
}
```

### 3.6 钩子类型

钩子系统定义了 10 种生命周期事件的输入输出结构：

```rust
/// 所有钩子输入的公共字段。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaseHookInput {
    pub session_id: String,
    pub transcript_path: String,
    pub cwd: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
}

/// 钩子输入类型。按 hook_event_name 判别。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "hook_event_name")]
pub enum HookInput {
    #[serde(rename = "PreToolUse")]
    PreToolUse(PreToolUseInput),
    #[serde(rename = "PostToolUse")]
    PostToolUse(PostToolUseInput),
    #[serde(rename = "PostToolUseFailure")]
    PostToolUseFailure(PostToolUseFailureInput),
    #[serde(rename = "UserPromptSubmit")]
    UserPromptSubmit(UserPromptSubmitInput),
    #[serde(rename = "Stop")]
    Stop(StopInput),
    #[serde(rename = "SubagentStop")]
    SubagentStop(SubagentStopInput),
    #[serde(rename = "PreCompact")]
    PreCompact(PreCompactInput),
    #[serde(rename = "Notification")]
    Notification(NotificationInput),
    #[serde(rename = "SubagentStart")]
    SubagentStart(SubagentStartInput),
    #[serde(rename = "PermissionRequest")]
    PermissionRequest(PermissionRequestInput),
}

/// 子代理上下文（可选字段，工具生命周期钩子中存在）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentContext {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreToolUseInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    #[serde(flatten)]
    pub subagent: SubagentContext,
    pub tool_name: String,
    pub tool_input: serde_json::Value,
    pub tool_use_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostToolUseInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    #[serde(flatten)]
    pub subagent: SubagentContext,
    pub tool_name: String,
    pub tool_input: serde_json::Value,
    pub tool_response: serde_json::Value,
    pub tool_use_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostToolUseFailureInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    #[serde(flatten)]
    pub subagent: SubagentContext,
    pub tool_name: String,
    pub tool_input: serde_json::Value,
    pub tool_use_id: String,
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_interrupt: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPromptSubmitInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    pub stop_hook_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentStopInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    pub stop_hook_active: bool,
    pub agent_id: String,
    pub agent_transcript_path: String,
    pub agent_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreCompactInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    pub trigger: CompactTrigger,
    pub custom_instructions: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompactTrigger {
    #[serde(rename = "manual")]
    Manual,
    #[serde(rename = "auto")]
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub notification_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentStartInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    pub agent_id: String,
    pub agent_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRequestInput {
    #[serde(flatten)]
    pub base: BaseHookInput,
    #[serde(flatten)]
    pub subagent: SubagentContext,
    pub tool_name: String,
    pub tool_input: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_suggestions: Option<Vec<serde_json::Value>>,
}
```

**钩子输出类型**：

```rust
/// 钩子返回的 JSON 输出。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HookJsonOutput {
    /// 异步延迟执行
    Async(AsyncHookOutput),
    /// 同步执行结果
    Sync(SyncHookOutput),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsyncHookOutput {
    /// 必须为 true，表示异步延迟
    pub r#async: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub async_timeout: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncHookOutput {
    /// 是否继续执行（默认 true）。
    /// 注意：Rust 的 `r#` 前缀用于转义关键字，serde 序列化时自动去除，
    /// 因此 `r#continue` 会序列化为 `"continue"`，不受 `rename_all` 影响。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#continue: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppress_output: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// 决策：设为 "block" 阻止执行
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// 事件特定的输出
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hook_specific_output: Option<HookSpecificOutput>,
}

/// 钩子事件特定输出。按 hookEventName 判别。
/// 注意：tag 和字段在线格式中均为 camelCase（permissionDecision、additionalContext 等），
/// 与 Python SDK 的 Hook 输出 TypedDict 一致。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "hookEventName", rename_all = "camelCase")]
pub enum HookSpecificOutput {
    #[serde(rename = "PreToolUse")]
    PreToolUse {
        #[serde(skip_serializing_if = "Option::is_none")]
        permission_decision: Option<PermissionDecision>,
        #[serde(skip_serializing_if = "Option::is_none")]
        permission_decision_reason: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        updated_input: Option<serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
    },
    #[serde(rename = "PostToolUse")]
    PostToolUse {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        updated_tool_output: Option<serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        updated_mcp_tool_output: Option<serde_json::Value>,
    },
    #[serde(rename = "PostToolUseFailure")]
    PostToolUseFailure {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
    },
    #[serde(rename = "UserPromptSubmit")]
    UserPromptSubmit {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
    },
    #[serde(rename = "Stop")]
    Stop {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
    },
    #[serde(rename = "SubagentStop")]
    SubagentStop {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
    },
    #[serde(rename = "PreCompact")]
    PreCompact {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        custom_instructions: Option<String>,
    },
    #[serde(rename = "SessionStart")]
    SessionStart {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
    },
    #[serde(rename = "Notification")]
    Notification {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
    },
    #[serde(rename = "SubagentStart")]
    SubagentStart {
        #[serde(skip_serializing_if = "Option::is_none")]
        additional_context: Option<String>,
    },
    #[serde(rename = "PermissionRequest")]
    PermissionRequest {
        decision: serde_json::Value,
    },
}

/// 钩子回调函数签名。
///
/// # 参数
/// - `input`: 按事件类型判别的钩子输入
/// - `tool_use_id`: 可选的工具调用 ID
/// - `context`: 钩子上下文（保留用于中断信号）
///
/// # 返回
/// 钩子执行结果，控制后续行为（允许/拒绝/延迟等）。
///
/// 使用 `Arc<dyn Fn>` 而非 `Box<dyn Fn>`，因为 `HookMatcher` 需要实现 `Clone`，
/// 而 `Box<dyn Fn>` 不满足 `Clone` 约束。
pub type HookCallback = Arc<
    dyn Fn(
            HookInput,
            Option<String>,
            HookContext,
        ) -> Pin<Box<dyn Future<Output = HookJsonOutput> + Send>>
        + Send
        + Sync,
>;

/// 钩子上下文。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookContext {
    /// 保留用于中断信号，当前始终为 None
    pub signal: Option<serde_json::Value>,
}

/// 钩子匹配器。按工具名模式选择性触发。
#[derive(Debug, Clone)]
pub struct HookMatcher {
    /// 工具名匹配模式，如 "Bash"、"Write|MultiEdit|Edit"
    /// None 表示匹配所有工具
    pub matcher: Option<String>,
    /// 匹配时触发的回调列表
    pub hooks: Vec<HookCallback>,
    /// 超时时间（秒），None 使用默认值
    pub timeout: Option<f64>,
}
```

### 3.7 权限类型

```rust
/// 工具权限回调的上下文信息。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolPermissionContext {
    /// 保留用于中断信号
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal: Option<serde_json::Value>,
    /// CLI 提供的权限建议
    #[serde(default)]
    pub suggestions: Vec<PermissionUpdate>,
    /// 本次工具调用的唯一 ID
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    /// 子代理 ID（在子代理上下文中存在）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// 触发权限请求的文件路径
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_path: Option<String>,
    /// 权限请求原因
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision_reason: Option<String>,
    /// 完整的权限提示文本
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// 简短的工具操作名称
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// 人类可读的副标题
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// 权限决策结果。
/// 注意：变体内部字段在线格式中为 camelCase（updatedInput、updatedPermissions），
/// 与 Python SDK 一致。变体 tag（allow/deny）已显式 rename，不受 rename_all 影响。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "behavior", rename_all = "camelCase")]
pub enum PermissionResult {
    #[serde(rename = "allow")]
    Allow {
        /// 可选：修改后的工具输入
        #[serde(skip_serializing_if = "Option::is_none")]
        updated_input: Option<serde_json::Value>,
        /// 可选：动态权限更新
        #[serde(skip_serializing_if = "Option::is_none")]
        updated_permissions: Option<Vec<PermissionUpdate>>,
    },
    #[serde(rename = "deny")]
    Deny {
        /// 拒绝原因
        #[serde(default)]
        message: String,
        /// 是否中断当前执行
        #[serde(default)]
        interrupt: bool,
    },
}

/// 权限规则值。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRuleValue {
    pub tool_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_content: Option<String>,
}

/// 权限更新操作。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionUpdate {
    #[serde(rename = "type")]
    pub update_type: PermissionUpdateType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<PermissionRuleValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behavior: Option<PermissionBehavior>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<PermissionMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directories: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<PermissionUpdateDestination>,
}

/// 工具权限回调签名。
///
/// # 参数
/// - `tool_name`: 请求执行的工具名称
/// - `input`: 工具输入参数
/// - `context`: 权限上下文信息
///
/// # 返回
/// 允许（可修改输入）或拒绝（附带原因）。
pub type CanUseTool = Arc<
    dyn Fn(
            String,
            serde_json::Value,
            ToolPermissionContext,
        ) -> Pin<Box<dyn Future<Output = PermissionResult> + Send>>
        + Send
        + Sync,
>;
```

### 3.8 MCP 类型

```rust
/// MCP 服务器配置。支持 4 种传输类型。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum McpServerConfig {
    /// 本地子进程传输（命令行启动）
    #[serde(rename = "stdio")]
    Stdio {
        command: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        args: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        env: Option<std::collections::HashMap<String, String>>,
    },
    /// Server-Sent Events 传输
    #[serde(rename = "sse")]
    Sse {
        url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        headers: Option<std::collections::HashMap<String, String>>,
    },
    /// HTTP 传输
    #[serde(rename = "http")]
    Http {
        url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        headers: Option<std::collections::HashMap<String, String>>,
    },
    /// 进程内 SDK 服务器
    #[serde(rename = "sdk")]
    Sdk {
        name: String,
        // instance 字段不参与序列化，运行时使用
        #[serde(skip)]
        instance: Option<SdkMcpServerHandle>,
    },
}

/// MCP 工具注解。辅助权限决策。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolAnnotations {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destructive: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_world: Option<bool>,
}

/// MCP 工具信息。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolInfo {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<McpToolAnnotations>,
}

/// MCP 服务器信息（来自 initialize 握手）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInfo {
    pub name: String,
    pub version: String,
}

/// MCP 服务器状态（get_mcp_status 返回）。CLI 线格式使用 camelCase。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerStatus {
    pub name: String,
    pub status: McpServerConnectionStatus,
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

/// MCP 状态查询响应。CLI 线格式使用 camelCase。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatusResponse {
    pub mcp_servers: Vec<McpServerStatus>,
}

/// 进程内 SDK MCP 服务器句柄。
///
/// 用于在进程内注册 MCP 工具，不需要启动外部进程。
/// 具体实现封装内部细节。
pub struct SdkMcpServerHandle { /* 内部实现细节 */ }

/// 进程内 MCP 工具定义。
/// 注意：此类型不实现 Serialize/Deserialize，因为包含函数句柄。
pub struct SdkMcpTool<T: serde::de::DeserializeOwned + 'static> {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
    pub handler: Arc<dyn Fn(T) -> Pin<Box<dyn Future<Output = serde_json::Value> + Send>> + Send + Sync>,
    pub annotations: Option<McpToolAnnotations>,
}

/// 创建进程内 MCP 服务器。
///
/// 将多个 `SdkMcpTool` 组装为一个 MCP 服务器，可在 `ClaudeAgentOptions.mcp_servers` 中使用。
///
/// # 参数
/// - `name`: 服务器名称，工具的完整名称为 `mcp__{name}__{tool_name}`
/// - `version`: 服务器版本，默认 "1.0.0"
/// - `tools`: 工具列表
///
/// # 示例
/// ```rust,no_run
/// use claude_agent_sdk::*;
///
/// let calc_server = create_sdk_mcp_server(
///     "calc",
///     "1.0.0",
///     vec![
///         // SdkMcpTool { ... }
///     ],
/// );
///
/// let options = ClaudeAgentOptions::builder()
///     .mcp_servers(serde_json::json!({ "calc": calc_server }))
///     .allowed_tools(vec!["mcp__calc__add".into()])
///     .build()
///     .unwrap();
/// ```
pub fn create_sdk_mcp_server<T: serde::de::DeserializeOwned + 'static>(
    name: impl Into<String>,
    version: impl Into<String>,
    tools: Vec<SdkMcpTool<T>>,
) -> McpServerConfig {
    // 返回 McpServerConfig::Sdk { name, instance: ... }
    // ...
}
```

### 3.9 会话类型

```rust
/// 会话键。标识会话记录或子代理记录在外部存储中的位置。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionKey {
    /// 调用者定义的作用域（默认为规范化的 cwd 路径）
    pub project_key: String,
    /// 会话 ID
    pub session_id: String,
    /// 子路径，主记录省略，子代理记录为 "subagents/agent-{id}"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subpath: Option<String>,
}

/// 会话存储条目。一条 JSONL 记录的不透明透传。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStoreEntry {
    #[serde(rename = "type")]
    pub entry_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    /// 其他字段透传
    #[serde(flatten)]
    pub extra: serde_json::Value,
}

/// 会话列表条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStoreListEntry {
    pub session_id: String,
    /// Unix 纪元毫秒时间戳
    pub mtime: i64,
}

/// 会话摘要条目。由 fold_session_summary 增量维护。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummaryEntry {
    pub session_id: String,
    pub mtime: i64,
    /// 不透明的 SDK 内部摘要状态
    pub data: serde_json::Value,
}

/// 子键列表查询键。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListSubkeysKey {
    pub project_key: String,
    pub session_id: String,
}

/// 会话元数据。由 list_sessions 返回。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SdkSessionInfo {
    pub session_id: String,
    /// 显示标题（自定义标题、AI 生成摘要或首条提示）
    pub summary: String,
    /// 最后修改时间（毫秒）
    pub last_modified: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
}

/// 会话中的历史消息。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMessage {
    /// "user" 或 "assistant"
    #[serde(rename = "type")]
    pub msg_type: String,
    pub uuid: String,
    pub session_id: String,
    /// 原始 Anthropic API 消息
    pub message: serde_json::Value,
    /// 父工具调用 ID（顶层消息为 None，工具侧链消息已过滤）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
}

/// 上下文使用情况分类。CLI 线格式使用 camelCase。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsageCategory {
    pub name: String,
    pub tokens: u64,
    pub color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_deferred: Option<bool>,
}

/// 上下文使用情况响应。CLI 线格式使用 camelCase。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsageResponse {
    pub categories: Vec<ContextUsageCategory>,
    pub total_tokens: u64,
    pub max_tokens: u64,
    pub raw_max_tokens: u64,
    pub percentage: f64,
    pub model: String,
    pub is_auto_compact_enabled: bool,
    pub memory_files: Vec<serde_json::Value>,
    pub mcp_tools: Vec<serde_json::Value>,
    pub agents: Vec<serde_json::Value>,
    pub grid_rows: Vec<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_compact_threshold: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deferred_builtin_tools: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_tools: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_prompt_sections: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slash_commands: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skills: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_breakdown: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_usage: Option<serde_json::Value>,
}
```

### 3.10 代理和配置类型

```rust
/// 代理定义。让 Claude 将特定任务委托给专门的子代理。
/// 注意：CLI 线格式使用 camelCase，与 Rust snake_case 不同。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDefinition {
    /// 代理功能描述，让 Claude 理解代理的用途
    pub description: String,
    /// 代理的系统提示词
    pub prompt: String,
    /// 可用工具列表
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    /// 禁止的工具列表
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disallowed_tools: Option<Vec<String>>,
    /// 模型选择（别名或完整 ID）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 技能列表
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
    /// 记忆配置范围
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<SettingSource>,
    /// MCP 服务器配置
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_servers: Option<Vec<serde_json::Value>>,
    /// 初始提示词
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_prompt: Option<String>,
    /// 最大轮次
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<u32>,
    /// 是否后台运行
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<bool>,
    /// 推理努力级别（枚举值或整数）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<EffortOrLevel>,
    /// 权限模式
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,
}

/// 任务预算配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskBudget {
    /// Token 总预算
    pub total: u64,
}

/// 系统提示词配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum SystemPromptConfig {
    /// 使用预设系统提示词
    #[serde(rename = "preset")]
    Preset {
        preset: String,  // "claude_code"
        #[serde(skip_serializing_if = "Option::is_none")]
        append: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        exclude_dynamic_sections: Option<bool>,
    },
    /// 从文件加载
    #[serde(rename = "file")]
    File { path: String },
}

/// 工具集配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ToolsConfig {
    /// 使用预设工具集
    #[serde(rename = "preset")]
    Preset { preset: String },  // "claude_code"
}

/// 系统提示词输入。`system_prompt()` 方法的参数类型。
pub enum SystemPromptInput {
    /// 纯文本提示词
    Text(String),
    /// 完整配置（预设、文件等）
    Config(SystemPromptConfig),
}

impl From<String> for SystemPromptInput { fn from(s: String) -> Self { Self::Text(s) } }
impl From<&str> for SystemPromptInput { fn from(s: &str) -> Self { Self::Text(s.to_string()) } }
impl From<SystemPromptConfig> for SystemPromptInput { fn from(c: SystemPromptConfig) -> Self { Self::Config(c) } }

/// 工具配置输入。`tools()` 方法的参数类型。
pub enum ToolsInput {
    /// 预设名称，如 "claude_code"
    Preset(String),
    /// 工具名列表
    List(Vec<String>),
    /// 完整配置
    Config(ToolsConfig),
}

impl From<String> for ToolsInput { fn from(s: String) -> Self { Self::Preset(s) } }
impl From<Vec<String>> for ToolsInput { fn from(v: Vec<String>) -> Self { Self::List(v) } }
impl From<ToolsConfig> for ToolsInput { fn from(c: ToolsConfig) -> Self { Self::Config(c) } }

/// MCP 服务器配置输入。`mcp_servers()` 方法的参数类型。
pub enum McpServersInput {
    /// 键值对映射（服务器名 → 配置）
    Map(std::collections::HashMap<String, McpServerConfig>),
    /// JSON 值（透传给 CLI）
    Json(serde_json::Value),
}

impl From<std::collections::HashMap<String, McpServerConfig>> for McpServersInput {
    fn from(m: std::collections::HashMap<String, McpServerConfig>) -> Self { Self::Map(m) }
}
impl From<serde_json::Value> for McpServersInput {
    fn from(v: serde_json::Value) -> Self { Self::Json(v) }
}

/// 技能配置输入。`skills()` 方法的参数类型。
pub enum SkillsInput {
    /// 技能名列表
    List(Vec<String>),
    /// JSON 值
    Json(serde_json::Value),
}

impl From<Vec<String>> for SkillsInput { fn from(v: Vec<String>) -> Self { Self::List(v) } }
impl From<serde_json::Value> for SkillsInput { fn from(v: serde_json::Value) -> Self { Self::Json(v) } }

/// 沙箱网络配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxNetworkConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_domains: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub denied_domains: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_managed_domains_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_unix_sockets: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_all_unix_sockets: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_local_binding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_mach_lookup: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_proxy_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub socks_proxy_port: Option<u16>,
}

/// 沙箱忽略违规配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SandboxIgnoreViolations {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<Vec<String>>,
}

/// 沙箱设置。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_allow_bash_if_sandboxed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_commands: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_unsandboxed_commands: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<SandboxNetworkConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_violations: Option<SandboxIgnoreViolations>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_weaker_nested_sandbox: Option<bool>,
}

/// SDK 插件配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SdkPluginConfig {
    #[serde(rename = "type")]
    pub plugin_type: String, // "local"
    pub path: String,
}

/// MCP 服务器状态配置（包含 claudeai-proxy 输出类型）。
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
```

### 3.11 控制协议类型

SDK 与 CLI 之间的内部 JSON 控制协议类型：

```rust
/// SDK 控制请求。通过 stdin 发送给 CLI。
/// 注意：控制协议的 `request_id` 等字段在线格式中为 snake_case（与 Python SDK 一致），
/// 因此**不使用** `rename_all = "camelCase"`，仅 `type` 字段需显式 rename。
/// 不使用 #[serde(tag = "type")]，因为 type 字段是固定值 "control_request"，
/// 通过手动序列化或自定义 Serialize 实现来处理。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SdkControlRequest {
    #[serde(rename = "type")]
    pub type_name: String, // 始终为 "control_request"
    pub request_id: String,
    pub request: ControlRequestPayload,
}

/// 控制请求负载。按 subtype 判别。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "subtype")]
pub enum ControlRequestPayload {
    /// 中断当前执行
    #[serde(rename = "interrupt")]
    Interrupt,
    /// 工具权限查询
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
    /// 初始化握手
    #[serde(rename = "initialize")]
    Initialize {
        #[serde(skip_serializing_if = "Option::is_none")]
        hooks: Option<serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        agents: Option<serde_json::Value>,
    },
    /// 切换权限模式
    #[serde(rename = "set_permission_mode")]
    SetPermissionMode { mode: PermissionMode },
    /// 切换模型
    #[serde(rename = "set_model")]
    SetModel { model: Option<String> },
    /// 钩子回调
    #[serde(rename = "hook_callback")]
    HookCallback {
        callback_id: String,
        input: serde_json::Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        tool_use_id: Option<String>,
    },
    /// MCP 消息转发
    #[serde(rename = "mcp_message")]
    McpMessage {
        server_name: String,
        message: serde_json::Value,
    },
    /// 文件回滚
    #[serde(rename = "rewind_files")]
    RewindFiles { user_message_id: String },
    /// MCP 服务器重连
    #[serde(rename = "mcp_reconnect")]
    McpReconnect {
        #[serde(rename = "serverName")]
        server_name: String,
    },
    /// MCP 服务器启用/禁用
    #[serde(rename = "mcp_toggle")]
    McpToggle {
        #[serde(rename = "serverName")]
        server_name: String,
        enabled: bool,
    },
    /// 停止任务
    #[serde(rename = "stop_task")]
    StopTask { task_id: String },
}

/// SDK 控制响应。从 CLI 的 stdout 接收。
/// 通过 `type` 字段（固定为 "control_response"）与普通消息区分。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SdkControlResponse {
    #[serde(rename = "type")]
    pub type_name: String, // 始终为 "control_response"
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
```

---

## 4. 公共 API 设计

### 4.1 `query()` — 一次性查询

```rust
/// 一次性查询函数。适合简单、无状态的问答场景。
///
/// # 参数
/// - `prompt`: 用户输入。可以是纯文本字符串或消息流（用于流式模式）。
/// - `options`: 可选配置。None 使用默认值。
/// - `transport`: 可选自定义传输层。None 使用默认子进程传输。
///
/// # 返回
/// 异步消息流。消费者迭代此流直到 `ResultMessage` 标志对话结束。
/// 注意：此函数**不是** async fn，而是立即返回一个 Stream。
/// 连接建立等异步操作在 stream 的首次 poll 时执行。
/// 这与 Python SDK 的 `query()` 语义一致（立即返回迭代器）。
///
/// # 使用场景
/// - 简单的一次性问答
/// - 批量处理独立的提示
/// - 自动化脚本和 CI/CD
///
/// # 示例
/// ```rust,no_run
/// use claude_agent_sdk::{query, ClaudeAgentOptions, Message, ResultMessage};
/// use futures::StreamExt;
///
/// # async fn example() {
/// let options = ClaudeAgentOptions::builder()
///     .model("claude-sonnet-4-6")
///     .build()
///     .unwrap();
///
/// // query() 立即返回 Stream，无需 await
/// let mut stream = query(
///     "What is the capital of France?",
///     Some(options),
///     None,
/// );
///
/// while let Some(msg) = stream.next().await {
///     match msg {
///         Ok(Message::Assistant(a)) => { /* 处理助手回复 */ }
///         Ok(Message::Result(r)) => {
///             println!("Cost: ${:.4}", r.total_cost_usd.unwrap_or(0.0));
///             break;
///         }
///         Err(e) => eprintln!("Error: {e}"),
///         _ => {}
///     }
/// }
/// # }
/// ```
pub fn query(
    prompt: impl Into<Prompt>,
    options: Option<ClaudeAgentOptions>,
    transport: Option<Box<dyn Transport>>,
) -> impl futures::Stream<Item = Result<Message, ClaudeSdkError>> {
    // 连接建立等异步操作在 stream 内部执行
    // ...
}

/// 输入提示类型。
pub enum Prompt {
    /// 纯文本字符串
    Text(String),
    /// 消息流（用于流式模式）
    Stream(Pin<Box<dyn futures::Stream<Item = serde_json::Value> + Send>>),
}

impl From<String> for Prompt { /* ... */ }
impl From<&str> for Prompt { /* ... */ }
impl From<Pin<Box<dyn futures::Stream<Item = serde_json::Value> + Send>>> for Prompt { /* ... */ }
```

### 4.2 `ClaudeSDKClient` — 双向交互客户端

```rust
/// 双向交互客户端。支持完整的连接-交互-断开生命周期。
///
/// 适用于需要多轮对话、中断控制、运行时配置变更的场景。
///
/// # 并发模型
///
/// `ClaudeSDKClient` 的所有方法都要求 `&mut self`，因此**不支持**在同一实例上并发调用。
/// 如需并发读写，有两种模式：
///
/// 1. **分片模式（推荐）**：通过 `client.split()` 获取独立的 `ClientReader` 和 `ClientWriter`，
///    两者分别实现 `Stream` 和发送方法，可以在不同的 tokio 任务中使用。
///
/// 2. **消息队列模式**：将 `ClaudeSDKClient` 包装在 `Arc<Mutex<...>>` 中，
///    通过消息通道传递接收到的消息。
///
/// # 生命周期
/// 1. 创建实例（`new`）
/// 2. 建立连接（`connect`）或使用 `async fn connect()` 的 RAII 模式
/// 3. 交互：发送查询（`query`），接收响应（`receive_response`）
/// 4. 可选：中断（`interrupt`）、切换权限模式、切换模型等
/// 5. 断开连接（`disconnect`）
///
/// # 示例
/// ```rust,no_run
/// use claude_agent_sdk::{ClaudeSDKClient, ClaudeAgentOptions, Message};
/// use futures::StreamExt;
///
/// # async fn example() {
/// let options = ClaudeAgentOptions::builder()
///     .model("claude-sonnet-4-6")
///     .permission_mode(PermissionMode::AcceptEdits)
///     .build()
///     .unwrap();
///
/// let mut client = ClaudeSDKClient::new(Some(options));
/// client.connect(Some("Hello, Claude!".into())).await?;
///
/// // 接收一轮完整响应
/// let mut response = client.receive_response();
/// while let Some(msg) = response.next().await {
///     println!("{:?}", msg);
/// }
///
/// // 发送后续查询
/// client.query("Tell me more".into(), "default").await?;
///
/// client.disconnect().await?;
/// # }
/// ```
pub struct ClaudeSDKClient { /* 内部字段 */ }

impl ClaudeSDKClient {
    /// 创建客户端实例。
    ///
    /// # 参数
    /// - `options`: 可选配置，None 使用默认值
    pub fn new(options: Option<ClaudeAgentOptions>) -> Self;

    /// 建立连接。可选提供初始提示。
    ///
    /// # 参数
    /// - `prompt`: 可选的初始提示（字符串或消息流）
    ///
    /// # 错误
    /// - 连接失败时返回 `ClaudeSdkError::Connection`
    /// - 配置冲突时返回 `ClaudeSdkError::Connection`
    pub async fn connect(&mut self, prompt: Option<Prompt>) -> Result<(), ClaudeSdkError>;

    /// 接收所有消息（不自动终止）。
    ///
    /// 适用于需要持续监听的场景，如长时间运行的后台任务。
    /// 调用者需自行判断何时停止消费流。
    pub fn receive_messages(&mut self) -> impl futures::Stream<Item = Result<Message, ClaudeSdkError>>;

    /// 接收一轮完整响应（到 ResultMessage 为止）。
    ///
    /// 流在产出 `ResultMessage` 后自动终止。
    /// 这是最常用的接收方法，适合一问一答模式。
    pub fn receive_response(&mut self) -> impl futures::Stream<Item = Result<Message, ClaudeSdkError>>;

    /// 发送后续查询（流式模式）。
    ///
    /// # 参数
    /// - `prompt`: 新的查询内容
    /// - `session_id`: 会话标识，通常为 "default"
    pub async fn query(&mut self, prompt: Prompt, session_id: &str) -> Result<(), ClaudeSdkError>;

    /// 发送中断信号。停止当前正在执行的操作。
    pub async fn interrupt(&mut self) -> Result<(), ClaudeSdkError>;

    /// 运行时切换权限模式。
    ///
    /// # 参数
    /// - `mode`: 新的权限模式
    pub async fn set_permission_mode(&mut self, mode: PermissionMode) -> Result<(), ClaudeSdkError>;

    /// 运行时切换模型。
    ///
    /// # 参数
    /// - `model`: 模型名称（如 "claude-sonnet-4-6"），None 使用默认
    pub async fn set_model(&mut self, model: Option<String>) -> Result<(), ClaudeSdkError>;

    /// 回滚文件到指定用户消息时的状态。
    ///
    /// 需启用 `enable_file_checkpointing`。
    ///
    /// # 参数
    /// - `user_message_id`: UserMessage 的 UUID 字段值
    pub async fn rewind_files(&mut self, user_message_id: &str) -> Result<(), ClaudeSdkError>;

    /// 重连指定的 MCP 服务器。
    pub async fn reconnect_mcp_server(&mut self, server_name: &str) -> Result<(), ClaudeSdkError>;

    /// 启用或禁用 MCP 服务器。
    pub async fn toggle_mcp_server(&mut self, server_name: &str, enabled: bool) -> Result<(), ClaudeSdkError>;

    /// 停止运行中的后台任务。
    ///
    /// # 参数
    /// - `task_id`: 来自 TaskStartedMessage/TaskProgressMessage 的任务 ID
    pub async fn stop_task(&mut self, task_id: &str) -> Result<(), ClaudeSdkError>;

    /// 查询所有 MCP 服务器的连接状态。
    pub async fn get_mcp_status(&mut self) -> Result<McpStatusResponse, ClaudeSdkError>;

    /// 查询当前上下文窗口的使用情况。
    pub async fn get_context_usage(&mut self) -> Result<ContextUsageResponse, ClaudeSdkError>;

    /// 获取服务端初始化信息（可用命令、输出样式等）。
    pub async fn get_server_info(&mut self) -> Result<Option<serde_json::Value>, ClaudeSdkError>;

    /// 断开连接并释放资源。
    pub async fn disconnect(&mut self) -> Result<(), ClaudeSdkError>;

    /// 将客户端分片为独立的读/写句柄，支持并发操作。
    ///
    /// 返回 `(ClientReader, ClientWriter)`，两者可以分别在不同任务中使用：
    /// - `ClientReader`：实现 `Stream<Item = Result<Message, ClaudeSdkError>>`，用于接收消息
    /// - `ClientWriter`：提供 `query`, `interrupt`, `set_permission_mode` 等发送方法
    ///
    /// 仅在已连接状态下可调用。
    pub fn split(self) -> Result<(ClientReader, ClientWriter), ClaudeSdkError>;
}

/// 客户端读取句柄。由 `ClaudeSDKClient::split()` 产生。
///
/// 实现 `futures::Stream`，可在独立的 tokio 任务中持续接收消息。
/// 当连接关闭或所有消息消费完毕时流终止。
///
/// 内部与 `ClientWriter` 共享同一个传输通道，读/写可并发执行。
pub struct ClientReader { /* 内部字段：共享的接收通道 */ }

impl futures::Stream for ClientReader {
    type Item = Result<Message, ClaudeSdkError>;
    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        // 从内部通道 poll 下一条消息
        // ...
        #![allow(unreachable_code)]
        unreachable!()
    }
}

/// 客户端写入句柄。由 `ClaudeSDKClient::split()` 产生。
///
/// 提供发送方向的异步方法，可在独立的 tokio 任务中并发发送。
/// `ClientReader` 和 `ClientWriter` 各自持有传输通道的一半，
/// 任一端 drop 时不会强制关闭另一端。
pub struct ClientWriter { /* 内部字段：共享的发送句柄 */ }

impl ClientWriter {
    /// 发送后续查询（流式模式）。
    pub async fn query(&self, prompt: Prompt, session_id: &str) -> Result<(), ClaudeSdkError>;

    /// 发送中断信号。
    pub async fn interrupt(&self) -> Result<(), ClaudeSdkError>;

    /// 运行时切换权限模式。
    pub async fn set_permission_mode(&self, mode: PermissionMode) -> Result<(), ClaudeSdkError>;

    /// 运行时切换模型。
    pub async fn set_model(&self, model: Option<String>) -> Result<(), ClaudeSdkError>;

    /// 停止运行中的后台任务。
    pub async fn stop_task(&self, task_id: &str) -> Result<(), ClaudeSdkError>;
}

/// Drop 实现：确保子进程和临时文件被清理。
/// 注意：Drop 是同步的，无法执行异步清理。
/// 实现方案：使用 `tokio::task::block_in_place` 在 Drop 中执行同步等待，
/// 或通过 `CancellationToken` 通知后台任务终止。
/// 推荐使用 `disconnect()` 进行显式清理，Drop 仅作为安全网。
impl Drop for ClaudeSDKClient {
    fn drop(&mut self) {
        // 通知后台任务终止、杀死孤儿子进程、清理临时目录
    }
}
```

### 4.3 `Transport` trait

```rust
/// 传输层 trait。抽象 CLI 通信方式。
///
/// 默认实现为 `SubprocessCLITransport`（通过子进程与 CLI 通信）。
/// 测试或特殊场景可实现此 trait 进行替换。
#[async_trait]
pub trait Transport: Send + Sync {
    /// 建立连接。
    async fn connect(&mut self) -> Result<(), ClaudeSdkError>;

    /// 向 CLI 发送原始数据。
    async fn write(&mut self, data: &str) -> Result<(), ClaudeSdkError>;

    /// 读取消息流。每项为 CLI 输出的一行 JSON。
    fn read_messages(&mut self) -> Pin<Box<dyn futures::Stream<Item = Result<serde_json::Value, ClaudeSdkError>> + Send>>;

    /// 关闭连接。先尝试优雅关闭，失败则强制终止。
    async fn close(&mut self) -> Result<(), ClaudeSdkError>;

    /// 检查连接是否就绪。
    fn is_ready(&self) -> bool;

    /// 结束输入流。
    async fn end_input(&mut self) -> Result<(), ClaudeSdkError>;
}
```

### 4.4 `SessionStore` trait

```rust
/// 外部会话存储适配器。
///
/// 适配器接收本地记录的副本，本地存储仍然保持。
/// 仅 `append` 和 `load` 为必需方法，其余可选。
///
/// # 使用场景
/// - 多设备同步（S3、数据库）
/// - 团队共享会话
/// - 合规性归档
///
/// # 示例
/// ```rust,no_run
/// use claude_agent_sdk::session::{SessionStore, SessionKey, SessionStoreEntry};
///
/// struct MyRedisStore { /* ... */ }
///
/// #[async_trait]
/// impl SessionStore for MyRedisStore {
///     async fn append(&self, key: &SessionKey, entries: Vec<SessionStoreEntry>) -> Result<(), StoreError> {
///         // 写入 Redis...
///         Ok(())
///     }
///
///     async fn load(&self, key: &SessionKey) -> Result<Option<Vec<SessionStoreEntry>>, StoreError> {
///         // 从 Redis 读取...
///         Ok(None)
///     }
/// }
/// ```
#[async_trait]
pub trait SessionStore: Send + Sync {
    /// 追加记录批次。本地写入成功后调用。
    ///
    /// 适配器应将 `uuid` 作为幂等键处理。
    async fn append(
        &self,
        key: &SessionKey,
        entries: Vec<SessionStoreEntry>,
    ) -> Result<(), StoreError>;

    /// 加载完整会话。恢复时在子进程启动前调用一次。
    ///
    /// 返回 None 表示从未写入过的键。
    async fn load(
        &self,
        key: &SessionKey,
    ) -> Result<Option<Vec<SessionStoreEntry>>, StoreError>;

    /// 列出会话。返回 ID + 修改时间。
    ///
    /// 可选方法。未实现时 `list_sessions` 调用返回 `StoreError::NotImplemented`。
    async fn list_sessions(
        &self,
        project_key: &str,
    ) -> Result<Vec<SessionStoreListEntry>, StoreError> {
        Err(StoreError::NotImplemented)
    }

    /// 列出会话摘要。增量维护的摘要信息。
    ///
    /// 可选方法。未实现时回退到 `list_sessions` + 逐会话 `load`。
    async fn list_session_summaries(
        &self,
        project_key: &str,
    ) -> Result<Vec<SessionSummaryEntry>, StoreError> {
        Err(StoreError::NotImplemented)
    }

    /// 删除会话及其所有子键。
    ///
    /// 可选方法。未实现时为空操作（适用于 WORM/仅追加存储）。
    async fn delete(&self, key: &SessionKey) -> Result<(), StoreError> {
        Err(StoreError::NotImplemented)
    }

    /// 列出会话的所有子路径键（子代理记录）。
    ///
    /// 可选方法。未实现时恢复仅物化主记录。
    async fn list_subkeys(
        &self,
        key: &SessionListSubkeysKey,
    ) -> Result<Vec<String>, StoreError> {
        Err(StoreError::NotImplemented)
    }
}

/// 存储操作错误。
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("operation not implemented")]
    NotImplemented,
    #[error("storage error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}
```

### 4.5 `ClaudeAgentOptions` Builder

```rust
/// SDK 配置。使用 Builder 模式构建。
///
/// # 示例
/// ```rust,no_run
/// use claude_agent_sdk::{ClaudeAgentOptions, PermissionMode, EffortLevel};
///
/// let options = ClaudeAgentOptions::builder()
///     // 核心配置
///     .model("claude-sonnet-4-6")
///     .system_prompt("You are an expert Rust developer.")
///     .max_turns(10)
///     .cwd("/home/user/project")
///
///     // 工具配置
///     .allowed_tools(vec!["Read".into(), "Bash".into()])
///     .disallowed_tools(vec!["Write".into()])
///
///     // 权限配置
///     .permission_mode(PermissionMode::AcceptEdits)
///
///     // 推理配置
///     .effort(EffortLevel::High)
///     .thinking(ThinkingConfig::Adaptive { display: None })
///
///     .build();
/// ```
pub struct ClaudeAgentOptions { /* 内部字段 */ }

impl ClaudeAgentOptions {
    /// 创建 Builder。
    pub fn builder() -> ClaudeAgentOptionsBuilder;
}

pub struct ClaudeAgentOptionsBuilder { /* 内部字段 */ }

impl ClaudeAgentOptionsBuilder {
    // === 核心配置 (P0) ===

    /// 指定 Claude 模型。如 "claude-sonnet-4-6"。
    pub fn model(mut self, model: impl Into<String>) -> Self;

    /// 备选模型。主模型不可用时自动切换。
    pub fn fallback_model(mut self, model: impl Into<String>) -> Self;

    /// 系统提示词。可以是字符串、预设或文件路径。
    pub fn system_prompt(mut self, prompt: impl Into<SystemPromptInput>) -> Self;

    /// 最大对话轮次。
    pub fn max_turns(mut self, turns: u32) -> Self;

    /// 工作目录。
    pub fn cwd(mut self, path: impl Into<std::path::PathBuf>) -> Self;

    /// CLI 可执行文件路径（非标准安装时使用）。
    pub fn cli_path(mut self, path: impl Into<std::path::PathBuf>) -> Self;

    /// 预算限制（USD）。
    pub fn max_budget_usd(mut self, budget: f64) -> Self;

    // === 工具配置 (P0) ===

    /// 可用工具集。空列表禁用所有内置工具。
    pub fn tools(mut self, tools: ToolsInput) -> Self;

    /// 自动批准的工具列表。
    pub fn allowed_tools(mut self, tools: Vec<String>) -> Self;

    /// 禁止的工具列表。
    pub fn disallowed_tools(mut self, tools: Vec<String>) -> Self;

    // === 权限配置 (P0-P1) ===

    /// 权限模式。
    pub fn permission_mode(mut self, mode: PermissionMode) -> Self;

    /// 自定义权限回调。
    pub fn can_use_tool(mut self, callback: CanUseTool) -> Self;

    // === 会话配置 (P0-P1) ===

    /// 指定会话 ID。
    pub fn session_id(mut self, id: impl Into<String>) -> Self;

    /// 恢复指定会话。
    pub fn resume(mut self, session_id: impl Into<String>) -> Self;

    /// 继续最近会话。
    pub fn continue_conversation(mut self) -> Self;

    // === 扩展配置 (P1) ===

    /// MCP 服务器配置。
    pub fn mcp_servers(mut self, servers: McpServersInput) -> Self;

    /// 仅使用显式传入的 MCP 服务器。
    pub fn strict_mcp_config(mut self) -> Self;

    /// 代理定义。
    pub fn agents(mut self, agents: std::collections::HashMap<String, AgentDefinition>) -> Self;

    /// 钩子配置。
    pub fn hooks(mut self, hooks: std::collections::HashMap<HookEvent, Vec<HookMatcher>>) -> Self;

    /// 额外目录访问权限。
    pub fn add_dirs(mut self, dirs: Vec<std::path::PathBuf>) -> Self;

    /// 环境变量。
    pub fn env(mut self, env: std::collections::HashMap<String, String>) -> Self;

    /// 用户标识。
    pub fn user(mut self, user: impl Into<String>) -> Self;

    /// 设置来源。
    pub fn setting_sources(mut self, sources: Vec<SettingSource>) -> Self;

    // === 高级配置 (P2) ===

    /// 推理努力级别。
    pub fn effort(mut self, level: EffortLevel) -> Self;

    /// 思考配置。
    pub fn thinking(mut self, config: ThinkingConfig) -> Self;

    /// 会话分叉。
    pub fn fork_session(mut self) -> Self;

    /// 文件检查点。
    pub fn enable_file_checkpointing(mut self) -> Self;

    /// 外部会话存储。
    pub fn session_store(mut self, store: Box<dyn SessionStore>) -> Self;

    /// 存储刷新策略。
    pub fn session_store_flush(mut self, mode: SessionStoreFlushMode) -> Self;

    /// 沙箱设置。
    pub fn sandbox(mut self, settings: SandboxSettings) -> Self;

    /// 结构化输出格式。
    pub fn output_format(mut self, format: serde_json::Value) -> Self;

    /// 部分消息流。
    pub fn include_partial_messages(mut self) -> Self;

    /// 钩子事件消息。
    pub fn include_hook_events(mut self) -> Self;

    /// 技能配置。
    pub fn skills(mut self, skills: SkillsInput) -> Self;

    /// 插件配置。
    pub fn plugins(mut self, plugins: Vec<SdkPluginConfig>) -> Self;

    /// Beta 功能。
    pub fn betas(mut self, betas: Vec<SdkBeta>) -> Self;

    /// 错误输出回调。
    pub fn stderr(mut self, callback: Arc<dyn Fn(&str) + Send + Sync>) -> Self;

    /// 加载超时（毫秒）。
    pub fn load_timeout_ms(mut self, timeout: u64) -> Self;

    /// 额外 CLI 参数。
    pub fn extra_args(mut self, args: std::collections::HashMap<String, Option<String>>) -> Self;

    /// CLI 子进程 stdout 读取缓冲区大小上限（字节）。
    pub fn max_buffer_size(mut self, size: usize) -> Self;

    /// 额外设置文件。
    pub fn settings(mut self, path: impl Into<String>) -> Self;

    /// 任务预算。
    pub fn task_budget(mut self, budget: TaskBudget) -> Self;

    /// 构建 ClaudeAgentOptions。
    ///
    /// 验证配置项之间的冲突（如 session_store 与 continue_conversation 互斥）。
    pub fn build(self) -> Result<ClaudeAgentOptions, ConfigError>;
}

/// 配置验证错误。
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("conflicting options: {0}")]
    Conflict(String),
    #[error("invalid value: {0}")]
    InvalidValue(String),
}
```

### 4.6 会话管理 API

```rust
/// 列出本地文件系统中的会话。
///
/// # 参数
/// - `directory`: 工作目录，None 使用当前目录
/// - `limit`: 最大返回数量
/// - `offset`: 偏移量（分页）
/// - `include_worktrees`: 是否包含工作树会话
pub fn list_sessions(
    directory: Option<&std::path::Path>,
    limit: Option<usize>,
    offset: Option<usize>,
    include_worktrees: bool,
) -> Result<Vec<SdkSessionInfo>, SessionError>;

/// 获取指定会话的元数据。
pub fn get_session_info(
    session_id: &str,
    directory: Option<&std::path::Path>,
) -> Result<Option<SdkSessionInfo>, SessionError>;

/// 获取指定会话的消息历史。
pub fn get_session_messages(
    session_id: &str,
    directory: Option<&std::path::Path>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<Vec<SessionMessage>, SessionError>;

/// 列出指定会话的所有子代理。
pub fn list_subagents(
    session_id: &str,
    directory: Option<&std::path::Path>,
) -> Result<Vec<String>, SessionError>;

/// 获取子代理会话的消息历史。
pub fn get_subagent_messages(
    session_id: &str,
    agent_id: &str,
    directory: Option<&std::path::Path>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<Vec<SessionMessage>, SessionError>;

/// 重命名会话。
pub fn rename_session(
    session_id: &str,
    title: &str,
    directory: Option<&std::path::Path>,
) -> Result<(), SessionError>;

/// 为会话设置标签。tag 为 None 时清除标签。
pub fn tag_session(
    session_id: &str,
    tag: Option<&str>,
    directory: Option<&std::path::Path>,
) -> Result<(), SessionError>;

/// 删除会话及其所有子代理数据。
pub fn delete_session(
    session_id: &str,
    directory: Option<&std::path::Path>,
) -> Result<(), SessionError>;

/// 分叉会话。从已有会话派生新对话，保留原始上下文。
///
/// # 参数
/// - `session_id`: 源会话 ID
/// - `up_to_message_id`: 可选，分叉到此消息为止
/// - `title`: 可选，新会话标题
///
/// # 返回
/// 分叉结果，包含新会话 ID。
pub fn fork_session(
    session_id: &str,
    directory: Option<&std::path::Path>,
    up_to_message_id: Option<&str>,
    title: Option<&str>,
) -> Result<ForkSessionResult, SessionError>;

/// 分叉会话结果。
pub struct ForkSessionResult {
    pub new_session_id: String,
}

/// 将本地会话导入到 SessionStore。
pub async fn import_session_to_store(
    session_id: &str,
    store: &dyn SessionStore,
    directory: Option<&std::path::Path>,
    include_subagents: bool,
    batch_size: usize,
) -> Result<(), SessionError>;

/// 从 SessionStore 列出会话（异步版本）。
pub async fn list_sessions_from_store(
    store: &dyn SessionStore,
    project_key: &str,
) -> Result<Vec<SdkSessionInfo>, SessionError>;

/// 增量推导会话摘要。从上一次摘要和新记录批次计算。
///
/// 用于 SessionStore 适配器在 `append` 后更新摘要。
pub fn fold_session_summary(
    prev: Option<&SessionSummaryEntry>,
    entries: &[SessionStoreEntry],
) -> SessionSummaryEntry;

/// 将目录路径规范化为 project_key。
///
/// 用于 SessionStore 的 project_key 参数生成。
pub fn project_key_for_directory(directory: &std::path::Path) -> String;

/// 会话操作错误。
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("session not found: {0}")]
    NotFound(String),
    #[error("invalid session data: {0}")]
    InvalidData(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
}
```

### 4.7 `InMemorySessionStore`

```rust
/// 内存会话存储。参考实现和测试工具。
///
/// 数据存储在进程内存中，进程退出后丢失。
/// 适用于测试和不需要持久化的临时场景。
///
/// # 示例
/// ```rust,no_run
/// use claude_agent_sdk::session::InMemorySessionStore;
///
/// let store = InMemorySessionStore::new();
///
/// // 实现了 SessionStore trait，可直接传给 ClaudeAgentOptions
/// let options = ClaudeAgentOptions::builder()
///     .session_store(Box::new(store))
///     .build()
///     .unwrap();
/// ```
pub struct InMemorySessionStore { /* 内部实现 */ }

impl InMemorySessionStore {
    pub fn new() -> Self;

    /// 获取指定键的所有条目（测试辅助）。
    pub fn get_entries(&self, key: &SessionKey) -> Vec<SessionStoreEntry>;

    /// 获取指定键的条目数量（测试辅助）。
    pub fn size(&self, key: &SessionKey) -> usize;

    /// 清除所有数据（测试辅助）。
    pub fn clear(&self);
}

#[async_trait]
impl SessionStore for InMemorySessionStore { /* ... */ }
```

---

## 5. 内部实现设计

> 本节描述各组件的**职责和协作关系**，不含具体实现代码。

### 5.1 SubprocessCLITransport

**职责**：

| 职责 | 说明 |
|------|------|
| CLI 发现 | 按优先级查找 CLI 可执行文件：捆绑 → 系统 PATH → 已知路径 |
| 命令构建 | 从 `ClaudeAgentOptions` 构建 CLI 命令行参数（数十个 flag） |
| 进程启动 | 通过 `tokio::process::Command` 启动子进程 |
| JSONL I/O | 逐行读取 stdout，解析 JSON 对象；向 stdin 写入 JSON + 换行 |
| 进程生命周期 | 优雅关闭（通知 → 等待 → SIGTERM → SIGKILL） |
| 环境变量 | 设置 `CLAUDE_CODE_ENTRYPOINT=sdk-rs` 等标识变量 |
| 孤儿防护 | 注册 atexit handler 或通过进程组确保子进程清理 |

**关键协作**：

- 被 `QueryEngine` 通过 `Transport` trait 使用
- 向 `QueryEngine` 提供消息流和写入能力

### 5.2 QueryEngine

**职责**：

| 职责 | 说明 |
|------|------|
| 消息路由 | 从 Transport 读取消息，分发给消费者流 |
| 控制协议 | 管理请求-响应配对（通过 `tokio::sync::oneshot` 按 request_id 匹配） |
| Hook 分发 | 接收 CLI 的 `hook_callback` 请求，查找并调用注册的回调 |
| 权限回调 | 接收 CLI 的 `can_use_tool` 请求，调用用户的权限回调函数 |
| MCP 桥接 | 手动处理进程内 SDK MCP 服务器的 JSONRPC 消息路由 |
| 初始化握手 | 发送 `initialize` 请求，等待响应 |
| Transcript 镜像 | 接入 MirrorBatcher，将记录透传给外部存储 |

**关键协作**：

- 持有 `Transport` 实例
- 被 `ClaudeSDKClient` 和 `query()` 使用
- 调用用户提供的 `CanUseTool` 和 `HookCallback`

### 5.3 MessageParser

**职责**：

| 职责 | 说明 |
|------|------|
| 类型判别 | 按 `type` 字段路由到对应的消息类型 |
| 子类型判别 | `system` 消息按 `subtype` 进一步区分 |
| 内容块解析 | 解析助手消息中的 `TextBlock`、`ToolUseBlock` 等 |
| 前向兼容 | 未知 `type` 返回 `None`，不中断解析 |

**关键协作**：

- 被 `QueryEngine` 在消息路由前调用
- 输入为 `serde_json::Value`，输出为 `Option<Message>`

### 5.4 SessionManagement

**职责**：

| 职责 | 说明 |
|------|------|
| 文件读取 | 通过 head/tail 读取 JSONL 文件的元数据和消息 |
| 会话恢复物化 | 从 SessionStore 加载记录，写入临时目录 |
| 摘要推导 | `fold_session_summary` 增量计算会话摘要 |
| 会话变更 | 重命名、标签、删除、分叉操作 |
| 会话导入 | 将本地 JSONL 批量导入 SessionStore |

### 5.5 MirrorBatcher

**职责**：

| 职责 | 说明 |
|------|------|
| 缓冲记录 | 积累 `transcript_mirror` 帧 |
| 批量刷新 | 按 500 条/1 MiB 或每轮结束时刷新 |
| 失败重试 | 3 次重试，指数退避，超时不重试 |
| 错误上报 | 通过回调通知 `MirrorErrorMessage` |

---

## 6. 错误处理设计

### 6.1 错误类型

```rust
/// SDK 顶层错误类型。
#[derive(Debug, thiserror::Error)]
pub enum ClaudeSdkError {
    /// 连接类错误：无法启动或连接 CLI
    #[error("connection error: {0}")]
    Connection(String),

    /// CLI 未找到：CLI 未安装或路径无效
    #[error("CLI not found: {message}")]
    NotFound {
        message: String,
        cli_path: Option<String>,
    },

    /// 进程错误：CLI 非零退出
    #[error("process error (exit code {exit_code:?}): {message}")]
    Process {
        message: String,
        exit_code: Option<i32>,
        stderr: Option<String>,
    },

    /// JSON 解码错误：CLI 输出格式异常
    #[error("JSON decode error at line: {truncated_line}")]
    JsonDecode {
        truncated_line: String,
        source: serde_json::Error,
    },

    /// 消息解析错误：无法识别的消息结构
    #[error("message parse error: {message}")]
    MessageParse {
        message: String,
        data: Option<serde_json::Value>,
    },
}
```

### 6.2 错误处理策略

| 策略 | 适用场景 | 行为 |
|------|----------|------|
| **不可恢复** | 连接断开、CLI 未找到、进程异常退出 | 终止流，返回 `ClaudeSdkError` |
| **可恢复** | 消息解析失败、工具执行失败 | 注入错误消息到流中，继续处理 |
| **非致命** | 外部存储写入失败、钩子异常 | 通过 `SystemMessage::MirrorError` 通知，不终止 |
| **可重试** | 网络波动、资源暂时不可用 | 自动重试（MirrorBatcher），或由调用者决定 |

### 6.3 错误传播路径

```
CLI 子进程
  ├── stdout 解析失败 → JsonDecode → 可恢复（跳过此行）
  ├── stdout 消息结构异常 → MessageParse → 可恢复（跳过此消息）
  ├── 非零退出码 → Process → 不可恢复（终止流）
  └── 连接中断 → Connection → 不可恢复（终止流）

SessionStore
  ├── append 失败 → MirrorBatcher 重试 3 次 → 仍失败 → MirrorErrorMessage（非致命）
  └── load 超时 → Connection（不可恢复）

Hook / Permission Callback
  ├── 超时 → CLI 侧处理（默认行为）
  └── 异常 → 记录日志，不阻塞主流程
```

---

## 7. 测试策略

### 7.1 测试层次

```
┌─────────────────────────────────────────────┐
│  E2E 测试（需要真实 CLI 和 API Key）          │  验证完整集成
├─────────────────────────────────────────────┤
│  一致性测试（SessionStore Conformance）      │  验证适配器实现
├─────────────────────────────────────────────┤
│  集成测试（Mock Transport）                  │  验证组件协作
├─────────────────────────────────────────────┤
│  单元测试（类型、解析器）                      │  验证独立逻辑
└─────────────────────────────────────────────┘
```

### 7.2 单元测试

| 测试目标 | 测试内容 |
|----------|----------|
| 类型 Serde | 所有枚举和结构体的 JSON 序列化/反序列化往返测试 |
| 消息解析 | 各种 `type`/`subtype` 组合的解析正确性 |
| 控制协议 | 请求/响应的 JSON 构造和解析 |
| Builder 验证 | 配置冲突检测（如 `session_store` 与 `continue_conversation` 互斥） |
| 错误构造 | 各错误类型的实例化和字符串表示 |

### 7.3 集成测试

| 测试目标 | 测试内容 |
|----------|----------|
| Mock Transport | 预设消息序列，验证客户端行为 |
| 控制协议 | 模拟 initialize 握手、interrupt、权限回调 |
| Hook 分发 | 模拟 CLI 发送 `hook_callback`，验证回调调用和输出 |
| 权限回调 | 模拟 `can_use_tool` 请求，验证 Allow/Deny 响应 |
| 消息流 | 模拟多消息流，验证 `receive_response` 在 `ResultMessage` 后终止 |
| 并发写入 | 验证 Transport 在并发场景下的安全性 |

### 7.4 SessionStore 一致性测试

提供标准的一致性测试套件（约 14 个用例），适配器实现者可复用：

| 测试用例 | 验证内容 |
|----------|----------|
| append + load | 写入后能完整读回 |
| 幂等性 | 重复写入相同 uuid 不产生重复 |
| load 不存在的键 | 返回 None |
| list_sessions | 返回正确的会话列表和 mtime |
| delete 级联 | 删除主记录同时删除子代理记录 |
| list_subkeys | 正确列出子代理路径 |
| 并发 append | 多个并发写入不丢失数据 |

参考适配器：内存（默认）、Redis、S3、PostgreSQL。

### 7.5 E2E 测试

| 测试场景 | 验证内容 |
|----------|----------|
| 基础查询 | 发送提示，收到文本响应 |
| 工具调用 | Claude 使用工具并返回结果 |
| 代理调用 | Claude 委托任务给子代理 |
| 钩子触发 | PreToolUse 拦截并修改行为 |
| 权限回调 | can_use_tool 正确触发和响应 |
| 结构化输出 | output_format 返回 JSON |
| 动态控制 | 运行时切换权限模式和模型 |
| 部分消息 | StreamEvent 正确流式传输 |

**成本控制**：使用 `max_turns=1`，预估全套测试 < $0.10。

---

## 8. 使用示例

### 8.1 基础查询

```rust,no_run
use claude_agent_sdk::{query, Message, ContentBlock};
use futures::StreamExt;

async fn basic_query() {
    let mut stream = query("What is 2+2?", None, None);

    while let Some(result) = stream.next().await {
        match result {
            Ok(Message::Assistant(msg)) => {
                for block in &msg.content {
                    if let ContentBlock::Text(text) = block {
                        println!("{}", text.text);
                    }
                }
            }
            Ok(Message::Result(r)) => {
                println!("Cost: ${:.4}", r.total_cost_usd.unwrap_or(0.0));
                break;
            }
            Err(e) => eprintln!("Error: {e}"),
            _ => {}
        }
    }
}
```

### 8.2 带配置的查询

```rust,no_run
use claude_agent_sdk::*;

async fn configured_query() -> Result<(), Box<dyn std::error::Error>> {
    let options = ClaudeAgentOptions::builder()
        .model("claude-sonnet-4-6")
        .system_prompt("You are an expert Rust developer.")
        .max_turns(5)
        .cwd("/home/user/project")
        .build()?;  // build() 返回 Result，配置冲突时返回 Err

    let mut stream = query("Review my code", Some(options), None);
    // ... 消费流 ...
    Ok(())
}
```

### 8.3 流式客户端（多轮对话）

```rust,no_run
use claude_agent_sdk::*;
use futures::StreamExt;

async fn multi_turn() {
    let options = ClaudeAgentOptions::builder()
        .model("claude-sonnet-4-6")
        .build()
        .unwrap();

    let mut client = ClaudeSDKClient::new(Some(options));
    client.connect(Some("Hello, Claude!".into())).await.unwrap();

    // 第一轮
    let mut response = client.receive_response();
    while let Some(msg) = response.next().await {
        println!("{:?}", msg);
    }

    // 第二轮
    client.query("Tell me more about that.".into(), "default").await.unwrap();
    let mut response = client.receive_response();
    while let Some(msg) = response.next().await {
        println!("{:?}", msg);
    }

    client.disconnect().await.unwrap();
}
```

### 8.4 权限控制

```rust,no_run
use claude_agent_sdk::*;
use std::sync::Arc;

async fn permission_control() {
    let callback: CanUseTool = Arc::new(|tool_name, input, ctx| {
        Box::pin(async move {
            // 仅允许 Read 工具，拒绝所有写操作
            if tool_name == "Read" {
                PermissionResult::Allow {
                    updated_input: None,
                    updated_permissions: None,
                }
            } else {
                PermissionResult::Deny {
                    message: format!("Tool {} is not allowed", tool_name),
                    interrupt: false,
                }
            }
        })
    });

    let options = ClaudeAgentOptions::builder()
        .can_use_tool(callback)
        .build()
        .unwrap();

    // ... 使用 options 创建客户端 ...
}
```

### 8.5 钩子

```rust,no_run
use claude_agent_sdk::*;
use std::collections::HashMap;

async fn with_hooks() {
    let pre_tool_hook: HookCallback = Arc::new(|input, tool_use_id, ctx| {
        Box::pin(async move {
            // 拦截所有 Bash 命令
            if let HookInput::PreToolUse(pre) = &input {
                if pre.tool_name == "Bash" {
                    return HookJsonOutput::Sync(SyncHookOutput {
                        r#continue: Some(false),
                        stop_reason: Some("Bash commands are blocked".into()),
                        decision: Some("block".into()),
                        ..Default::default()
                    });
                }
            }
            HookJsonOutput::Sync(SyncHookOutput {
                r#continue: Some(true),
                ..Default::default()
            })
        })
    });

    let hooks = HashMap::from([(
        HookEvent::PreToolUse,
        vec![HookMatcher {
            matcher: Some("Bash".into()),
            hooks: vec![pre_tool_hook],
            timeout: Some(30.0),
        }],
    )]);

    let options = ClaudeAgentOptions::builder()
        .hooks(hooks)
        .build()
        .unwrap();

    // ... 使用 options 创建客户端 ...
}
```

### 8.6 MCP 进程内工具

```rust,no_run
use claude_agent_sdk::*;
use std::collections::HashMap;
use std::sync::Arc;

async fn with_mcp_tool() {
    // 定义进程内 MCP 工具
    let add_tool = SdkMcpTool {
        name: "add".into(),
        description: "Add two numbers".into(),
        input_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "a": {"type": "number"},
                "b": {"type": "number"}
            },
            "required": ["a", "b"]
        }),
        handler: Arc::new(|args: serde_json::Value| {
            Box::pin(async move {
                let a = args["a"].as_f64().unwrap_or(0.0);
                let b = args["b"].as_f64().unwrap_or(0.0);
                serde_json::json!({"result": a + b})
            })
        }),
        annotations: None,
    };

    // 注册工具服务器...
    // 具体 API 形式待实现时确定
}
```

### 8.7 会话恢复

```rust,no_run
use claude_agent_sdk::*;

async fn session_resume() {
    let options = ClaudeAgentOptions::builder()
        .resume("session-uuid-here".into())
        .build()
        .unwrap();

    let mut stream = query("Continue where we left off", Some(options), None);
    // ... 消费流 ...
}
```

### 8.8 并发收发

```rust,no_run
use claude_agent_sdk::*;
use futures::StreamExt;
use tokio::join;

async fn concurrent_send_receive() {
    let options = ClaudeAgentOptions::builder()
        .model("claude-sonnet-4-6")
        .build()
        .unwrap();

    let mut client = ClaudeSDKClient::new(Some(options));
    client.connect(None).await.unwrap();

    // 使用 split() 拆分为独立的读/写句柄，避免在同一实例上并发借用
    let (reader, writer) = client.split().unwrap();

    // 写入端：发送查询（可在独立任务中运行）
    let send_fut = async {
        writer.query("First question".into(), "default").await.unwrap();
    };

    // 读取端：接收消息流（实现 Stream，可在独立任务中运行）
    let recv_fut = async {
        let mut reader = reader;
        while let Some(msg) = reader.next().await {
            println!("{:?}", msg);
        }
    };

    join!(send_fut, recv_fut);
}
```

### 8.9 中断执行

```rust,no_run
use claude_agent_sdk::*;
use futures::StreamExt;
use tokio::select;

async fn with_interrupt() -> Result<(), ClaudeSdkError> {
    let options = ClaudeAgentOptions::builder().build().unwrap();
    let mut client = ClaudeSDKClient::new(Some(options));
    client.connect(Some("Do a long task".into())).await?;

    // 使用 split() 拆分读写句柄，中断与接收可并发进行。
    // split 消费 client，连接生命周期转由 reader/writer 持有，两者 drop 时自动断开。
    let (mut reader, writer) = client.split()?;

    // 设置超时中断：读取端消费消息流，超时后由写入端发送 interrupt
    let result = select! {
        _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {
            writer.interrupt().await?;
            "Interrupted after timeout"
        }
        _ = async {
            while let Some(msg) = reader.next().await {
                println!("{:?}", msg);
            }
            "Completed"
        } => "Completed",
    };

    println!("{}", result);
    // reader/writer drop 时自动清理子进程与临时文件（Drop 作为安全网）
    Ok(())
}
```

### 8.10 自定义 Transport

```rust,no_run
use claude_agent_sdk::{Transport, ClaudeSdkError};

struct MockTransport { /* 测试用 mock */ }

#[async_trait]
impl Transport for MockTransport {
    async fn connect(&mut self) -> Result<(), ClaudeSdkError> { Ok(()) }
    async fn write(&mut self, data: &str) -> Result<(), ClaudeSdkError> { Ok(()) }
    fn read_messages(&mut self) -> Pin<Box<dyn futures::Stream<Item = Result<serde_json::Value, ClaudeSdkError>> + Send>> {
        // 返回预设的测试消息
        todo!()
    }
    async fn close(&mut self) -> Result<(), ClaudeSdkError> { Ok(()) }
    fn is_ready(&self) -> bool { true }
    async fn end_input(&mut self) -> Result<(), ClaudeSdkError> { Ok(()) }
}

// 用于测试：
// let transport = Box::new(MockTransport { ... });
// let mut stream = query("test", None, Some(transport));
```

---

## 9. 依赖项

| Crate | 版本 | 特性 | 用途 |
|-------|------|------|------|
| `tokio` | 1.52 | `rt-multi-thread`, `process`, `io-util`, `sync`, `time`, `macros` | 异步运行时、子进程管理 |
| `serde` | 1.0 | `derive` | 序列化框架 |
| `serde_json` | 1.0 | — | JSON 处理 |
| `futures` | 0.3 | — | `Stream` trait、组合子 |
| `thiserror` | 2.0 | — | 错误类型派生 |
| `uuid` | 1.23 | `v4`, `serde` | UUID 生成与序列化 |
| `tracing` | 0.1 | — | 结构化日志 |
| `tokio-util` | 0.7 | `codec` | JSONL 行解码器 |
| `async-trait` | 0.1 | — | 异步 trait 方法（MSRV 1.75+ 原生支持，仅兼容旧版本时需要） |
| `pin-project` | 1.1 | — | Pin 投影（流类型实现） |

---

## 10. 版本规划映射

### 10.1 PRD 版本到 Rust Feature Flags

| PRD 版本 | Rust Feature Flag | 模块范围 |
|----------|-------------------|----------|
| v1.0 核心功能 | `core`（默认） | `query`, `client` (基础方法), `types`, `error`, `transport` |
| v1.1 工具扩展 | `tools` | `mcp`, `permission` (完整回调), `hooks` |
| v1.2 高级功能 | `session` | `session/*`, `control` (完整) |
| v2.0 企业级功能 | `enterprise` | 沙箱、预算控制、结构化输出、审计 |

### 10.2 Feature Flag 依赖关系

```
core (默认)
  └── tools (依赖 core)
        └── session (依赖 tools)
              └── enterprise (依赖 session)
```

### 10.3 各版本 API 覆盖

**v1.0 (`core`)**：

| API | 说明 |
|-----|------|
| `query()` | 一次性查询 |
| `ClaudeSDKClient::new/connect/query/receive_response/disconnect` | 基础流式客户端 |
| `Message`, `ContentBlock` | 基本消息和内容块类型 |
| `ClaudeAgentOptions` (核心字段) | 模型、提示词、轮次、CWD、CLI 路径 |
| `Transport` trait | 可替换传输层 |
| `ClaudeSdkError` | 完整错误类型 |

**v1.1 (`+ tools`)**：

| API | 说明 |
|-----|------|
| `ClaudeSDKClient::interrupt/set_permission_mode` | 运行时控制 |
| `CanUseTool` 回调 | 权限控制 |
| `HookMatcher`, `HookCallback` | 钩子系统 |
| `McpServerConfig` | MCP 服务器配置 |
| `SdkMcpTool` | 进程内 MCP 工具 |
| `AgentDefinition` | 代理定义 |
| `ClaudeSDKClient::reconnect_mcp_server/toggle_mcp_server/get_mcp_status` | MCP 管理 |

**v1.2 (`+ session`)**：

| API | 说明 |
|-----|------|
| `SessionStore` trait | 外部存储适配器 |
| `ClaudeSDKClient::set_model/rewind_files/stop_task/get_context_usage/get_server_info` | 高级控制 |
| `list_sessions`, `get_session_messages` | 会话查询 |
| `fork_session`, `import_session` | 会话管理 |
| `StreamEvent`, `RateLimitEvent` | 流式事件和速率限制 |

**v2.0 (`+ enterprise`)**：

| API | 说明 |
|-----|------|
| `SandboxSettings` | 沙箱隔离 |
| `TaskBudget` | 任务预算 |
| `output_format` | 结构化输出 |
| `SdkPluginConfig` | 插件系统 |
