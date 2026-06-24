use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::error::ConfigError;
use crate::types::{
    EffortLevel, EffortOrLevel, McpServersInput, PermissionMode, SettingSource, SkillsInput,
    SystemPromptInput, ThinkingConfig, ToolsInput,
};

/// Type alias for stderr callback function.
pub type StderrCallback = Arc<dyn Fn(&str) + Send + Sync>;

/// SDK configuration. Built with the Builder pattern.
#[derive(Clone, Default)]
pub struct ClaudeAgentOptions {
    // === Core (Phase 1) ===
    pub model: Option<String>,
    pub fallback_model: Option<String>,
    pub system_prompt: Option<SystemPromptInput>,
    pub max_turns: Option<u32>,
    pub cwd: Option<PathBuf>,
    pub cli_path: Option<String>,
    pub max_budget_usd: Option<f64>,
    pub tools: Option<ToolsInput>,
    pub allowed_tools: Option<Vec<String>>,
    pub disallowed_tools: Option<Vec<String>>,
    pub permission_mode: Option<PermissionMode>,
    pub session_id: Option<String>,
    pub resume: Option<String>,
    pub continue_conversation: bool,
    pub add_dirs: Vec<PathBuf>,
    pub env: HashMap<String, String>,
    pub setting_sources: Vec<SettingSource>,
    pub effort: Option<EffortOrLevel>,
    pub thinking: Option<ThinkingConfig>,
    pub include_partial_messages: bool,
    pub max_buffer_size: Option<usize>,
    pub load_timeout_ms: Option<u64>,
    pub extra_args: HashMap<String, Option<String>>,

    // === Tools (Phase 2) ===
    pub can_use_tool: Option<crate::permission::CanUseTool>,
    pub mcp_servers: Option<McpServersInput>,
    pub strict_mcp_config: bool,
    pub agents: Option<HashMap<String, crate::types::AgentDefinition>>,
    pub hooks: Option<HashMap<crate::types::HookEvent, Vec<crate::hooks::HookMatcher>>>,
    pub include_hook_events: bool,
    pub user: Option<String>,

    // === Session (Phase 3) ===
    pub fork_session: bool,
    pub enable_file_checkpointing: bool,
    pub session_store_flush: Option<crate::types::SessionStoreFlushMode>,

    // === Enterprise (Phase 4) ===
    pub sandbox: Option<crate::types::SandboxSettings>,
    pub task_budget: Option<crate::types::TaskBudget>,
    pub output_format: Option<serde_json::Value>,
    pub plugins: Option<Vec<crate::types::SdkPluginConfig>>,
    pub skills: Option<SkillsInput>,
    pub betas: Option<Vec<crate::types::SdkBeta>>,
    /// Type alias for stderr callback.
    pub stderr: Option<StderrCallback>,
    pub settings_path: Option<String>,
}

impl std::fmt::Debug for ClaudeAgentOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaudeAgentOptions")
            .field("model", &self.model)
            .field("fallback_model", &self.fallback_model)
            .field("system_prompt", &self.system_prompt)
            .field("max_turns", &self.max_turns)
            .field("cwd", &self.cwd)
            .field("cli_path", &self.cli_path)
            .field("max_budget_usd", &self.max_budget_usd)
            .field("tools", &self.tools)
            .field("allowed_tools", &self.allowed_tools)
            .field("disallowed_tools", &self.disallowed_tools)
            .field("permission_mode", &self.permission_mode)
            .field("session_id", &self.session_id)
            .field("resume", &self.resume)
            .field("continue_conversation", &self.continue_conversation)
            .field("add_dirs", &self.add_dirs)
            .field("env", &self.env)
            .field("setting_sources", &self.setting_sources)
            .field("effort", &self.effort)
            .field("thinking", &self.thinking)
            .field("include_partial_messages", &self.include_partial_messages)
            .field("max_buffer_size", &self.max_buffer_size)
            .field("load_timeout_ms", &self.load_timeout_ms)
            .field("extra_args", &self.extra_args)
            .field("has_can_use_tool", &self.can_use_tool.is_some())
            .field("mcp_servers", &self.mcp_servers)
            .field("strict_mcp_config", &self.strict_mcp_config)
            .field("agents", &self.agents)
            .field("has_hooks", &self.hooks.is_some())
            .field("include_hook_events", &self.include_hook_events)
            .field("user", &self.user)
            .field("fork_session", &self.fork_session)
            .field("enable_file_checkpointing", &self.enable_file_checkpointing)
            .field("session_store_flush", &self.session_store_flush)
            .field("sandbox", &self.sandbox)
            .field("task_budget", &self.task_budget)
            .field("output_format", &self.output_format)
            .field("plugins", &self.plugins)
            .field("skills", &self.skills)
            .field("betas", &self.betas)
            .field("has_stderr", &self.stderr.is_some())
            .field("settings_path", &self.settings_path)
            .finish()
    }
}

