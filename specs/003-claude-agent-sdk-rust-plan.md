# Claude Agent SDK Rust — 执行方案（全版本）

> 基于 `specs/001-claude-agent-sdk-prd.md` 和 `specs/002-claude-agent-sdk-rust-spec.md`
>
> 本文档为完整 Rust SDK 实现执行方案，按 feature flag 分层编排：`core` → `tools` → `session` → `enterprise`。

## 1. 总览

### 1.1 Feature Flag 依赖关系

```
core (默认)
  └── tools (依赖 core)
        └── session (依赖 tools)
              └── enterprise (依赖 session)
```

### 1.2 各版本范围总表

| 版本 | Feature Flag | 模块范围 | 预估周期 |
|------|-------------|----------|----------|
| v1.0 | `core` | `query`, `client`(基础), `types`, `error`, `message`, `control`(基础), `options`, `transport` | 5 周 |
| v1.1 | `tools` | `mcp`, `permission`, `hooks`, `control`(部分) | 5 周 |
| v1.2 | `session` | `session/*`, `control`(完整), `mirror` | 6 周 |
| v2.0 | `enterprise` | 沙箱、预算、结构化输出、插件 | 待定 |

### 1.3 依赖项（全版本共用）

| Crate | 版本 | Features | 用途 |
|-------|------|----------|------|
| `tokio` | 1.52 | `rt-multi-thread`, `process`, `io-util`, `sync`, `time`, `macros` | 异步运行时、子进程、I/O |
| `serde` | 1.0 | `derive` | 序列化框架 |
| `serde_json` | 1.0 | — | JSON 处理 |
| `futures` | 0.3 | — | `Stream` trait、组合子 |
| `thiserror` | 2.0 | — | 错误类型派生 |
| `uuid` | 1.23 | `v4`, `serde` | UUID 生成 |
| `tracing` | 0.1 | — | 结构化日志 |
| `tokio-util` | 0.7 | `codec` | JSONL 行解码 |
| `async-trait` | 0.1 | — | Transport trait（Box<dyn Transport> 兼容） |
| `pin-project` | 1.1 | — | Pin 投影（流类型实现） |

MSRV: Rust 1.80+

### 1.4 完整模块树

```
claude-agent-sdk/
├── Cargo.toml
├── src/
│   ├── lib.rs                  # 模块声明 + re-export（含 feature gate 条件编译）
│   ├── query.rs                # pub fn query()          [core]
│   ├── client.rs               # pub struct ClaudeSDKClient  [core → session]
│   ├── types.rs                # 公共类型 + 枚举          [core → enterprise]
│   ├── error.rs                # ClaudeSdkError          [core]
│   ├── options.rs              # ClaudeAgentOptions Builder [core → enterprise]
│   ├── message.rs              # Message/ContentBlock    [core]
│   ├── permission.rs           # CanUseTool + 权限类型    [tools]
│   ├── hooks.rs                # HookCallback + 钩子类型  [tools]
│   ├── mcp.rs                  # McpServerConfig + SdkMcpTool  [tools]
│   ├── control.rs              # 控制协议类型            [core → session]
│   ├── session/
│   │   ├── mod.rs              # 会话管理 API            [session]
│   │   ├── store.rs            # SessionStore trait      [session]
│   │   ├── info.rs             # 会话信息查询            [session]
│   │   ├── mutations.rs        # 会话变更（重命名等）     [session]
│   │   ├── import.rs           # 会话导入                [session]
│   │   └── summary.rs          # fold_session_summary    [session]
│   └── internal/
│       ├── mod.rs              # pub(crate) 模块声明
│       ├── query_engine.rs     # QueryEngine             [core → session]
│       ├── message_parser.rs   # fn parse_message()      [core]
│       ├── mirror.rs           # MirrorBatcher           [session]
│       ├── session_resume.rs   # 会话恢复物化            [session]
│       └── transport/
│           ├── mod.rs          # Transport trait         [core]
│           └── subprocess.rs   # SubprocessCLITransport  [core]
└── tests/
    ├── integration.rs          # MockTransport 集成测试
    └── conformance.rs          # SessionStore 一致性测试  [session]
```

---

## 2. Phase 1：v1.0 Core（feature = `core`，默认）

**目标**：可编译的 crate，能端到端跑通一次性查询（需真实 CLI）。产出最小可用产品（MVP）。

