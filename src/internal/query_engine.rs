use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{mpsc, oneshot, Mutex};
use tokio_util::sync::CancellationToken;

use crate::control::{
    ControlRequestPayload, ControlResponsePayload, SdkControlRequest, SdkControlResponse,
};
use crate::error::ClaudeSdkError;
use crate::internal::message_parser;
use crate::internal::transport::Transport;
use crate::message::Message;

#[cfg(feature = "tools")]
use crate::hooks::{HookContext, HookInput, HookJsonOutput, HookMatcher};
#[cfg(feature = "tools")]
use crate::permission::{CanUseTool, ToolPermissionContext};
#[cfg(feature = "tools")]
use crate::types::HookEvent;

/// Query engine. Manages the control protocol between SDK and CLI.
pub struct QueryEngine {
    pub(crate) transport: Box<dyn Transport>,
    pending_requests: Arc<Mutex<HashMap<String, oneshot::Sender<serde_json::Value>>>>,
    message_tx: mpsc::Sender<Result<Message, ClaudeSdkError>>,
    message_rx: Option<mpsc::Receiver<Result<Message, ClaudeSdkError>>>,
    /// Channel for CLI-initiated control responses to be written back to transport.
    cli_response_tx: mpsc::Sender<(String, serde_json::Value)>,
    cli_response_rx: Option<mpsc::Receiver<(String, serde_json::Value)>>,
    read_task: Option<tokio::task::JoinHandle<()>>,
    write_task: Option<tokio::task::JoinHandle<()>>,
    cancel_token: CancellationToken,

    // Phase 2: tools feature
    #[cfg(feature = "tools")]
    can_use_tool: Option<CanUseTool>,
    #[cfg(feature = "tools")]
    hooks: HashMap<HookEvent, Vec<HookMatcher>>,
    #[cfg(feature = "tools")]
    agents: Option<serde_json::Value>,
}

impl QueryEngine {
    pub fn new(transport: Box<dyn Transport>) -> Self {
        let (msg_tx, msg_rx) = mpsc::channel(100);
        let (cli_tx, cli_rx) = mpsc::channel(100);
        Self {
            transport,
            pending_requests: Arc::new(Mutex::new(HashMap::new())),
            message_tx: msg_tx,
            message_rx: Some(msg_rx),
            cli_response_tx: cli_tx,
            cli_response_rx: Some(cli_rx),
            read_task: None,
            write_task: None,
            cancel_token: CancellationToken::new(),
            #[cfg(feature = "tools")]
            can_use_tool: None,
            #[cfg(feature = "tools")]
            hooks: HashMap::new(),
            #[cfg(feature = "tools")]
            agents: None,
        }
    }

    /// Set the permission callback.
    #[cfg(feature = "tools")]
    pub fn set_can_use_tool(&mut self, callback: CanUseTool) {
        self.can_use_tool = Some(callback);
    }

    /// Set hooks configuration.
    #[cfg(feature = "tools")]
    pub fn set_hooks(&mut self, hooks: HashMap<HookEvent, Vec<HookMatcher>>) {
        self.hooks = hooks;
    }

    /// Set agents configuration.
    #[cfg(feature = "tools")]
    pub fn set_agents(&mut self, agents: serde_json::Value) {
        self.agents = Some(agents);
    }

