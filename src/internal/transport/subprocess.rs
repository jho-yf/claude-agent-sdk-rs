use std::pin::Pin;

use async_trait::async_trait;
use futures::Stream;
use tokio::sync::Mutex;

use crate::error::ClaudeSdkError;
use crate::internal::transport::Transport;
use crate::options::ClaudeAgentOptions;

/// Default transport implementation. Communicates with CLI via subprocess.
pub struct SubprocessCLITransport {
    options: ClaudeAgentOptions,
    connected: bool,
    writer: Option<tokio::io::BufWriter<tokio::process::ChildStdin>>,
    child: Option<tokio::process::Child>,
    write_lock: Mutex<()>,
}

impl SubprocessCLITransport {
    pub fn new(options: ClaudeAgentOptions) -> Self {
        Self {
            options,
            connected: false,
            writer: None,
            child: None,
            write_lock: Mutex::new(()),
        }
    }

    /// Discover CLI executable path.
    fn find_cli_path(&self) -> Result<std::path::PathBuf, ClaudeSdkError> {
        // 1. User-specified path
        if let Some(ref path) = self.options.cli_path {
            let p = std::path::PathBuf::from(path);
            if p.exists() {
                return Ok(p);
            }
            return Err(ClaudeSdkError::NotFound {
                message: format!("CLI path not found: {}", p.display()),
                cli_path: Some(path.clone()),
            });
        }

        // 2. System PATH
        if let Ok(output) = std::process::Command::new("which").arg("claude").output() {
            if output.status.success() {
                let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !path_str.is_empty() {
                    return Ok(std::path::PathBuf::from(path_str));
                }
            }
        }

        Err(ClaudeSdkError::NotFound {
            message: "Claude Code CLI not found. Please install it or specify cli_path.".into(),
            cli_path: None,
        })
    }

    /// Build CLI command line arguments from options.
    fn build_args(&self) -> Vec<String> {
        let mut args = vec![
            "--output-format".into(),
            "stream-json".into(),
            "--verbose".into(),
            "--input-format".into(),
            "stream-json".into(),
        ];

        if let Some(ref model) = self.options.model {
            args.extend(["--model".into(), model.clone()]);
        }

        if let Some(ref fallback) = self.options.fallback_model {
            args.extend(["--fallback-model".into(), fallback.clone()]);
        }

        match &self.options.system_prompt {
            Some(crate::types::SystemPromptInput::Text(s)) => {
                args.extend(["--system-prompt".into(), s.clone()]);
            }
            Some(crate::types::SystemPromptInput::Config(
                crate::types::SystemPromptConfig::Preset { preset, .. },
            )) => {
                args.extend(["--system-prompt".into(), preset.clone()]);
            }
            Some(crate::types::SystemPromptInput::Config(
                crate::types::SystemPromptConfig::File { path },
            )) => {
                args.extend(["--system-prompt-file".into(), path.clone()]);
            }
            None => {}
        }

        if let Some(max_turns) = self.options.max_turns {
            args.extend(["--max-turns".into(), max_turns.to_string()]);
        }

        if let Some(budget) = self.options.max_budget_usd {
            args.extend(["--max-budget-usd".into(), format!("{budget}")]);
        }

        if let Some(ref tools) = self.options.allowed_tools {
            for tool in tools {
                args.extend(["--allowedTools".into(), tool.clone()]);
            }
        }

        if let Some(ref tools) = self.options.disallowed_tools {
            for tool in tools {
                args.extend(["--disallowedTools".into(), tool.clone()]);
            }
        }

        if let Some(ref mode) = self.options.permission_mode {
            let mode_str = serde_json::to_value(mode)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default();
            args.extend(["--permission-mode".into(), mode_str]);
        }

        if let Some(ref session_id) = self.options.session_id {
            args.extend(["--session-id".into(), session_id.clone()]);
        }

        if let Some(ref resume_id) = self.options.resume {
            args.extend(["--resume".into(), resume_id.clone()]);
        }

        if self.options.continue_conversation {
            args.push("--continue".into());
        }

        for dir in &self.options.add_dirs {
            args.extend(["--add-dir".into(), dir.display().to_string()]);
        }

        for source in &self.options.setting_sources {
            let s = serde_json::to_value(source)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default();
            args.extend(["--setting-sources".into(), s]);
        }

        if let Some(ref effort) = self.options.effort {
            let effort_str = serde_json::to_value(effort)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default();
            args.extend(["--effort".into(), effort_str]);
        }

        if let Some(ref thinking) = self.options.thinking {
            if let Ok(serde_json::Value::Object(ref obj)) = serde_json::to_value(thinking) {
                if let Some(serde_json::Value::String(t)) = obj.get("type") {
                    if t == "disabled" {
                        args.push("--thinking".into());
                        args.push("disabled".into());
                    } else if t == "enabled" {
                        if let Some(serde_json::Value::Number(budget)) = obj.get("budget_tokens") {
                            args.push("--max-thinking-tokens".into());
                            args.push(budget.to_string());
                        }
                    }
                }
            }
        }

        if self.options.include_partial_messages {
            args.push("--include-partial-messages".into());
        }

        // Phase 2: tools feature
        #[cfg(feature = "tools")]
        {
            if self.options.can_use_tool.is_some() {
                args.extend(["--permission-prompt-tool".into(), "stdio".into()]);
            }

            if self.options.strict_mcp_config {
                args.push("--strict-mcp-config".into());
            }

            if let Some(ref mcp) = self.options.mcp_servers {
                match mcp {
                    crate::types::McpServersInput::Map(map) => {
                        let json = serde_json::to_string(map).unwrap_or_default();
                        args.extend(["--mcp-config".into(), json]);
                    }
                    crate::types::McpServersInput::Json(val) => {
                        let json = serde_json::to_string(val).unwrap_or_default();
                        args.extend(["--mcp-config".into(), json]);
                    }
                }
            }

            if self.options.include_hook_events {
                args.push("--include-hook-events".into());
            }

            if let Some(ref user) = self.options.user {
                args.extend(["--user".into(), user.clone()]);
            }
        }

        // Phase 4: enterprise features
        #[cfg(feature = "enterprise")]
        {
            if let Some(ref sandbox) = self.options.sandbox {
                if let Ok(json) = serde_json::to_string(sandbox) {
                    args.extend(["--sandbox".into(), json]);
                }
            }

            if let Some(ref budget) = self.options.task_budget {
                args.extend(["--task-budget".into(), budget.total.to_string()]);
            }

            if let Some(ref format) = self.options.output_format {
                if let Ok(json) = serde_json::to_string(format) {
                    args.extend(["--json-schema".into(), json]);
                }
            }

            if let Some(ref plugins) = self.options.plugins {
                for plugin in plugins {
                    args.extend(["--plugin-dir".into(), plugin.path.clone()]);
                }
            }

            if let Some(ref skills) = self.options.skills {
                match skills {
                    crate::types::SkillsInput::List(list) => {
                        for skill in list {
                            args.extend(["--skill".into(), skill.clone()]);
                        }
                    }
                    crate::types::SkillsInput::Json(_) => {
                        // JSON skills config not directly mapped to CLI flags
                    }
                }
            }

            if let Some(ref betas) = self.options.betas {
                let beta_strs: Vec<String> = betas
                    .iter()
                    .filter_map(|b| serde_json::to_value(b).ok())
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect();
                if !beta_strs.is_empty() {
                    args.extend(["--betas".into(), beta_strs.join(",")]);
                }
            }

            if let Some(ref settings) = self.options.settings_path {
                args.extend(["--settings".into(), settings.clone()]);
            }
        }

        if let Some(timeout) = self.options.load_timeout_ms {
            args.extend(["--load-timeout".into(), timeout.to_string()]);
        }

        args
    }