### 2.1 实现步骤

#### Step 1.1：Cargo 脚手架 + 类型层

**文件**：
- `Cargo.toml` — `[package]`、`[dependencies]`、`[features]`（`core` = default，`tools`/`session`/`enterprise` 声明但不实现）
- `src/lib.rs` — 模块声明 + `#[cfg(feature = "core")]` re-export
- `src/types.rs` — spec §3.1 中所有枚举（PermissionMode、EffortLevel、EffortOrLevel、SettingSource、SdkBeta、PermissionUpdateDestination、PermissionBehavior、HookEvent、McpServerConnectionStatus、ServerToolName、AssistantMessageError、TaskNotificationStatus、TaskUpdatedStatus、RateLimitStatus、RateLimitType、SessionStoreFlushMode、PermissionDecision、ThinkingDisplay、PermissionUpdateType、ThinkingConfig、CompactTrigger）。全部带正确的 `#[serde(rename_all)]`。
- `src/error.rs` — `ClaudeSdkError`（5 variants）+ `ConfigError`
- `src/message.rs` — spec §3.2–§3.4 所有消息类型。全部带 `#[serde(rename_all = "camelCase")]`。
- `src/control.rs` — spec §3.11 控制协议类型：`SdkControlRequest`、`SdkControlResponse`、`ControlResponsePayload`（success/error）。core 范围的 `ControlRequestPayload` 变体（`Initialize`、`Interrupt`）；其余变体（`CanUseTool`/`SetPermissionMode`/`HookCallback`/`McpMessage`/`RewindFiles`/`McpReconnect`/`McpToggle`/`StopTask`/`SetModel`）在后续 Phase 逐步添加。注意控制协议的 `request_id` 等字段为 snake_case（不带 `rename_all`，仅 `type` 字段显式 rename）。
- `src/types.rs` 额外包含 spec §3.10 的输入包装类型（`SystemPromptInput`、`SystemPromptConfig`、`ToolsInput`、`ToolsConfig`、`McpServersInput`、`SkillsInput`）——这些类型不参与 CLI 序列化，是 builder 方法的参数类型，提供 `From<String>`/`From<&str>`/`From<Config>` 等转换。

**验证**：`cargo check` 通过；serde 往返测试

#### Step 1.2：Transport trait + SubprocessCLITransport

**文件**：`src/internal/{mod,transport/{mod,subprocess}}.rs`

**关键实现点**（复刻 Python `subprocess_cli.py`）：

1. **CLI 发现** — `cli_path` 选项 → 捆绑 CLI → `PATH` → 硬编码备用路径。找不到抛 `NotFound`。
2. **Flag 构建** — 固定 `--output-format stream-json --verbose --input-format stream-json`。v1.0 conditional flags：`--model`、`--fallback-model`、`--system-prompt`/`--system-prompt-file`、`--max-turns`、`--max-budget-usd`、`--allowedTools`、`--disallowedTools`、`--tools`、`--permission-mode`、`--resume`、`--continue`、`--session-id`、`--setting-sources=<c>`、`--add-dir`、`--effort`、`--max-thinking-tokens`、`--thinking`、`--include-partial-messages`、`--extra-args`。
3. **Env** — 继承环境变量，过滤 `CLAUDECODE`，设 `CLAUDE_CODE_ENTRYPOINT=sdk-rs`。
4. **进程启动** — `tokio::process::Command`，stdin/stdout 管道。`Drop` + 进程组做孤儿防护。
5. **JSONL 写入** — `write(data: &str)` 在 `tokio::sync::Mutex` 下写入。`end_input()` 关闭 stdin。
6. **JSONL 读取** — `read_messages()` 返回 `Pin<Box<dyn Stream>>`。逐行读 stdout，跳过非 `{` 行，累积到 1MB 缓冲区。非零退出码 → `ProcessError`。
7. **关闭** — 3 阶段：关闭 stdin → 等待 5s → SIGTERM → 等待 5s → SIGKILL。

**验证**：CLI flag 构建的单元测试

#### Step 1.3：MessageParser

**文件**：`src/internal/message_parser.rs`