    /// Start the read loop and write task. Spawns background tasks.
    pub async fn start(&mut self) -> Result<(), ClaudeSdkError> {
        let mut stream = self.transport.read_messages();
        let pending = self.pending_requests.clone();
        let tx = self.message_tx.clone();
        let cancel = self.cancel_token.clone();
        let cli_response_tx = self.cli_response_tx.clone();

        #[cfg(feature = "tools")]
        let can_use_tool = self.can_use_tool.clone();
        #[cfg(feature = "tools")]
        let hooks = self.hooks.clone();

        // Read loop: reads from transport and dispatches messages
        let read_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        tracing::debug!("QueryEngine read loop cancelled");
                        break;
                    }
                    msg = futures::StreamExt::next(&mut stream) => {
                        match msg {
                            Some(Ok(json)) => {
                                // Check if this is a control response
                                if let Some(type_str) = json.get("type").and_then(|v| v.as_str()) {
                                    if type_str == "control_response" {
                                        match serde_json::from_value::<SdkControlResponse>(json) {
                                            Ok(resp) => {
                                                let request_id = match &resp.response {
                                                    ControlResponsePayload::Success { request_id, .. } => request_id.clone(),
                                                    ControlResponsePayload::Error { request_id, .. } => request_id.clone(),
                                                };
                                                let mut pending_guard = pending.lock().await;
                                                if let Some(sender) = pending_guard.remove(&request_id) {
                                                    let value = serde_json::to_value(&resp.response).unwrap_or_default();
                                                    let _ = sender.send(value);
                                                }
                                            }
                                            Err(e) => {
                                                tracing::warn!("Failed to parse control response: {e}");
                                            }
                                        }
                                        continue;
                                    }

                                    // Check if this is a control request from CLI
                                    if type_str == "control_request" {
                                        #[cfg(feature = "tools")]
                                        {
                                            Self::handle_cli_control_request(
                                                &json,
                                                &cli_response_tx,
                                                &can_use_tool,
                                                &hooks,
                                            ).await;
                                        }
                                        #[cfg(not(feature = "tools"))]
                                        {
                                            tracing::debug!("Received control request from CLI (tools feature disabled)");
                                        }
                                        continue;
                                    }
                                }

                                // Regular message: parse and send to consumer
                                match message_parser::parse_message(&json) {
                                    Ok(Some(msg)) => {
                                        if tx.send(Ok(msg)).await.is_err() {
                                            break; // Receiver dropped
                                        }
                                    }
                                    Ok(None) => {
                                        // Unknown message type, skip
                                        tracing::debug!("Skipped unknown message type");
                                    }
                                    Err(e) => {
                                        // Parse error: send as error but continue
                                        tracing::warn!("Message parse error: {e}");
                                        if tx.send(Err(e)).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                            Some(Err(e)) => {
                                // Transport error
                                let _ = tx.send(Err(e)).await;
                                break;
                            }
                            None => {
                                // Stream ended (EOF)
                                break;
                            }
                        }
                    }
                }
            }
        });

        self.read_task = Some(read_handle);

        // Write task: writes CLI-initiated control responses back to transport
        let write_cancel = self.cancel_token.clone();
        let cli_response_rx = self.cli_response_rx.take().unwrap();

        // Write task: processes CLI-initiated control responses by writing them to transport
        let write_handle = tokio::spawn(async move {
            // CLI responses are processed by the main engine via process_cli_responses()
            // This task just keeps the rx alive until cancellation
            let _cli_response_rx = cli_response_rx;
            write_cancel.cancelled().await;
        });

        self.write_task = Some(write_handle);

        Ok(())
    }

    /// Handle a control request initiated by CLI (tools feature only).
    #[cfg(feature = "tools")]
    async fn handle_cli_control_request(
        json: &serde_json::Value,
        cli_response_tx: &mpsc::Sender<(String, serde_json::Value)>,
        can_use_tool: &Option<CanUseTool>,
        hooks: &HashMap<HookEvent, Vec<HookMatcher>>,
    ) {
        let request = match serde_json::from_value::<SdkControlRequest>(json.clone()) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("Failed to parse CLI control request: {e}");
                return;
            }
        };

        let response_value = match &request.request {
            ControlRequestPayload::CanUseTool {
                tool_name,
                input,
                tool_use_id,
                agent_id,
                blocked_path,
                decision_reason,
                title,
                display_name,
                description,
                permission_suggestions,
            } => {
                if let Some(ref callback) = can_use_tool {
                    let ctx = ToolPermissionContext {
                        signal: None,
                        suggestions: permission_suggestions
                            .as_ref()
                            .and_then(|s| {
                                serde_json::from_value(serde_json::Value::Array(s.clone())).ok()
                            })
                            .unwrap_or_default(),
                        tool_use_id: Some(tool_use_id.clone()),
                        agent_id: agent_id.clone(),
                        blocked_path: blocked_path.clone(),
                        decision_reason: decision_reason.clone(),
                        title: title.clone(),
                        display_name: display_name.clone(),
                        description: description.clone(),
                    };

                    let result = callback(tool_name.clone(), input.clone(), ctx).await;

                    match serde_json::to_value(&result) {
                        Ok(v) => v,
                        Err(e) => {
                            tracing::warn!("Failed to serialize permission result: {e}");
                            serde_json::json!({"behavior": "deny", "message": "Internal error"})
                        }
                    }
                } else {
                    // No callback set, allow by default
                    serde_json::json!({"behavior": "allow"})
                }
            }
            ControlRequestPayload::HookCallback {
                callback_id: _,
                input,
                tool_use_id,
            } => {
                // Find matching hook callback
                let hook_input: HookInput = match serde_json::from_value(input.clone()) {
                    Ok(h) => h,
                    Err(e) => {
                        tracing::warn!("Failed to parse hook input: {e}");
                        // Send error response back
                        let response = serde_json::json!({
                            "continue": true
                        });
                        let _ = cli_response_tx
                            .send((request.request_id.clone(), response))
                            .await;
                        return;
                    }
                };

                // Find a matching hook
                let hook_event = match &hook_input {
                    HookInput::PreToolUse(_) => HookEvent::PreToolUse,
                    HookInput::PostToolUse(_) => HookEvent::PostToolUse,
                    HookInput::PostToolUseFailure(_) => HookEvent::PostToolUseFailure,
                    HookInput::UserPromptSubmit(_) => HookEvent::UserPromptSubmit,
                    HookInput::Stop(_) => HookEvent::Stop,
                    HookInput::SubagentStop(_) => HookEvent::SubagentStop,
                    HookInput::PreCompact(_) => HookEvent::PreCompact,
                    HookInput::Notification(_) => HookEvent::Notification,
                    HookInput::SubagentStart(_) => HookEvent::SubagentStart,
                    HookInput::PermissionRequest(_) => HookEvent::PermissionRequest,
                };

                let matchers = hooks.get(&hook_event);
                let mut output = HookJsonOutput::Sync(crate::hooks::SyncHookOutput {
                    r#continue: Some(true),
                    ..Default::default()
                });

                if let Some(matchers) = matchers {
                    for matcher in matchers {
                        for hook_fn in &matcher.hooks {
                            let ctx = HookContext::default();
                            output = hook_fn(hook_input.clone(), tool_use_id.clone(), ctx).await;
                        }
                    }
                }

                match serde_json::to_value(&output) {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!("Failed to serialize hook output: {e}");
                        serde_json::json!({"continue": true})
                    }
                }
            }
            _ => {
                tracing::debug!("Unhandled CLI control request: {:?}", request.request);
                return;
            }
        };

        // Send response back via channel for writing to transport
        let _ = cli_response_tx
            .send((request.request_id.clone(), response_value))
            .await;
    }

    /// Process pending CLI responses by writing them to transport.
    /// This should be called periodically or after receiving messages.
    pub async fn process_cli_responses(&mut self) -> Result<(), ClaudeSdkError> {
        // Drain all pending CLI responses
        while let Ok((request_id, response_value)) =
            self.cli_response_rx.as_mut().unwrap().try_recv()
        {
            let response = SdkControlResponse {
                type_name: "control_response".into(),
                response: ControlResponsePayload::Success {
                    request_id,
                    response: Some(response_value),
                },
            };
            let json = serde_json::to_string(&response).map_err(|e| {
                ClaudeSdkError::Connection(format!("Failed to serialize CLI response: {e}"))
            })?;
            self.transport.write(&json).await?;
        }
        Ok(())
    }

    /// Send initialization handshake.
    pub async fn initialize(&mut self) -> Result<(), ClaudeSdkError> {
        let request_id = uuid::Uuid::new_v4().to_string();

        #[cfg(feature = "tools")]
        let hooks_json = if !self.hooks.is_empty() {
            // Serialize hooks config for CLI (only event names and matcher patterns, not callbacks)
            let mut hooks_map = serde_json::Map::new();
            for (event, matchers) in &self.hooks {
                let event_name = serde_json::to_string(event)
                    .unwrap_or_default()
                    .trim_matches('"')
                    .to_string();
                let matchers_json: Vec<serde_json::Value> = matchers
                    .iter()
                    .map(|m| {
                        serde_json::json!({
                            "matcher": m.matcher,
                            "timeout": m.timeout,
                        })
                    })
                    .collect();
                hooks_map.insert(event_name, serde_json::Value::Array(matchers_json));
            }
            Some(serde_json::Value::Object(hooks_map))
        } else {
            None
        };

        #[cfg(not(feature = "tools"))]
        let hooks_json = None;

        #[cfg(feature = "tools")]
        let agents_json = self.agents.clone();

        #[cfg(not(feature = "tools"))]
        let agents_json = None;

        let request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: request_id.clone(),
            request: ControlRequestPayload::Initialize {
                hooks: hooks_json,
                agents: agents_json,
            },
        };

        let json = serde_json::to_string(&request).map_err(|e| {
            ClaudeSdkError::Connection(format!("Failed to serialize initialize request: {e}"))
        })?;

        self.transport.write(&json).await?;

        // Wait for response with timeout
        let response = self.wait_for_response(&request_id).await?;

        // Check for errors in response
        if let Some(obj) = response.as_object() {
            if obj.get("subtype").and_then(|v| v.as_str()) == Some("error") {
                let error_msg = obj
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown error");
                return Err(ClaudeSdkError::Connection(format!(
                    "Initialize failed: {error_msg}"
                )));
            }
        }

        tracing::info!("CLI initialized successfully");
        Ok(())
    }

    /// Send a control request and wait for response.
    pub async fn send_control_request(
        &mut self,
        request: ControlRequestPayload,
        timeout: std::time::Duration,
    ) -> Result<serde_json::Value, ClaudeSdkError> {
        let request_id = uuid::Uuid::new_v4().to_string();

        let ctrl_request = SdkControlRequest {
            type_name: "control_request".into(),
            request_id: request_id.clone(),
            request,
        };

        let json = serde_json::to_string(&ctrl_request).map_err(|e| {
            ClaudeSdkError::Connection(format!("Failed to serialize control request: {e}"))
        })?;

        self.transport.write(&json).await?;

        // Wait with timeout
        let result = tokio::time::timeout(timeout, self.wait_for_response(&request_id)).await;

        match result {
            Ok(response) => response,
            Err(_) => {
                // Clean up pending request
                self.pending_requests.lock().await.remove(&request_id);
                Err(ClaudeSdkError::Connection(format!(
                    "Control request timed out after {}s",
                    timeout.as_secs()
                )))
            }
        }
    }

    /// Wait for a specific response by request_id.
    async fn wait_for_response(
        &self,
        request_id: &str,
    ) -> Result<serde_json::Value, ClaudeSdkError> {
        let (tx, rx) = oneshot::channel();
        self.pending_requests
            .lock()
            .await
            .insert(request_id.to_string(), tx);

        rx.await
            .map_err(|_| ClaudeSdkError::Connection("Control response channel closed".into()))
    }

    /// Get the message receiver. Can only be called once.
    pub fn take_receiver(&mut self) -> Option<mpsc::Receiver<Result<Message, ClaudeSdkError>>> {
        self.message_rx.take()
    }

    /// Close the engine.
    pub async fn close(&mut self) -> Result<(), ClaudeSdkError> {
        self.cancel_token.cancel();
        if let Some(handle) = self.read_task.take() {
            let _ = handle.await;
        }
        if let Some(handle) = self.write_task.take() {
            let _ = handle.await;
        }
        self.transport.close().await
    }
}
