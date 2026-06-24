pub mod subprocess;

use std::pin::Pin;

use async_trait::async_trait;
use futures::Stream;

use crate::error::ClaudeSdkError;

/// Transport trait. Abstracts CLI communication.
///
/// Default implementation is `SubprocessCLITransport` (communicates via subprocess).
/// Can be replaced for testing or special scenarios.
#[async_trait]
pub trait Transport: Send + Sync {
    /// Establish connection.
    async fn connect(&mut self) -> Result<(), ClaudeSdkError>;

    /// Send raw data to CLI.
    async fn write(&mut self, data: &str) -> Result<(), ClaudeSdkError>;

    /// Read message stream. Each item is one JSON line from CLI.
    fn read_messages(
        &mut self,
    ) -> Pin<Box<dyn Stream<Item = Result<serde_json::Value, ClaudeSdkError>> + Send>>;

    /// Close connection. Tries graceful shutdown first, then forces termination.
    async fn close(&mut self) -> Result<(), ClaudeSdkError>;

    /// Check if connection is ready.
    fn is_ready(&self) -> bool;

    /// End the input stream.
    async fn end_input(&mut self) -> Result<(), ClaudeSdkError>;
}
