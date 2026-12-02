//! Pure transcript projection and incremental layout plans.
mod activity;
mod execution;
mod index;
mod rows;
mod update;
mod view;

pub use activity::{AiActivityItem, AiActivityItemState, AiActivityStatus, AiActivitySummary};
pub use execution::AiExecutionGroup;
pub use index::TranscriptIndex;
pub use rows::AiTranscriptRow;
pub use update::{AiTranscriptUpdate, ExternalRowKey, TranscriptInvalidation};
pub use view::{AiAgentStepPresentation, NativeRunSummary, TranscriptView};

#[cfg(test)]
mod tests;
