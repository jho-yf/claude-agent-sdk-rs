# CLAUDE.md — Claude Agent SDK (Rust)

## Project Overview

Rust SDK for Claude Code CLI — provides programmatic access to Claude's agentic capabilities via subprocess communication. This is a **library crate** (`claude-agent-sdk`) that wraps the Claude Code CLI's stream-json protocol.

**Reference implementation:** `vendors/claude-agent-sdk-python/` (Python SDK, git submodule)

## Architecture

### Layered Design

```
┌─────────────────────────────────────────────┐
│  Public API (lib.rs re-exports)             │
│  query(), ClaudeSDKClient, Message types    │
├─────────────────────────────────────────────┤
│  Client Layer (client.rs, query.rs)         │
│  Lifecycle management, Stream impl          │
├─────────────────────────────────────────────┤
│  Engine Layer (internal/query_engine.rs)    │
│  Control protocol, read/write loops         │
├─────────────────────────────────────────────┤
│  Transport Layer (internal/transport/)      │
│  Trait-based abstraction, subprocess impl   │
└─────────────────────────────────────────────┘
```

### Module Map

| Module | Visibility | Purpose |
|---|---|---|
| `lib.rs` | pub | Re-exports, feature-gated public API |
| `client.rs` | pub | `ClaudeSDKClient` — bidirectional interactive client |
| `query.rs` | pub | `query()` — one-shot stateless query, returns `QueryStream` |
| `message.rs` | pub | All message types: `Message`, `ContentBlock`, etc. |
| `types.rs` | pub | Domain enums & structs (permissions, hooks, MCP, etc.) |
| `options.rs` | pub | `ClaudeAgentOptions` + Builder pattern |
| `error.rs` | pub | `ClaudeSdkError`, `ConfigError` |
| `hooks.rs` | pub | Hook lifecycle types and callback signatures |
| `permission.rs` | pub | `CanUseTool` callback, `PermissionResult` |
| `control.rs` | pub | SDK ↔ CLI control protocol types |
| `mcp.rs` | pub | MCP server config, in-process tool types |
| `session/` | pub | Session management, `SessionStore` trait (`SessionStore` re-export gated by `session` feature) |
| `internal/` | `pub` + `#[doc(hidden)]` | Engine, transport, message parser (not public API) |

### Feature Flags

```toml
[features]
default = ["core"]
core = []                           # Basic query/client
tools = ["core"]                    # Hooks, permissions, MCP, agents, user
session = ["tools"]                 # Session store, fork, checkpointing
enterprise = ["session"]            # Sandbox, plugins, skills, betas, task budget, output format, stderr, settings
```

Each feature gate unlocks additional builder methods on `ClaudeAgentOptions` and feature-gated type re-exports in `lib.rs` (marked with `#[cfg(feature = "...")]`).

### Two Entry Points

1. **`query()` — Stateless one-shot** (query.rs)
   - Returns `QueryStream` immediately (not async)
   - Lazy: connection deferred to first `poll_next()`
   - State machine: `Unstarted → Connecting → Streaming → Closed`

2. **`ClaudeSDKClient` — Stateful interactive** (client.rs)
   - `connect()` → `receive_messages()` / `receive_response()` → `query()` → `disconnect()`
   - Supports interrupt, multi-turn conversations

## Coding Conventions

### Rust Style

- **Edition 2021**, MSRV 1.80
- Use `impl Into<String>` / `impl Into<PathBuf>` for builder parameters (ergonomic conversions)
- Match serde field naming to the specific Claude Code wire protocol:
  - message and control protocols are mostly snake_case
  - hook inputs/outputs use camelCase for most payload fields
  - use per-field `#[serde(rename = "...")]` / `#[serde(alias = "...")]` for protocol exceptions such as `modelUsage`, `resetsAt`, and `serverName`
- Use `#[serde(skip_serializing_if = "Option::is_none")]` for all optional fields
- Use `#[serde(tag = "type")]`, `#[serde(tag = "subtype")]`, or protocol-specific discriminators such as `#[serde(tag = "hook_event_name")]` for discriminated unions
- Prefer `#[serde(untagged)]` for sum types that don't have a discriminator field

### Error Handling

- **Top-level:** `ClaudeSdkError` (thiserror-derived) with variants: `Connection`, `NotFound`, `Process`, `JsonDecode`, `MessageParse`
- **Config:** `ConfigError` for builder validation (`Conflict`, `InvalidValue`)
- **Session:** `SessionError` with variants `NotFound`, `InvalidData`, `Io`, `Store`
- **Pattern:** Use `?` operator throughout; convert with `.map_err()` where needed
- **Logging:** Use `tracing` crate — `tracing::info!`, `tracing::warn!`, `tracing::debug!`
- Never panic in library code. `unwrap()` / `expect()` are allowed only when a local state-machine invariant makes failure impossible; otherwise return an error. Tests may use `unwrap()` freely.
- Transport `Drop` impl is a safety net (kills child process) — not a substitute for explicit `close()`

### Concurrency Model

- **Runtime:** Tokio multi-threaded (`rt-multi-thread`)
- **Channels:** `tokio::sync::mpsc` for message passing (engine → consumer)
- **Cancellation:** `tokio_util::sync::CancellationToken` for graceful shutdown
- **Locking:** `tokio::sync::Mutex` for async contexts, `std::sync::Mutex` for sync (e.g., MockTransport)
- **Background tasks:** `tokio::spawn` for read/write loops in QueryEngine
- **Write safety:** `Mutex<()>` write lock in SubprocessCLITransport to serialize stdin writes

### Builder Pattern

