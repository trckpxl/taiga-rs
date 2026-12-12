//! Enumerations shared across services.
//!
//! The integer discriminants match Taiga v1's XML format (`<type>`,
//! `<status>`, `<age_rating>`, `library/<status>`), which in turn follow the
//! MyAnimeList/AniList numeric conventions used by the original code
//! (`src/media/anime.h`).

/// Type of an anime series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeriesType {
    #[default]
    Unknown,
    Tv,
    Ova,
    Movie,
    Special,
    Ona,
    Music,
}

/// Airing status of a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeriesStatus {
    #[default]
    Unknown,
    FinishedAiring,
    Airing,
    NotYetAired,
}

/// The user's list status for an anime (v1 `MyStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MyStatus {
    #[default]
    NotInList,
    Watching,
    Completed,
    OnHold,
    Dropped,
    PlanToWatch,
}

/// Age rating of a series (v1 `AgeRating`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgeRating {
    #[default]
    Unknown,
    G,
    Pg,
    Pg13,
    R17,
    R18,
}

/// What a queued sync event does when flushed to the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueueMode {
    Add,
    Delete,
    #[default]
    Update,
}

/// Generates `from_v1`/`to_v1` conversions for enums whose discriminants
/// match Taiga v1's stored integers. Unknown values fall back to `Default`.
macro_rules! v1_from_int {
    ($ty:ty, $($variant:ident),+ $(,)?) => {
        impl $ty {
            /// Maps a v1 integer to this enum; invalid input yields the
            /// default variant instead of failing.
            pub fn from_v1(value: i32) -> Self {
                match value {
                    $(
                        x if x == Self::$variant as i32 => Self::$variant,
                    )*
                    _ => <$ty as Default>::default(),
                }
            }

            /// Encodes this enum back to v1's integer format.
            pub fn to_v1(self) -> i32 {
                self as i32
            }
        }
    };
}

v1_from_int!(SeriesType, Unknown, Tv, Ova, Movie, Special, Ona, Music);
v1_from_int!(SeriesStatus, Unknown, FinishedAiring, Airing, NotYetAired);
v1_from_int!(
    MyStatus,
    NotInList,
    Watching,
    Completed,
    OnHold,
    Dropped,
    PlanToWatch
);
v1_from_int!(AgeRating, Unknown, G, Pg, Pg13, R17, R18);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_values_match_taiga() {
        // Values taken from src/media/anime.h in erengy/taiga.
        assert_eq!(SeriesType::from_v1(1), SeriesType::Tv);
        assert_eq!(SeriesType::from_v1(6), SeriesType::Music);
        assert_eq!(SeriesStatus::from_v1(2), SeriesStatus::Airing);
        assert_eq!(MyStatus::from_v1(1), MyStatus::Watching);
        assert_eq!(MyStatus::from_v1(5), MyStatus::PlanToWatch);
        assert_eq!(AgeRating::from_v1(3), AgeRating::Pg13);
    }

    #[test]
    fn v1_roundtrip() {
        for value in 0..=6 {
            let t = SeriesType::from_v1(value);
            assert_eq!(SeriesType::from_v1(t.to_v1()), t);
        }
        for value in 0..=5 {
            let s = MyStatus::from_v1(value);
            assert_eq!(MyStatus::from_v1(s.to_v1()), s);
        }
    }

    #[test]
    fn unknown_values_fall_back_to_default() {
        assert_eq!(SeriesType::from_v1(99), SeriesType::Unknown);
        assert_eq!(MyStatus::from_v1(-1), MyStatus::NotInList);
        assert_eq!(AgeRating::from_v1(42), AgeRating::Unknown);
    }

    #[test]
    fn queue_mode_strings_match_v1() {
        // v1: "add" / "delete" / anything else is update (see queue.cpp).
        assert_eq!(QueueMode::Add as i32, 0);
        assert_eq!(QueueMode::Delete as i32, 1);
        assert_eq!(QueueMode::Update as i32, 2);
    }
}