**关键实现点**（复刻 Python `message_parser.py`）：
- 按 `data["type"]` 分发：`user` → `UserMessage`、`assistant` → `AssistantMessage`、`system` → 按 `subtype` 进一步分发（`task_started` → `TaskStartedMessage`、`task_progress` → `TaskProgressMessage`、`task_notification` → `TaskNotificationMessage`、`task_updated` → `TaskUpdatedMessage`、`mirror_error` → `MirrorErrorMessage`、`hook_started`/`hook_response` → `HookEventMessage`、default → 泛型 `SystemMessage`）、`result` → `ResultMessage`、`stream_event` → `StreamEvent`、`rate_limit_event` → `RateLimitEvent`
- 注意：`task_updated` 是后台任务状态变更的关键消息——spec 警告后台任务可能仅通过此消息完成而不发送 `task_notification`。必须实现。
- 未知 `type` → `None`（前向兼容）；缺失必填字段 → `MessageParseError`

**验证**：单元测试（每种已知 type + 未知 type）

#### Step 1.4：QueryEngine（控制协议引擎）

**文件**：`src/internal/query_engine.rs`

**关键实现点**（复刻 Python `query.py`）：

1. **状态**：`transport`、`HashMap<String, oneshot::Sender>`（Mutex）、`mpsc::channel(100)`、`JoinHandle`、`CancellationToken`
2. **`start()`** — `tokio::spawn` 读循环：`control_response` → oneshot 配对；`control_request` → v1.0 返回 error；其他 → 经 MessageParser 发送到 mpsc
3. **`initialize()`** — 发送 `{"subtype":"initialize","hooks":null}`，等待 60s
4. **`_send_control_request()`** — request_id 配对 + oneshot 等待 + 超时清理
5. **`receive_messages()`** — 返回 `impl Stream`，从 mpsc 消费
6. **`close()`** — 取消 read_task、关闭 transport

**风险点**：oneshot + HashMap 并发安全；`last_error_result_text` 逻辑

#### Step 1.5：`query()` 函数

**文件**：`src/query.rs`

**关键实现点**：
- 不是 `async fn` → 立即返回 `impl Stream`，连接延后到首次 poll
- 内部状态机：`Unstarted` → `Connecting` → `Streaming` → `Closed`
- 首次 poll：`connect()` → `start()` + `initialize()` → 写 prompt → `end_input()` → 消费消息
- 流结束时 → `close()`

**风险点**：惰性连接（需要 `pin_project` 派生状态机）

#### Step 1.6：`ClaudeSDKClient`（v1.0 基础 5 方法）

**文件**：`src/client.rs`

**方法**：`new`、`connect`、`query`（发送后续查询）、`receive_response`（ResultMessage 终止）、`disconnect`、`Drop`（CancellationToken 安全网）

#### Step 1.7：MockTransport + 集成测试

**文件**：`tests/integration.rs`

**设计**（复刻 Python `create_mock_transport()`）：
- `MockTransport` 实现 `Transport` trait，预置消息队列 + 写出消息捕获
- `read_messages()` 自动响应 `initialize` 控制请求

**测试用例**：基础流程、连接失败、JSON 解析失败、生命周期、未知 type 跳过、各消息类型解析、Drop 清理

#### Step 1.8：`ClaudeAgentOptions` Builder（v1.0 字段）

**文件**：`src/options.rs`

**v1.0 字段**：`model`、`fallback_model`、`system_prompt`、`max_turns`、`cwd`、`cli_path`、`max_budget_usd`、`tools`、`allowed_tools`、`disallowed_tools`、`permission_mode`、`session_id`、`resume`、`continue_conversation`、`add_dirs`、`env`、`setting_sources`、`effort`、`thinking`、`include_partial_messages`

**`build()`**：配置冲突检测，返回 `Result<ClaudeAgentOptions, ConfigError>`。

**全版本 Builder 选项分配**（对照 spec §4.5）：

