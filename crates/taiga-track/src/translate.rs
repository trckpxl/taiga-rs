//! String-to-enum translations ported from Taiga v1's `ui/translate/anime.cpp`.

use taiga_core::SeriesType;

/// v1's `TranslateType(const std::wstring&)`: maps an Anitomy `type`
/// keyword to a [`SeriesType`], case-insensitively.
///
/// Note that `oad`, `sp` and `specials` are *not* in v1's table, so they
/// translate to [`SeriesType::Unknown`] and therefore never earn a
/// [`crate::bonus_score`] bonus.
pub fn translate_type(value: &str) -> SeriesType {
    match value.to_ascii_lowercase().as_str() {
        "tv" => SeriesType::Tv,
        "ova" | "oav" => SeriesType::Ova,
        "movie" | "gekijouban" => SeriesType::Movie,
        "special" => SeriesType::Special,
        "ona" => SeriesType::Ona,
        "music" => SeriesType::Music,
        _ => SeriesType::Unknown,
    }
}

/// v1's `TranslateType(anime::SeriesType)` (the reverse direction).
pub fn translate_type_back(value: SeriesType) -> &'static str {
    match value {
        SeriesType::Unknown => "Unknown",
        SeriesType::Tv => "TV",
        SeriesType::Ova => "OVA",
        SeriesType::Movie => "Movie",
        SeriesType::Special => "Special",
        SeriesType::Ona => "ONA",
        SeriesType::Music => "Music",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_keywords_map_like_v1() {
        assert_eq!(translate_type("tv"), SeriesType::Tv);
        assert_eq!(translate_type("TV"), SeriesType::Tv);
        assert_eq!(translate_type("ova"), SeriesType::Ova);
        assert_eq!(translate_type("oav"), SeriesType::Ova);
        assert_eq!(translate_type("movie"), SeriesType::Movie);
        assert_eq!(translate_type("gekijouban"), SeriesType::Movie);
        assert_eq!(translate_type("special"), SeriesType::Special);
        assert_eq!(translate_type("ona"), SeriesType::Ona);
        assert_eq!(translate_type("music"), SeriesType::Music);
    }

    #[test]
    fn keywords_outside_the_v1_table_are_unknown() {
        // Deliberate: v1's table has no entries for these.
        assert_eq!(translate_type("oad"), SeriesType::Unknown);
        assert_eq!(translate_type("sp"), SeriesType::Unknown);
        assert_eq!(translate_type("specials"), SeriesType::Unknown);
        assert_eq!(translate_type(""), SeriesType::Unknown);
        assert_eq!(translate_type("web"), SeriesType::Unknown);
    }

    #[test]
    fn reverse_translation_covers_every_value() {
        for value in [
            SeriesType::Unknown,
            SeriesType::Tv,
            SeriesType::Ova,
            SeriesType::Movie,
            SeriesType::Special,
            SeriesType::Ona,
            SeriesType::Music,
        ] {
            let text = translate_type_back(value);
            if value == SeriesType::Unknown {
                assert_eq!(text, "Unknown");
            } else {
                assert_eq!(translate_type(text), value, "{value:?}");
            }
        }
    }
}
