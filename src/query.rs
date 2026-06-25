use std::pin::Pin;
use std::task::{Context, Poll};

use futures::Stream;

use crate::client::Prompt;
use crate::error::ClaudeSdkError;
use crate::internal::query_engine::QueryEngine;
use crate::internal::transport::subprocess::SubprocessCLITransport;
use crate::internal::transport::Transport;
use crate::message::Message;
use crate::options::ClaudeAgentOptions;

/// One-shot query function. Suitable for simple, stateless Q&A scenarios.
///
/// # Arguments
/// - `prompt`: User input. Can be a string or a `Prompt` enum.
/// - `options`: Optional configuration. None uses defaults.
/// - `transport`: Optional custom transport. None uses default subprocess transport.
///
/// # Returns
/// Async message stream. Consumer iterates until `ResultMessage` signals end.
///
/// Note: This function is **not** async — it immediately returns a `Stream`.
/// Connection setup is deferred to the first poll.
pub fn query(
    prompt: impl Into<Prompt>,
    options: Option<ClaudeAgentOptions>,
    transport: Option<Box<dyn Transport>>,
) -> QueryStream {
    let prompt = prompt.into();
    let options = options.unwrap_or_default();

    QueryStream {
        inner: QueryStreamInner::Unstarted {
            prompt: Some(prompt),
            options: Box::new(options),
            transport,
        },
    }
}

/// Stream returned by `query()`.
pub struct QueryStream {
    inner: QueryStreamInner,
}

enum QueryStreamInner {
    Unstarted {
        prompt: Option<Prompt>,
        options: Box<ClaudeAgentOptions>,
        transport: Option<Box<dyn Transport>>,
    },
    Connecting(
        Pin<Box<dyn std::future::Future<Output = Result<QueryEngine, ClaudeSdkError>> + Send>>,
    ),
    Streaming(tokio::sync::mpsc::Receiver<Result<Message, ClaudeSdkError>>),
    Closed,
}

impl Stream for QueryStream {
    type Item = Result<Message, ClaudeSdkError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        // Safety: We don't move any pinned data, just transition between states
        let this = unsafe { self.get_unchecked_mut() };

        loop {
            match std::mem::replace(&mut this.inner, QueryStreamInner::Closed) {
                QueryStreamInner::Unstarted {
                    mut prompt,
                    options,
                    transport,
                } => {
                    let prompt = prompt.take().unwrap();

                    // Clone tools-related options before moving options into transport
                    #[cfg(feature = "tools")]
                    let can_use_tool = options.can_use_tool.clone();
                    #[cfg(feature = "tools")]
                    let hooks = options.hooks.clone();
                    #[cfg(feature = "tools")]
                    let agents = options.agents.clone();

                    let future = Box::pin(async move {
                        let transport: Box<dyn Transport> = match transport {
                            Some(t) => t,
                            None => Box::new(SubprocessCLITransport::new(*options)),
                        };

                        let mut engine = QueryEngine::new(transport);

                        // Phase 2: Wire up tools callbacks
                        #[cfg(feature = "tools")]
                        {
                            if let Some(callback) = can_use_tool {
                                engine.set_can_use_tool(callback);
                            }
                            if let Some(hooks) = hooks {
                                engine.set_hooks(hooks);
                            }
                            if let Some(agents) = agents {
                                engine.set_agents(serde_json::to_value(agents).unwrap_or_default());
                            }
                        }

                        engine.transport.connect().await?;
                        engine.start().await?;
                        engine.initialize().await?;

                        // Send the prompt (matching Python SDK format)
                        match prompt {
                            Prompt::Text(text) => {
                                let user_message = serde_json::json!({
                                    "type": "user",
                                    "session_id": "",
                                    "message": {
                                        "role": "user",
                                        "content": text
                                    },
                                    "parent_tool_use_id": null
                                });
                                let prompt_str =
                                    serde_json::to_string(&user_message).map_err(|e| {
                                        ClaudeSdkError::Connection(format!(
                                            "Failed to serialize prompt: {e}"
                                        ))
                                    })?;
                                engine.transport.write(&prompt_str).await?;
                            }
                            Prompt::Stream(_) => {
                                return Err(ClaudeSdkError::Connection(
                                    "Stream prompts not yet supported for query()".into(),
                                ));
                            }
                        }
                        engine.transport.end_input().await?;

                        Ok(engine)
                    });

                    this.inner = QueryStreamInner::Connecting(future);
                }
                QueryStreamInner::Connecting(mut future) => {
                    match future.as_mut().poll(cx) {
                        Poll::Ready(Ok(mut engine)) => {
                            match engine.take_receiver() {
                                Some(rx) => {
                                    this.inner = QueryStreamInner::Streaming(rx);
                                    // Continue to poll the stream
                                }
                                None => {
                                    this.inner = QueryStreamInner::Closed;
                                    return Poll::Ready(Some(Err(ClaudeSdkError::Connection(
                                        "Receiver already taken".into(),
                                    ))));
                                }
                            }
                        }
                        Poll::Ready(Err(e)) => {
                            this.inner = QueryStreamInner::Closed;
                            return Poll::Ready(Some(Err(e)));
                        }
                        Poll::Pending => {
                            this.inner = QueryStreamInner::Connecting(future);
                            return Poll::Pending;
                        }
                    }
                }
                QueryStreamInner::Streaming(mut rx) => match rx.poll_recv(cx) {
                    Poll::Ready(Some(msg)) => {
                        let is_result = matches!(&msg, Ok(Message::Result(_)));
                        if is_result {
                            this.inner = QueryStreamInner::Closed;
                        } else {
                            this.inner = QueryStreamInner::Streaming(rx);
                        }
                        return Poll::Ready(Some(msg));
                    }
                    Poll::Ready(None) => {
                        this.inner = QueryStreamInner::Closed;
                        return Poll::Ready(None);
                    }
                    Poll::Pending => {
                        this.inner = QueryStreamInner::Streaming(rx);
                        return Poll::Pending;
                    }
                },
                QueryStreamInner::Closed => return Poll::Ready(None),
            }
        }
    }
}