| 选项 | Phase | 说明 |
|------|-------|------|
| `model` | 1 | 模型选择 |
| `fallback_model` | 1 | 备选模型 |
| `system_prompt` | 1 | 系统提示词（接受 `SystemPromptInput`） |
| `max_turns` | 1 | 最大轮次 |
| `cwd` | 1 | 工作目录 |
| `cli_path` | 1 | CLI 可执行文件路径 |
| `max_budget_usd` | 1 | 预算限制（USD） |
| `tools` | 1 | 工具集配置（接受 `ToolsInput`） |
| `allowed_tools` | 1 | 自动批准的工具列表 |
| `disallowed_tools` | 1 | 禁止的工具列表 |
| `permission_mode` | 1 | 权限模式 |
| `session_id` | 1 | 指定会话 ID |
| `resume` | 1 | 恢复指定会话 |
| `continue_conversation` | 1 | 继续最近会话 |
| `add_dirs` | 1 | 额外目录访问权限 |
| `env` | 1 | 环境变量 |
| `setting_sources` | 1 | 设置来源 |
| `effort` | 1 | 推理努力级别 |
| `thinking` | 1 | 思考配置 |
| `include_partial_messages` | 1 | 部分消息流 |
| `max_buffer_size` | 1 | stdout 缓冲区大小上限（Transport 层需要） |
| `load_timeout_ms` | 1 | 加载超时（Transport 层需要） |
| `extra_args` | 1 | 额外 CLI 参数 |
| `can_use_tool` | 2 | 权限回调 |
| `mcp_servers` | 2 | MCP 服务器配置（接受 `McpServersInput`） |
| `strict_mcp_config` | 2 | 严格 MCP 配置 |
| `agents` | 2 | 代理定义 |
| `hooks` | 2 | 钩子配置 |
| `include_hook_events` | 2 | 钩子事件消息 |
| `user` | 2 | 用户标识 |
| `fork_session` | 3 | 会话分叉 |
| `enable_file_checkpointing` | 3 | 文件检查点 |
| `session_store` | 3 | 外部会话存储 |
| `session_store_flush` | 3 | 存储刷新策略 |
| `set_model` | 3 | 运行时切换模型（客户端方法） |
| `sandbox` | 4 | 沙箱设置 |
| `task_budget` | 4 | 任务预算 |
| `output_format` | 4 | 结构化输出 |
| `plugins` | 4 | 插件配置 |
| `skills` | 4 | 技能配置 |
| `betas` | 4 | Beta 功能 |
| `stderr` | 4 | 错误输出回调 |
| `settings` | 4 | 额外设置文件 |

---

## 3. Phase 2：v1.1 Tools（feature = `tools`，依赖 `core`）

**目标**：自定义工具、权限控制、钩子系统、MCP 集成、代理定义

### 3.1 新增 API

| API | 说明 |
|-----|------|
| `ClaudeSDKClient::interrupt` | 发送中断信号 |
| `ClaudeSDKClient::set_permission_mode` | 运行时切换权限模式 |
| `ClaudeSDKClient::reconnect_mcp_server` | 重连 MCP 服务器 |
| `ClaudeSDKClient::toggle_mcp_server` | 启用/禁用 MCP 服务器 |
| `ClaudeSDKClient::get_mcp_status` | 查询 MCP 服务器状态 |
| `CanUseTool` | 权限回调类型 |
| `HookMatcher` + `HookCallback` | 钩子匹配器 + 回调 |
| `McpServerConfig` | MCP 服务器配置（stdio/sse/http/sdk） |
| `SdkMcpTool` + `create_sdk_mcp_server` | 进程内 MCP 工具 |
| `AgentDefinition` | 代理定义 |

### 3.2 实现步骤

#### Step 2.1：权限回调（`src/permission.rs`）

**关键实现点**：
- `CanUseTool` 类型定义（`Arc<dyn Fn(String, Value, ToolPermissionContext) -> Pin<Box<dyn Future<Output = PermissionResult>>>>`）
- `QueryEngine` 扩展：`control_request` 路由中处理 `can_use_tool` 子类型 → 调用用户回调 → 构造 `PermissionResult` JSON 响应
- `ClaudeAgentOptions` 扩展：添加 `can_use_tool` 字段
- CLI flag：`--permission-prompt-tool stdio`（有 `can_use_tool` 时自动设置）

#### Step 2.2：钩子系统（`src/hooks.rs`）

**关键实现点**：
- `HookCallback` 类型定义（`Arc<dyn Fn(HookInput, Option<String>, HookContext) -> Pin<Box<dyn Future<Output = HookJsonOutput>>>>`）
- `HookMatcher` 结构体（matcher 模式 + 回调列表 + 超时）
- `QueryEngine` 扩展：`initialize()` 发送 hooks 配置；`control_request` 路由中处理 `hook_callback` → 查回调表 → 调用 → 返回 JSON
- `ClaudeAgentOptions` 扩展：添加 `hooks` 字段（`HashMap<HookEvent, Vec<HookMatcher>>`）和 `include_hook_events()` 方法（启用 `--include-hook-events` flag，CLI 才会发出 `HookEventMessage`）