impl ClaudeAgentOptions {
    pub fn builder() -> ClaudeAgentOptionsBuilder {
        ClaudeAgentOptionsBuilder {
            options: ClaudeAgentOptions::default(),
        }
    }
}

/// Builder for ClaudeAgentOptions.
pub struct ClaudeAgentOptionsBuilder {
    options: ClaudeAgentOptions,
}

impl ClaudeAgentOptionsBuilder {
    // === Core (Phase 1) ===

    pub fn model(mut self, model: impl Into<String>) -> Self {
        self.options.model = Some(model.into());
        self
    }

    pub fn fallback_model(mut self, model: impl Into<String>) -> Self {
        self.options.fallback_model = Some(model.into());
        self
    }

    pub fn system_prompt(mut self, prompt: impl Into<SystemPromptInput>) -> Self {
        self.options.system_prompt = Some(prompt.into());
        self
    }

    pub fn max_turns(mut self, turns: u32) -> Self {
        self.options.max_turns = Some(turns);
        self
    }

    pub fn cwd(mut self, path: impl Into<PathBuf>) -> Self {
        self.options.cwd = Some(path.into());
        self
    }

    pub fn cli_path(mut self, path: impl Into<String>) -> Self {
        self.options.cli_path = Some(path.into());
        self
    }

    pub fn max_budget_usd(mut self, budget: f64) -> Self {
        self.options.max_budget_usd = Some(budget);
        self
    }

    pub fn tools(mut self, tools: impl Into<ToolsInput>) -> Self {
        self.options.tools = Some(tools.into());
        self
    }

    pub fn allowed_tools(mut self, tools: Vec<String>) -> Self {
        self.options.allowed_tools = Some(tools);
        self
    }

    pub fn disallowed_tools(mut self, tools: Vec<String>) -> Self {
        self.options.disallowed_tools = Some(tools);
        self
    }

    pub fn permission_mode(mut self, mode: PermissionMode) -> Self {
        self.options.permission_mode = Some(mode);
        self
    }

    pub fn session_id(mut self, id: impl Into<String>) -> Self {
        self.options.session_id = Some(id.into());
        self
    }

    pub fn resume(mut self, session_id: impl Into<String>) -> Self {
        self.options.resume = Some(session_id.into());
        self
    }

    pub fn continue_conversation(mut self) -> Self {
        self.options.continue_conversation = true;
        self
    }

    pub fn add_dirs(mut self, dirs: Vec<PathBuf>) -> Self {
        self.options.add_dirs = dirs;
        self
    }

    pub fn env(mut self, env: HashMap<String, String>) -> Self {
        self.options.env = env;
        self
    }

    pub fn setting_sources(mut self, sources: Vec<SettingSource>) -> Self {
        self.options.setting_sources = sources;
        self
    }

    pub fn effort(mut self, level: EffortLevel) -> Self {
        self.options.effort = Some(EffortOrLevel::Level(level));
        self
    }

    pub fn thinking(mut self, config: ThinkingConfig) -> Self {
        self.options.thinking = Some(config);
        self
    }

    pub fn include_partial_messages(mut self) -> Self {
        self.options.include_partial_messages = true;
        self
    }

    pub fn max_buffer_size(mut self, size: usize) -> Self {
        self.options.max_buffer_size = Some(size);
        self
    }

    pub fn load_timeout_ms(mut self, timeout: u64) -> Self {
        self.options.load_timeout_ms = Some(timeout);
        self
    }

