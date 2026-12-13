//! Core domain models shared by every Taiga crate.
//!
//! This crate is UI-free and I/O-free on purpose: it only holds the types
//! that describe anime, episodes, library entries and the online services
//! Taiga can sync with.
//!
//! Numeric values for the enums mirror Taiga v1's XML data format so that
//! the v1 importer can map them one-to-one.

mod anime;
mod anime_util;
mod date;
mod enums;
mod history;
mod library;
mod service;

pub use anime::Anime;
pub use anime_util::{
    MAX_EPISODE_COUNT, airing_status, estimate_last_aired_episode, is_aired_yet,
    is_valid_episode_count, is_valid_episode_number, is_valid_episode_number_watched,
    last_episode_number,
};
pub use date::{Date, is_valid_date};
pub use enums::{AgeRating, MyStatus, QueueMode, SeriesStatus, SeriesType};
pub use history::{HistoryItem, QueueItem};
pub use library::LibraryEntry;
pub use service::ServiceId;
