//! Online service integrations.
//!
//! Defines the [`Service`] trait and ships implementations for AniList
//! (GraphQL + OAuth2 implicit grant) and MyAnimeList (REST v2 + OAuth2
//! authorization code with PKCE). Kitsu from Taiga v1 is deliberately
//! dropped; AniDB is pending the HTTP+UDP spike.

pub mod anilist;
pub mod error;
mod http;
pub mod myanimelist;
pub mod oauth;
pub mod service;

pub use error::{Error, Result};
pub use service::{EntryUpdate, LibraryItem, Service};