    pub fn extra_args(mut self, args: HashMap<String, Option<String>>) -> Self {
        self.options.extra_args = args;
        self
    }

    // === Tools (Phase 2) ===

    #[cfg(feature = "tools")]
    pub fn can_use_tool(mut self, callback: crate::permission::CanUseTool) -> Self {
        self.options.can_use_tool = Some(callback);
        self
    }

    #[cfg(feature = "tools")]
    pub fn mcp_servers(mut self, servers: impl Into<McpServersInput>) -> Self {
        self.options.mcp_servers = Some(servers.into());
        self
    }

    #[cfg(feature = "tools")]
    pub fn strict_mcp_config(mut self) -> Self {
        self.options.strict_mcp_config = true;
        self
    }

    #[cfg(feature = "tools")]
    pub fn agents(mut self, agents: HashMap<String, crate::types::AgentDefinition>) -> Self {
        self.options.agents = Some(agents);
        self
    }

    #[cfg(feature = "tools")]
    pub fn hooks(
        mut self,
        hooks: HashMap<crate::types::HookEvent, Vec<crate::hooks::HookMatcher>>,
    ) -> Self {
        self.options.hooks = Some(hooks);
        self
    }

    #[cfg(feature = "tools")]
    pub fn include_hook_events(mut self) -> Self {
        self.options.include_hook_events = true;
        self
    }

    #[cfg(feature = "tools")]
    pub fn user(mut self, user: impl Into<String>) -> Self {
        self.options.user = Some(user.into());
        self
    }

    // === Session (Phase 3) ===

    #[cfg(feature = "session")]
    pub fn fork_session(mut self) -> Self {
        self.options.fork_session = true;
        self
    }

    #[cfg(feature = "session")]
    pub fn enable_file_checkpointing(mut self) -> Self {
        self.options.enable_file_checkpointing = true;
        self
    }

    #[cfg(feature = "session")]
    pub fn session_store_flush(mut self, mode: crate::types::SessionStoreFlushMode) -> Self {
        self.options.session_store_flush = Some(mode);
        self
    }

    // === Enterprise (Phase 4) ===

    #[cfg(feature = "enterprise")]
    pub fn sandbox(mut self, settings: crate::types::SandboxSettings) -> Self {
        self.options.sandbox = Some(settings);
        self
    }

    #[cfg(feature = "enterprise")]
    pub fn task_budget(mut self, budget: crate::types::TaskBudget) -> Self {
        self.options.task_budget = Some(budget);
        self
    }

    #[cfg(feature = "enterprise")]
    pub fn output_format(mut self, format: serde_json::Value) -> Self {
        self.options.output_format = Some(format);
        self
    }

    #[cfg(feature = "enterprise")]
    pub fn plugins(mut self, plugins: Vec<crate::types::SdkPluginConfig>) -> Self {
        self.options.plugins = Some(plugins);
        self
    }

    #[cfg(feature = "enterprise")]
    pub fn skills(mut self, skills: impl Into<SkillsInput>) -> Self {
        self.options.skills = Some(skills.into());
        self
    }

    #[cfg(feature = "enterprise")]
    pub fn betas(mut self, betas: Vec<crate::types::SdkBeta>) -> Self {
        self.options.betas = Some(betas);
        self
    }

    #[cfg(feature = "enterprise")]
    pub fn stderr(mut self, callback: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        self.options.stderr = Some(callback);
        self
    }

    #[cfg(feature = "enterprise")]
    pub fn settings(mut self, path: impl Into<String>) -> Self {
        self.options.settings_path = Some(path.into());
        self
    }

    /// Build the ClaudeAgentOptions.
    ///
    /// Validates configuration conflicts (e.g., session_store and continue_conversation are mutually exclusive).
    pub fn build(self) -> Result<ClaudeAgentOptions, ConfigError> {
        // Conflict detection
        if self.options.continue_conversation && self.options.resume.is_some() {
            return Err(ConfigError::Conflict(
                "continue_conversation and resume are mutually exclusive".into(),
            ));
        }

        if self.options.continue_conversation && self.options.session_id.is_some() {
            return Err(ConfigError::Conflict(
                "continue_conversation and session_id are mutually exclusive".into(),
            ));
        }

        Ok(self.options)
    }
}
