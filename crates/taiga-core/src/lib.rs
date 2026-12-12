//! Core domain models shared by every Taiga crate.
//!
//! This crate is UI-free and I/O-free on purpose: it only holds the types
//! that describe anime, episodes, library entries and the online services
//! Taiga can sync with.

/// Online service that Taiga can synchronize a library with.
///
/// Kitsu (present in Taiga v1) is intentionally not part of this rewrite.
/// `AniDB` will only be added once the HTTP+UDP spike concludes positively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceId {
    AniList,
    MyAnimeList,
}

impl ServiceId {
    /// All services currently supported, in menu/display order.
    pub const ALL: [ServiceId; 2] = [ServiceId::AniList, ServiceId::MyAnimeList];

    /// Lowercase identifier used in URLs, file paths and settings.
    pub fn slug(self) -> &'static str {
        match self {
            ServiceId::AniList => "anilist",
            ServiceId::MyAnimeList => "myanimelist",
        }
    }

    /// Human-readable display name.
    pub fn name(self) -> &'static str {
        match self {
            ServiceId::AniList => "AniList",
            ServiceId::MyAnimeList => "MyAnimeList",
        }
    }

    /// Reverse of [`ServiceId::slug`].
    pub fn from_slug(slug: &str) -> Option<ServiceId> {
        ServiceId::ALL.into_iter().find(|s| s.slug() == slug)
    }
}

impl std::fmt::Display for ServiceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_roundtrip() {
        for service in ServiceId::ALL {
            assert_eq!(ServiceId::from_slug(service.slug()), Some(service));
        }
    }

    #[test]
    fn kitsu_is_gone() {
        assert!(ServiceId::from_slug("kitsu").is_none());
    }

    #[test]
    fn display_names() {
        assert_eq!(ServiceId::AniList.to_string(), "AniList");
        assert_eq!(ServiceId::MyAnimeList.to_string(), "MyAnimeList");
    }
}
