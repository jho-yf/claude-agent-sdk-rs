use std::pin::Pin;
use std::task::{Context, Poll};

use futures::Stream;
use pin_project::pin_project;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Wrapper around mpsc::Receiver that implements Stream.
#[pin_project]
struct ReceiverStream<T> {
    #[pin]
    receiver: mpsc::Receiver<T>,
}

impl<T> Stream for ReceiverStream<T> {
    type Item = T;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.project().receiver.poll_recv(cx)
    }
}

use crate::control::ControlRequestPayload;
use crate::error::ClaudeSdkError;
use crate::internal::query_engine::QueryEngine;
use crate::internal::transport::subprocess::SubprocessCLITransport;
use crate::internal::transport::Transport;
use crate::message::Message;
use crate::options::ClaudeAgentOptions;

/// Bidirectional interactive client. Supports full connect-interact-disconnect lifecycle.
pub struct ClaudeSDKClient {
    options: ClaudeAgentOptions,
    engine: Option<QueryEngine>,
    cancel_token: CancellationToken,
}

impl ClaudeSDKClient {
    /// Create a new client instance.
    pub fn new(options: Option<ClaudeAgentOptions>) -> Self {
        Self {
            options: options.unwrap_or_default(),
            engine: None,
            cancel_token: CancellationToken::new(),
        }
    }

    /// Establish connection. Optionally provide an initial prompt.
    pub async fn connect(&mut self, prompt: Option<Prompt>) -> Result<(), ClaudeSdkError> {
        let transport: Box<dyn Transport> =
            Box::new(SubprocessCLITransport::new(self.options.clone()));

        let mut engine = QueryEngine::new(transport);

        // Phase 2: Wire up tools callbacks
        #[cfg(feature = "tools")]
        {
            if let Some(ref callback) = self.options.can_use_tool {
                engine.set_can_use_tool(callback.clone());
            }
            if let Some(ref hooks) = self.options.hooks {
                engine.set_hooks(hooks.clone());
            }
            if let Some(ref agents) = self.options.agents {
                engine.set_agents(serde_json::to_value(agents).unwrap_or_default());
            }
        }

        engine.transport.connect().await?;
        engine.start().await?;
        engine.initialize().await?;

        // Send initial prompt if provided (matching Python SDK format)
        if let Some(prompt) = prompt {
            let text = match prompt {
                Prompt::Text(s) => s,
                Prompt::Stream(_) => {
                    return Err(ClaudeSdkError::Connection(
                        "Stream prompts not yet supported for connect()".into(),
                    ));
                }
            };

            let user_message = serde_json::json!({
                "type": "user",
                "session_id": "",
                "message": {
                    "role": "user",
                    "content": text
                },
                "parent_tool_use_id": null
            });
            let prompt_str = serde_json::to_string(&user_message).map_err(|e| {
                ClaudeSdkError::Connection(format!("Failed to serialize prompt: {e}"))
            })?;
            engine.transport.write(&prompt_str).await?;
            engine.transport.end_input().await?;
        }

        self.engine = Some(engine);
        Ok(())
    }

    /// Receive all messages (does not auto-terminate).
    pub fn receive_messages(&mut self) -> Result<MessageStream, ClaudeSdkError> {
        let engine = self
            .engine
            .as_mut()
            .ok_or_else(|| ClaudeSdkError::Connection("Not connected".into()))?;

        let rx = engine
            .take_receiver()
            .ok_or_else(|| ClaudeSdkError::Connection("Receiver already taken".into()))?;

        Ok(MessageStream {
            inner: ReceiverStream { receiver: rx },
        })
    }

    /// Receive one complete response (until ResultMessage).
    pub fn receive_response(&mut self) -> Result<ResponseStream, ClaudeSdkError> {
        let engine = self
            .engine
            .as_mut()
            .ok_or_else(|| ClaudeSdkError::Connection("Not connected".into()))?;

        let rx = engine
            .take_receiver()
            .ok_or_else(|| ClaudeSdkError::Connection("Receiver already taken".into()))?;

        Ok(ResponseStream {
            inner: ReceiverStream { receiver: rx },
            done: false,
        })
    }

    /// Send a subsequent query.
    pub async fn query(&mut self, prompt: Prompt, session_id: &str) -> Result<(), ClaudeSdkError> {
        let engine = self
            .engine
            .as_mut()
            .ok_or_else(|| ClaudeSdkError::Connection("Not connected".into()))?;

        let text = match prompt {
            Prompt::Text(s) => s,
            Prompt::Stream(_) => {
                return Err(ClaudeSdkError::Connection(
                    "Stream prompts not yet supported".into(),
                ));
            }
        };

        let user_message = serde_json::json!({
            "type": "user",
            "session_id": session_id,
            "message": {
                "role": "user",
                "content": text
            },
            "parent_tool_use_id": null
        });
        let prompt_str = serde_json::to_string(&user_message)
            .map_err(|e| ClaudeSdkError::Connection(format!("Failed to serialize prompt: {e}")))?;

        engine.transport.write(&prompt_str).await?;
        Ok(())
    }

    /// Send interrupt signal.
    pub async fn interrupt(&mut self) -> Result<(), ClaudeSdkError> {
        let engine = self
            .engine
            .as_mut()
            .ok_or_else(|| ClaudeSdkError::Connection("Not connected".into()))?;

        engine
            .send_control_request(
                ControlRequestPayload::Interrupt,
                std::time::Duration::from_secs(30),
            )
            .await?;

        Ok(())
    }

    /// Disconnect and release resources.
    pub async fn disconnect(&mut self) -> Result<(), ClaudeSdkError> {
        if let Some(mut engine) = self.engine.take() {
            engine.close().await?;
        }
        Ok(())
    }
}

impl Drop for ClaudeSDKClient {
    fn drop(&mut self) {
        self.cancel_token.cancel();
        // Note: async cleanup in Drop is limited. Use disconnect() for explicit cleanup.
        // The transport's Drop impl will kill the child process as a safety net.
    }
}

/// Stream of all messages (does not auto-terminate).
#[pin_project]
pub struct MessageStream {
    #[pin]
    inner: ReceiverStream<Result<Message, ClaudeSdkError>>,
}

impl Stream for MessageStream {
    type Item = Result<Message, ClaudeSdkError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.project().inner.poll_next(cx)
    }
}

/// Stream that terminates after receiving ResultMessage.
#[pin_project]
pub struct ResponseStream {
    #[pin]
    inner: ReceiverStream<Result<Message, ClaudeSdkError>>,
    done: bool,
}

impl Stream for ResponseStream {
    type Item = Result<Message, ClaudeSdkError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.project();
        if *this.done {
            return Poll::Ready(None);
        }
        match this.inner.poll_next(cx) {
            Poll::Ready(Some(msg)) => {
                let is_result = matches!(&msg, Ok(Message::Result(_)));
                if is_result {
                    *this.done = true;
                }
                Poll::Ready(Some(msg))
            }
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Input prompt type.
pub enum Prompt {
    Text(String),
    Stream(Pin<Box<dyn futures::Stream<Item = serde_json::Value> + Send>>),
}

impl From<String> for Prompt {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}

impl From<&str> for Prompt {
    fn from(s: &str) -> Self {
        Self::Text(s.to_string())
    }
}
