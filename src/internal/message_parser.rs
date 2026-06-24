use crate::error::ClaudeSdkError;
use crate::message::{
    AssistantMessage, HookEventMessage, Message, MirrorErrorMessage, RateLimitEvent, ResultMessage,
    StreamEvent, SystemMessage, TaskNotificationMessage, TaskProgressMessage, TaskStartedMessage,
    TaskUpdatedMessage, UserMessage,
};

/// Parse a JSON value into a Message.
///
/// Returns `None` for unknown message types (forward compatibility).
/// Returns `Err` for known types with missing required fields.
pub fn parse_message(data: &serde_json::Value) -> Result<Option<Message>, ClaudeSdkError> {
    let msg_type =
        data.get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ClaudeSdkError::MessageParse {
                message: "Missing or non-string 'type' field".into(),
                data: Some(data.clone()),
            })?;

    match msg_type {
        "user" => {
            let msg: UserMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse UserMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::User(msg)))
        }
        "assistant" => {
            let msg: AssistantMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse AssistantMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::Assistant(msg)))
        }
        "system" => parse_system_message(data),
        "result" => {
            let msg: ResultMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse ResultMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::Result(msg)))
        }
        "stream_event" => {
            let msg: StreamEvent =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse StreamEvent: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::StreamEvent(msg)))
        }
        "rate_limit_event" => {
            let msg: RateLimitEvent =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse RateLimitEvent: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::RateLimitEvent(msg)))
        }
        // Unknown types: forward compatible (return None)
        _ => {
            tracing::debug!("Unknown message type: {}", msg_type);
            Ok(None)
        }
    }
}

/// Parse system message by subtype.
fn parse_system_message(data: &serde_json::Value) -> Result<Option<Message>, ClaudeSdkError> {
    let subtype = data
        .get("subtype")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");

    match subtype {
        "task_started" => {
            let msg: TaskStartedMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse TaskStartedMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::System(SystemMessage {
                subtype: msg.subtype.clone(),
                data: data.clone(),
            })))
        }
        "task_progress" => {
            let msg: TaskProgressMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse TaskProgressMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::System(SystemMessage {
                subtype: msg.subtype.clone(),
                data: data.clone(),
            })))
        }
        "task_notification" => {
            let msg: TaskNotificationMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse TaskNotificationMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::System(SystemMessage {
                subtype: msg.subtype.clone(),
                data: data.clone(),
            })))
        }
        "task_updated" => {
            let msg: TaskUpdatedMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse TaskUpdatedMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::System(SystemMessage {
                subtype: msg.subtype.clone(),
                data: data.clone(),
            })))
        }
        "mirror_error" => {
            let msg: MirrorErrorMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse MirrorErrorMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::System(SystemMessage {
                subtype: msg.subtype.clone(),
                data: data.clone(),
            })))
        }
        "hook_started" | "hook_response" => {
            let msg: HookEventMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse HookEventMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::System(SystemMessage {
                subtype: msg.subtype.clone(),
                data: data.clone(),
            })))
        }
        // Generic system message for unknown subtypes
        _ => {
            let msg: SystemMessage =
                serde_json::from_value(data.clone()).map_err(|e| ClaudeSdkError::MessageParse {
                    message: format!("Failed to parse SystemMessage: {e}"),
                    data: Some(data.clone()),
                })?;
            Ok(Some(Message::System(msg)))
        }
    }
}