#### Step 2.3：MCP（`src/mcp.rs`）

**关键实现点**：
- `McpServerConfig` 枚举（stdio/sse/http/sdk）+ `SdkMcpTool` 结构体 + `create_sdk_mcp_server()` 函数
- `SdkMcpServerHandle` 内部结构
- `QueryEngine` 扩展：`control_request` 路由中处理 `mcp_message` → JSONRPC 路由（`initialize`/`tools/list`/`tools/call`）
- `ClaudeAgentOptions` 扩展：添加 `mcp_servers`、`strict_mcp_config` 字段
- CLI flag：`--mcp-config` JSON 序列化（strip SDK server `instance` 字段）
- 运行时控制方法：`reconnect_mcp_server`、`toggle_mcp_server`、`get_mcp_status`

#### Step 2.4：代理定义（`src/types.rs` 扩展）

**关键实现点**：
- `AgentDefinition` 结构体（已在 spec §3.10 定义）
- `QueryEngine` 扩展：`initialize()` 发送 `agents` 配置
- `ClaudeAgentOptions` 扩展：添加 `agents` 字段

#### Step 2.5：运行时控制方法（`src/client.rs` 扩展）

**关键实现点**：
- `interrupt()` — 发送 `{"subtype":"interrupt"}` 控制请求
- `set_permission_mode()` — 发送 `{"subtype":"set_permission_mode","mode":...}` 控制请求
- `reconnect_mcp_server()` / `toggle_mcp_server()` / `get_mcp_status()` — 发送对应控制请求
- **`src/control.rs` 扩展**：向 `ControlRequestPayload` 添加 Phase 2 变体——`CanUseTool`（Step 2.1）、`HookCallback`（Step 2.2）、`McpMessage`/`McpReconnect`/`McpToggle`/`McpStatus`（Step 2.3，`McpStatus` 用于 `get_mcp_status()`，无附加字段）、`SetPermissionMode`。注意 `McpReconnect`/`McpToggle` 的 `server_name` 字段需显式 `#[serde(rename = "serverName")]`。

#### Step 2.6：测试扩展

**新增测试**：
- MockTransport 模拟 `can_use_tool` 控制请求 → 验证 Allow/Deny 响应
- MockTransport 模拟 `hook_callback` 控制请求 → 验证回调调用和输出
- MockTransport 模拟 `mcp_message` 请求 → 验证 JSONRPC 路由
- CLI flag 构建测试扩展（`--mcp-config`、`--permission-prompt-tool`）

---

## 4. Phase 3：v1.2 Session（feature = `session`，依赖 `tools`）

**目标**：会话管理、外部存储适配器、高级控制方法、MirrorBatcher

### 4.1 新增 API

| API | 说明 |
|-----|------|
| `ClaudeSDKClient::set_model` | 运行时切换模型 |
| `ClaudeSDKClient::rewind_files` | 回滚文件到指定消息 |
| `ClaudeSDKClient::stop_task` | 停止后台任务 |
| `ClaudeSDKClient::get_context_usage` | 查询上下文使用情况 |
| `ClaudeSDKClient::get_server_info` | 服务端初始化信息 |
| `ClaudeSDKClient::split` | 拆分为 ClientReader/ClientWriter |
| `ClientReader` / `ClientWriter` | 并发读写句柄 |
| `SessionStore` trait | 外部存储适配器（append/load/list_sessions/delete/list_subkeys） |
| `InMemorySessionStore` | 内存参考实现 |
| `list_sessions` / `get_session_info` / `get_session_messages` | 本地会话查询 |
| `fork_session` / `rename_session` / `tag_session` / `delete_session` | 会话变更 |
| `import_session_to_store` / `list_sessions_from_store` | 存储导入/查询 |
| `fold_session_summary` / `project_key_for_directory` | 摘要推导 / 目录规范化 |

### 4.2 实现步骤

#### Step 3.1：SessionStore trait + InMemorySessionStore（`src/session/store.rs`）

