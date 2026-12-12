//! Core domain models shared by every Taiga crate.
//!
//! This crate is UI-free and I/O-free on purpose: it only holds the types
//! that describe anime, episodes, library entries and the online services
//! Taiga can sync with.
//!
//! Numeric values for the enums mirror Taiga v1's XML data format so that
//! the v1 importer can map them one-to-one.

mod anime;
mod enums;
mod history;
mod library;
mod service;

pub use anime::Anime;
pub use enums::{AgeRating, MyStatus, QueueMode, SeriesStatus, SeriesType};
pub use history::{HistoryItem, QueueItem};
pub use library::LibraryEntry;
pub use service::ServiceId;
