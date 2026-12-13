//! Library synchronization engine.
//!
//! Connects the three lower layers:
//!
//! ```text
//! taiga-services (API clients)  <── flush ──┐
//!                                          ├── taiga-sync
//! taiga-storage  (SQLite)       <── pull ───┘
//! ```
//!
//! * [`pull`] downloads a service's library into SQLite (merge/upsert —
//!   local rows are never deleted by a pull).
//! * [`flush`] pushes pending [`taiga_core::QueueItem`]s to the service
//!   in chronological order and removes each one after it was applied, so
//!   a failure keeps the rest of the queue for the next attempt.

mod flush;
mod pull;

#[cfg(test)]
pub(crate) mod test_support;

pub use flush::{FlushError, FlushReport, flush_queue};
pub use pull::{PullReport, pull_library};

/// Error type of the synchronization engine.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Service(#[from] taiga_services::Error),

    #[error(transparent)]
    Storage(#[from] taiga_storage::Error),
}