**关键实现点**：
- `SessionStore` trait（`#[async_trait]`）：`append`/`load`（必需）；`list_sessions`/`list_session_summaries`/`delete`/`list_subkeys`（可选，默认返回 `Err(NotImplemented)`）
- `StoreError` enum（NotImplemented/Io/Other）
- `InMemorySessionStore`：`HashMap<SessionKey, Vec<SessionStoreEntry>>`，`RwLock` 保护

#### Step 3.2：MirrorBatcher（`src/internal/mirror.rs`）

**关键实现点**（复刻 Python 中的 transcript mirror 逻辑）：
- 缓冲 `transcript_mirror` 帧
- 批量刷新：500 条 / 1 MiB / 每轮结束
- 失败重试：3 次，指数退避
- 通过 `MirrorErrorMessage` 回调上报错误
- `QueryEngine` 扩展：读循环中路由 `"transcript_mirror"` → 入队 MirrorBatcher

#### Step 3.3：会话管理 API（`src/session/mod.rs`、`info.rs`、`mutations.rs`、`import.rs`、`summary.rs`）

**关键实现点**：
- **本地文件系统**：`list_sessions`（head/tail 读 JSONL 元数据）、`get_session_info`、`get_session_messages`（分页）、`list_subagents`、`get_subagent_messages`
- **变更操作**：`rename_session`、`tag_session`、`delete_session`、`fork_session`（复制 JSONL 到新 key）
- **导入**：`import_session_to_store`（批量读本地 JSONL → 逐批调用 `SessionStore::append`）
- **摘要**：`fold_session_summary`（增量计算）、`project_key_for_directory`（cwd 规范化）

#### Step 3.4：会话恢复物化（`src/internal/session_resume.rs`）

**关键实现点**：
- 从 `SessionStore::load()` 加载记录
- 写入临时目录（`CLAUDE_CONFIG_DIR` 临时覆盖）
- 物化完成后传递给 CLI 子进程（通过 `--resume` 或 `--session-id`）

#### Step 3.5：高级控制方法（`src/client.rs` 扩展）

**关键实现点**：
- `set_model()` — 发送 `{"subtype":"set_model","model":...}` 控制请求
- `rewind_files()` — 发送 `{"subtype":"rewind_files","user_message_id":...}` 控制请求
- `stop_task()` — 发送 `{"subtype":"stop_task","task_id":...}` 控制请求
- `get_context_usage()` — 发送 `{"subtype":"get_context_usage"}` 控制请求
- `get_server_info()` — 发送 `{"subtype":"get_server_info"}` 控制请求
- `split()` — 创建 mpsc channel，拆分为 `ClientReader`（Stream）和 `ClientWriter`（发送方法）
- **`src/control.rs` 扩展**：向 `ControlRequestPayload` 添加 Phase 3 变体——`SetModel`（Step 3.5）、`RewindFiles`、`StopTask`、`GetContextUsage`、`GetServerInfo`（后两者用于查询，无附加字段）。所有查询型 subtype 通过现有 `ControlResponsePayload::Success::response` 返回结果。

#### Step 3.6：`ClaudeAgentOptions` Builder 扩展

**关键实现点**：
- `fork_session()` — 启用 `--fork-session` flag
- `enable_file_checkpointing()` — 启用 `--enable-file-checkpointing` flag，设置 `CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING=true`
- `session_store(store: Box<dyn SessionStore>)` — 设置外部存储适配器，启用 `--session-mirror` flag
- `session_store_flush(mode: SessionStoreFlushMode)` — 设置刷新策略（`Batched`/`Eager`）

#### Step 3.7：SessionStore 一致性测试（`tests/conformance.rs`）

**测试用例**（14 个）：
- append + load 往返、幂等性、load 不存在的键、list_sessions、delete 级联、list_subkeys、并发 append

**参考适配器**：内存（默认）、Redis、S3、PostgreSQL（文档示例，不实现）

---

## 5. Phase 4：v2.0 Enterprise（feature = `enterprise`，依赖 `session`）

**目标**：沙箱隔离、预算控制、结构化输出、插件系统

### 5.1 新增 API

| API | 说明 |
|-----|------|
| `SandboxSettings` | 沙箱隔离配置（网络限制、文件访问、命令白名单） |
| `TaskBudget` | 任务 Token 预算 |
| `output_format` | 结构化输出（JSON Schema） |
| `SdkPluginConfig` | 插件配置 |