    /// Build environment variables.
    fn build_env(&self) -> Vec<(String, String)> {
        let mut env_vars = Vec::new();
        env_vars.push(("CLAUDE_CODE_ENTRYPOINT".into(), "sdk-rs".into()));

        for (k, v) in &self.options.env {
            env_vars.push((k.clone(), v.clone()));
        }

        env_vars
    }
}

#[async_trait]
impl Transport for SubprocessCLITransport {
    async fn connect(&mut self) -> Result<(), ClaudeSdkError> {
        let cli_path = self.find_cli_path()?;
        let args = self.build_args();
        let env_vars = self.build_env();

        let mut cmd = tokio::process::Command::new(&cli_path);
        cmd.args(&args);
        for (k, v) in &env_vars {
            cmd.env(k, v);
        }
        cmd.stdin(std::process::Stdio::piped());
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| ClaudeSdkError::Connection(format!("Failed to spawn CLI process: {e}")))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| ClaudeSdkError::Connection("Failed to open CLI stdin".into()))?;

        self.writer = Some(tokio::io::BufWriter::new(stdin));
        self.child = Some(child);
        self.connected = true;

        tracing::info!("CLI subprocess connected");

        Ok(())
    }

    async fn write(&mut self, data: &str) -> Result<(), ClaudeSdkError> {
        use tokio::io::AsyncWriteExt;

        let _guard = self.write_lock.lock().await;
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| ClaudeSdkError::Connection("Not connected".into()))?;

        writer
            .write_all(data.as_bytes())
            .await
            .map_err(|e| ClaudeSdkError::Connection(format!("Failed to write to CLI: {e}")))?;
        writer.write_all(b"\n").await.map_err(|e| {
            ClaudeSdkError::Connection(format!("Failed to write newline to CLI: {e}"))
        })?;
        writer
            .flush()
            .await
            .map_err(|e| ClaudeSdkError::Connection(format!("Failed to flush CLI stdin: {e}")))?;

        Ok(())
    }

    fn read_messages(
        &mut self,
    ) -> Pin<Box<dyn Stream<Item = Result<serde_json::Value, ClaudeSdkError>> + Send>> {
        use futures::StreamExt;
        use tokio::io::AsyncBufReadExt;

        let stdout = match self.child.as_mut().and_then(|c| c.stdout.take()) {
            Some(stdout) => stdout,
            None => {
                return Box::pin(futures::stream::once(async {
                    Err(ClaudeSdkError::Connection("No stdout available".into()))
                }));
            }
        };

        let reader = tokio::io::BufReader::new(stdout);
        let max_buffer_size = self.options.max_buffer_size.unwrap_or(1024 * 1024); // 1MB default

        let stream = futures::stream::unfold(
            (reader, String::with_capacity(4096), max_buffer_size),
            |(mut reader, mut line_buf, max_size)| async move {
                line_buf.clear();
                match reader.read_line(&mut line_buf).await {
                    Ok(0) => None, // EOF
                    Ok(_) => {
                        let trimmed = line_buf.trim();
                        if trimmed.is_empty() || !trimmed.starts_with('{') {
                            // Skip non-JSON lines (progress bars, etc.)
                            Some((Ok(serde_json::Value::Null), (reader, line_buf, max_size)))
                        } else if trimmed.len() > max_size {
                            Some((
                                Err(ClaudeSdkError::JsonDecode {
                                    truncated_line: format!(
                                        "{}...",
                                        &trimmed[..100.min(trimmed.len())]
                                    ),
                                    source: serde_json::from_str::<serde_json::Value>("")
                                        .unwrap_err(),
                                }),
                                (reader, line_buf, max_size),
                            ))
                        } else {
                            match serde_json::from_str::<serde_json::Value>(trimmed) {
                                Ok(json) => Some((Ok(json), (reader, line_buf, max_size))),
                                Err(e) => {
                                    let truncated = if trimmed.len() > 100 {
                                        format!("{}...", &trimmed[..100])
                                    } else {
                                        trimmed.to_string()
                                    };
                                    Some((
                                        Err(ClaudeSdkError::JsonDecode {
                                            truncated_line: truncated,
                                            source: e,
                                        }),
                                        (reader, line_buf, max_size),
                                    ))
                                }
                            }
                        }
                    }
                    Err(e) => Some((
                        Err(ClaudeSdkError::Connection(format!(
                            "Failed to read from CLI stdout: {e}"
                        ))),
                        (reader, line_buf, max_size),
                    )),
                }
            },
        )
        .filter(|result| match result {
            Ok(serde_json::Value::Null) => futures::future::ready(false),
            _ => futures::future::ready(true),
        });

        Box::pin(stream)
    }

    async fn close(&mut self) -> Result<(), ClaudeSdkError> {
        use tokio::io::AsyncWriteExt;

        // Phase 1: Close stdin to signal CLI
        if let Some(mut writer) = self.writer.take() {
            let _ = writer.shutdown().await;
        }

        if let Some(mut child) = self.child.take() {
            // Phase 2: Wait up to 5 seconds for graceful exit
            match tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await {
                Ok(Ok(status)) => {
                    if !status.success() {
                        tracing::warn!("CLI exited with status: {}", status);
                    }
                }
                Ok(Err(e)) => {
                    tracing::error!("Error waiting for CLI: {}", e);
                }
                Err(_) => {
                    // Phase 3: Timeout - send SIGTERM
                    tracing::warn!("CLI graceful shutdown timed out, sending SIGTERM");
                    #[cfg(unix)]
                    {
                        if let Some(id) = child.id() {
                            unsafe {
                                libc::kill(id as i32, libc::SIGTERM);
                            }
                        }
                    }

                    // Phase 4: Wait another 5 seconds
                    match tokio::time::timeout(std::time::Duration::from_secs(5), child.wait())
                        .await
                    {
                        Ok(Ok(_)) => {}
                        _ => {
                            // Phase 5: Force kill
                            tracing::warn!("CLI SIGTERM timed out, sending SIGKILL");
                            let _ = child.kill().await;
                        }
                    }
                }
            }
        }

        self.connected = false;
        Ok(())
    }

    fn is_ready(&self) -> bool {
        self.connected
    }

    async fn end_input(&mut self) -> Result<(), ClaudeSdkError> {
        use tokio::io::AsyncWriteExt;

        if let Some(ref mut writer) = self.writer {
            writer
                .shutdown()
                .await
                .map_err(|e| ClaudeSdkError::Connection(format!("Failed to end input: {e}")))?;
        }
        self.writer = None;
        Ok(())
    }
}

impl Drop for SubprocessCLITransport {
    fn drop(&mut self) {
        // Safety net: kill child process if still alive
        if let Some(ref mut child) = self.child {
            if let Some(id) = child.id() {
                tracing::warn!(
                    "SubprocessCLITransport dropped without close(), killing child PID {}",
                    id
                );
                // Try to kill the process group
                #[cfg(unix)]
                unsafe {
                    libc::kill(-(id as i32), libc::SIGKILL);
                }
                #[cfg(not(unix))]
                {
                    let _ = child.start_kill();
                }
            }
        }
    }
}