`ClaudeAgentOptions::builder()` returns `ClaudeAgentOptionsBuilder`. Each method consumes and returns `self`. Terminal `.build()` validates and returns `Result<ClaudeAgentOptions, ConfigError>`.

```rust
let options = ClaudeAgentOptions::builder()
    .model("claude-sonnet-4-6")
    .max_turns(10)
    .permission_mode(PermissionMode::AcceptEdits)
    .build()?;
```

Feature-gated builder methods are behind `#[cfg(feature = "...")]`.

### Transport Abstraction

```rust
#[async_trait]
pub trait Transport: Send + Sync {
    async fn connect(&mut self) -> Result<(), ClaudeSdkError>;
    async fn write(&mut self, data: &str) -> Result<(), ClaudeSdkError>;
    fn read_messages(&mut self) -> Pin<Box<dyn Stream<Item = Result<serde_json::Value, ClaudeSdkError>> + Send>>;
    async fn close(&mut self) -> Result<(), ClaudeSdkError>;
    fn is_ready(&self) -> bool;
    async fn end_input(&mut self) -> Result<(), ClaudeSdkError>;
}
```

Default: `SubprocessCLITransport`. Inject custom transport via `query()`'s third parameter or for testing.

### Message Parsing

`internal::message_parser::parse_message()` dispatches on `"type"` field. Unknown types return `Ok(None)` for forward compatibility. Known types with missing fields return `Err`.

### Stream Types

- `MessageStream` — yields all messages, no auto-termination
- `ResponseStream` — yields messages until `ResultMessage`, then terminates
- `QueryStream` — state machine stream from `query()`, auto-terminates on `ResultMessage`

All implement `futures::Stream<Item = Result<Message, ClaudeSdkError>>`.

### Callback Types

Callbacks use `Arc<dyn Fn(...) -> Pin<Box<dyn Future<Output = T> + Send>> + Send + Sync>`:

- `CanUseTool` — permission callback type (type always available; builder method gated by tools feature)
- `HookCallback` — lifecycle hook callback type (type always available; builder method gated by tools feature)
- `StderrCallback` — `Arc<dyn Fn(&str) + Send + Sync>` (type always available; builder method gated by enterprise feature)

## Testing

### Test Structure

- `tests/common/` — Shared test utilities: `MockTransport` and message factory helpers
- `tests/integration.rs` — MockTransport-based unit/integration tests (no CLI dependency)
- `tests/conformance.rs` — SessionStore trait conformance tests (gated behind `session` feature)
- `tests/e2e.rs` — End-to-end flow tests using MockTransport (no CLI dependency)
- `tests/e2e_live.rs` — Live API tests requiring CLI and credentials (ignored by default)
- `examples/` — Runnable examples

### MockTransport Pattern

Tests use `MockTransport` implementing `Transport` trait. It:
- Stores messages in `Arc<Mutex<VecDeque<serde_json::Value>>>`
- Captures written messages for assertion
- Auto-responds to `control_request` with `control_response`

### Running Tests

```bash
cargo test                           # Unit + integration + MockTransport E2E tests
cargo test --features tools          # Include tools feature tests
cargo test --features session        # Include session tests
cargo test --features "tools,session,enterprise"  # Full feature set
```

## Key Dependencies

| Crate | Purpose |
|---|---|
| `tokio` | Async runtime (multi-threaded) |
| `serde` / `serde_json` | Serialization |
| `futures` | Stream trait, StreamExt |
| `thiserror` | Error derive macros |
| `async-trait` | Async trait support |
| `pin-project` | Safe pin projections for Stream impls |
| `tokio-util` | CancellationToken |
| `uuid` | Request IDs, session IDs |
| `tracing` | Structured logging |
| `libc` | Unix signal handling (SIGTERM/SIGKILL) |

## Common Patterns

### Adding a New Message Type

1. Add struct in `message.rs` with `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`
2. Add variant to `Message` enum with `#[serde(rename = "type_name")]`
3. Add match arm in `internal/message_parser.rs`
4. Add re-export in `lib.rs`

### Adding a New Control Request

1. Add variant to `ControlRequestPayload` in `control.rs`
2. Handle in `QueryEngine::handle_cli_control_request()` if CLI-initiated
3. Add send method in `QueryEngine` if SDK-initiated

### Adding a New Builder Option

1. Add field to `ClaudeAgentOptions` in `options.rs`
2. Add builder method to `ClaudeAgentOptionsBuilder` (with `#[cfg(feature = "...")]` if needed)
3. Handle in `SubprocessCLITransport::build_args()` to pass to CLI
4. Handle in `QueryEngine` if it affects runtime behavior

## Anti-Patterns to Avoid

- **Don't** use `unwrap()` or `expect()` in library code unless a local state-machine invariant makes failure impossible (tests are fine)
- **Don't** expose new internals as documented public API; keep implementation details under `internal/` and `#[doc(hidden)]` unless intentionally surfaced for tests/custom transports
- **Don't** break the Transport trait contract — it enables testing
- **Don't** use blocking I/O in async code — use `tokio::fs`, `tokio::process`, etc.
- **Don't** store `String` where `&str` or `Cow<str>` would suffice in hot paths (but favor clarity)
- **Don't** add dependencies without justification — the dep tree is intentionally lean
- **Don't** use `serde_json::Value` in public API types when a concrete type is known

## References

- [Python SDK (reference implementation)](vendors/claude-agent-sdk-python/)
- [Spec: PRD](specs/001-claude-agent-sdk-prd.md)
- [Spec: Rust Spec](specs/002-claude-agent-sdk-rust-spec.md)
- [Spec: Implementation Plan](specs/003-claude-agent-sdk-rust-plan.md)