### 5.2 实现步骤

#### Step 4.1：沙箱设置

**关键实现点**：
- `SandboxSettings` 结构体（已在 spec §3.10），包含 `SandboxNetworkConfig`、`SandboxIgnoreViolations`
- CLI flag：`--sandbox` 相关参数（从 `SandboxSettings` JSON 序列化）
- `ClaudeAgentOptions` 扩展：`sandbox` 字段

#### Step 4.2：预算控制

**关键实现点**：
- `TaskBudget` 结构体（`total: u64`）
- CLI flag：`--task-budget <total>`
- `ClaudeAgentOptions` 扩展：`task_budget` 字段

#### Step 4.3：结构化输出

**关键实现点**：
- `output_format` 字段（`serde_json::Value`，JSON Schema 格式）
- CLI flag：`--json-schema <json>`
- `ClaudeAgentOptions` 扩展：`output_format` 字段

#### Step 4.4：插件系统

**关键实现点**：
- `SdkPluginConfig` 结构体（`type: "local"`，`path: String`）
- CLI flag：`--plugin-dir <path>`（每个插件一条）
- `ClaudeAgentOptions` 扩展：`plugins` 字段

#### Step 4.5：技能 / Beta / stderr / 设置文件

**关键实现点**（覆盖 Builder 分配表中归到 Phase 4 的剩余选项）：
- `skills()` — CLI flag：技能列表用 `--skill <name>`（每个一条）或 `--all-skills`；接受 `SkillsInput`（`List(Vec<String>)` / `Json(Value)`）
- `betas()` — CLI flag：`--betas <comma>`（接受 `Vec<SdkBeta>`）
- `stderr(callback)` — Transport 层管道子进程 stderr（仅当此回调存在时），逐行调用 `Arc<dyn Fn(&str) + Send + Sync>`
- `settings(path)` — CLI flag：`--settings <path>`（额外设置 JSON 文件）
- `ClaudeAgentOptions` 扩展：`skills`、`betas`、`stderr`、`settings` 字段

---

## 6. 验证清单（全版本）

### 6.1 代码质量

- [ ] `cargo check` 通过（所有 feature 组合）
- [ ] `cargo test` 通过（单元 + 集成 + 一致性）
- [ ] `cargo clippy --all-features` 无警告
- [ ] `cargo fmt` 格式化

### 6.2 正确性

- [ ] 所有 serde 边界有正确的 `rename_all`（对照 spec 已验证的注解表）
- [ ] MockTransport 集成测试覆盖完整 `query()` 和 `ClaudeSDKClient` 生命周期
- [ ] 权限回调 allow/deny 响应正确（`can_use_tool` 控制请求）
- [ ] 钩子回调触发 + 输出正确（`hook_callback` 控制请求）
- [ ] MCP 进程内工具 JSONRPC 路由正确（`initialize`/`tools/list`/`tools/call`）
- [ ] SessionStore 一致性测试全部通过
- [ ] 错误传播路径正确（Connection → 终止流、JsonDecode → 跳过行、未知 type → 跳过消息）

### 6.3 安全

- [ ] 子进程关闭不残留僵尸进程（Drop 安全网 + 进程组）
- [ ] 权限回调超时不阻塞会话（CLI 侧处理）
- [ ] 外部存储故障不影响当前对话（MirrorBatcher 非致命错误上报）
- [ ] 沙箱设置正确传递给 CLI（v2.0）

### 6.4 性能

- [ ] JSONL 读取缓冲区 1MB 上限，防止 OOM
- [ ] MirrorBatcher 批量刷新（500 条/1 MiB），避免逐条 I/O
- [ ] mpsc channel 容量 100，防止消息积压
- [ ] 会话恢复物化仅在非 `resume`/`continue` 时跳过

### 6.5 E2E（需真实 CLI + API Key）

- [ ] 基础查询：发送 prompt，收到文本响应
- [ ] 工具调用：Claude 使用工具并返回结果
- [ ] 钩子触发：PreToolUse 拦截并修改行为
- [ ] 权限回调：can_use_tool 正确触发和响应
- [ ] 结构化输出：output_format 返回 JSON
- [ ] 动态控制：运行时切换权限模式和模型
- [ ] 部分消息：StreamEvent 正确流式传输

**成本控制**：使用 `max_turns=1`，预估全套 E2E < $0.10。