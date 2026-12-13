//! Title normalization, ported from Taiga v1's
//! `track/recognition_normalize.cpp`.
//!
//! Both the query title and every cached title run through the same
//! pipeline, so exact matches only have to agree with themselves; the four
//! [`NormalizeKind`] levels differ in how aggressively punctuation and
//! whitespace are stripped, matching v1's `kNormalize*` enum.
//!
//! Known deviations from v1:
//! * `utf8proc` is replaced by `unicode-normalization` (NFKD), a hand
//!   written case fold, a subset of utf8proc's `LUMP` table and Unicode
//!   general-category checks for `STRIPMARK`. v1's `ignored_strings` and
//!   `allowed_delimiters` Anitomy options are not exposed by `anitomy-ng`
//!   (and the former is empty by default in v1).

use unicode_general_category::{GeneralCategory::*, get_general_category};
use unicode_normalization::UnicodeNormalization;

/// How aggressively punctuation is erased (v1's `NormalizationType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NormalizeKind {
    /// Only the pre-pipeline: transliteration, Unicode folding, word
    /// erasures and trimming.
    Minimal,
    /// For trigram comparison: punctuation goes, spaces stay.
    ForTrigrams,
    /// For exact title lookup: punctuation and spaces go.
    ForLookup,
    /// For the scored title store: like `ForLookup`, but the trailing run
    /// of punctuation is erased too.
    Full,
}

/// Runs v1's `Engine::Normalize` over `title`.
///
/// `normalized_before` skips the pre-pipeline when the input already went
/// through it (v1 normalizes one mutable string progressively through the
/// levels).
pub fn normalize(title: &str, kind: NormalizeKind, normalized_before: bool) -> String {
    let mut result = title.to_string();
    let mut modified_tail = false;

    if !normalized_before {
        let unmodified_len = result.chars().count();
        let unmodified_last = result.chars().next_back();

        convert_roman_numbers(&mut result);
        transliterate(&mut result);
        normalize_unicode(&mut result);
        convert_ordinal_numbers(&mut result);
        convert_season_numbers(&mut result);
        erase_unnecessary(&mut result);
        result = result.trim_matches(' ').to_string();

        modified_tail = result.chars().count() != unmodified_len
            && match (result.chars().next_back(), unmodified_last) {
                (Some(new), Some(old)) => new != old,
                // v1 would read past the end of an emptied string here;
                // treating it as a modified tail preserves the intent.
                (None, Some(_)) => true,
                _ => false,
            };
    }

    if kind != NormalizeKind::Minimal {
        erase_punctuation(&mut result, kind, modified_tail);
    }

    if kind < NormalizeKind::Full {
        while replace_string(&mut result, "  ", " ", false, true) {}
    }

    result
}

////////////////////////////////////////////////////////////////////////////////

/// v1's `ConvertRomanNumbers`: Arabic digits that appear as Roman numerals
/// become digits again. `I` and `X` are deliberately absent so that words
/// like "I" or titles ending in "X" are left alone.
fn convert_roman_numbers(str: &mut String) {
    const NUMERALS: [(&str, &str); 11] = [
        ("II", "2"),
        ("III", "3"),
        ("IV", "4"),
        ("V", "5"),
        ("VI", "6"),
        ("VII", "7"),
        ("VIII", "8"),
        ("IX", "9"),
        ("XI", "11"),
        ("XII", "12"),
        ("XIII", "13"),
    ];
    for (numeral, arabic) in NUMERALS {
        replace_string(str, numeral, arabic, true, true);
    }
}

/// v1's `ConvertOrdinalNumbers`: written ordinals become numeric, so that
/// `ConvertSeasonNumbers` can fold "second season" into "2".
fn convert_ordinal_numbers(str: &mut String) {
    const ORDINALS: [(&str, &str); 9] = [
        ("first", "1st"),
        ("second", "2nd"),
        ("third", "3rd"),
        ("fourth", "4th"),
        ("fifth", "5th"),
        ("sixth", "6th"),
        ("seventh", "7th"),
        ("eighth", "8th"),
        ("ninth", "9th"),
    ];
    for (written, numeric) in ORDINALS {
        replace_string(str, written, numeric, true, true);
    }
}

/// v1's `ConvertSeasonNumbers`: "season 2", "2nd season", "series 2" and
/// "s2" all collapse to a bare season number.
fn convert_season_numbers(str: &mut String) {
    const SEASONS: [(&str, [&str; 4]); 6] = [
        ("1", ["1st season", "season 1", "series 1", "s1"]),
        ("2", ["2nd season", "season 2", "series 2", "s2"]),
        ("3", ["3rd season", "season 3", "series 3", "s3"]),
        ("4", ["4th season", "season 4", "series 4", "s4"]),
        ("5", ["5th season", "season 5", "series 5", "s5"]),
        ("6", ["6th season", "season 6", "series 6", "s6"]),
    ];
    for (number, variants) in SEASONS {
        for variant in variants {
            replace_string(str, variant, number, true, true);
        }
    }
}

/// v1's `Transliterate`: character equivalencies that utf8proc's `LUMP`
/// misses, followed by Hepburn-to-Wapuro particle romanizations.
fn transliterate(str: &mut String) {
    let mut out = String::with_capacity(str.len());
    for ch in str.chars() {
        match ch {
            '@' => out.push('a'),                          // "iDOLM@STER"
            '\u{00D7}' => out.push('x'),                   // multiplication sign
            '\u{A789}' => out.push(':'),                   // modifier letter colon
            '\u{014C}' | '\u{014D}' => out.push_str("ou"), // O with macron
            '\u{016B}' => out.push_str("uu"),              // u with macron
            _ => out.push(ch),
        }
    }
    *str = out;

    replace_string(str, "wa", "ha", true, true);
    replace_string(str, "e", "he", true, true);
    replace_string(str, "o", "wo", true, true);
}

/// v1's `NormalizeUnicode`: NFKC-style folding, control/ignorable
/// stripping, combining-mark stripping and case folding, implemented with
/// `unicode-normalization` plus small local tables instead of `utf8proc`.
///
/// After this call the string is lower case (v1 relies on
/// `UTF8PROC_CASEFOLD` for the same guarantee).
fn normalize_unicode(str: &mut String) {
    let mut folded = String::with_capacity(str.len());
    for ch in str.chars() {
        if is_control(ch) || is_default_ignorable(ch) {
            continue;
        }
        match lump_char(ch) {
            Some(lumped) => folded.push_str(lumped),
            None => folded.push(ch),
        }
    }

    let mut out = String::with_capacity(folded.len());
    for ch in folded.nfkd() {
        if is_control(ch) || is_default_ignorable(ch) {
            continue;
        }
        // utf8proc's UTF8PROC_STRIPMARK: drop combining marks (accents
        // revealed by the decomposition above).
        if matches!(
            get_general_category(ch),
            NonspacingMark | SpacingMark | EnclosingMark
        ) {
            continue;
        }
        casefold_char(ch, &mut out);
    }
    *str = out;
}

/// v1's `EraseUnnecessary`: word-level erasures and aliases, all applied
/// whole-word (v1's `ReplaceString` fifth argument).
fn erase_unnecessary(str: &mut String) {
    const REPLACEMENTS: [(&str, &str); 9] = [
        ("&", "and"),
        ("the animation", ""),
        ("the", ""),
        ("episode", ""),
        ("oad", "ova"),
        ("oav", "ova"),
        ("specials", "sp"),
        ("special", "sp"),
        ("(tv)", ""),
    ];
    for (find, replace) in REPLACEMENTS {
        replace_string(str, find, replace, true, true);
    }
}

/// v1's `ErasePunctuation`: removes punctuation (and, depending on the
/// level, whitespace) while optionally preserving the trailing run of
/// removable characters.
fn erase_punctuation(str: &mut String, kind: NormalizeKind, modified_tail: bool) {
    let erase_tail = modified_tail || kind == NormalizeKind::Full;
    let erase_whitespace = kind >= NormalizeKind::ForLookup;

    let chars: Vec<char> = str.chars().collect();
    let is_removable = |ch: char, is_tail: bool| -> bool {
        // Control codes, white-space and punctuation characters.
        if (ch as u32) <= 0xFF && !is_ascii_alphanumeric(ch) {
            match ch {
                ' ' => erase_whitespace,
                ')' | ']' => !is_tail,
                _ => true,
            }
        } else if (ch as u32) > 0x2000 && (ch as u32) < 0x2767 {
            // Unicode stars, hearts, notes, etc.
            true
        } else {
            false
        }
    };

    // With a preserved tail, the region after the last non-removable
    // character is copied verbatim; the body is compacted with `is_tail`
    // cleared, which makes closing brackets removable there.
    let it_end = if erase_tail {
        chars.len()
    } else {
        chars
            .iter()
            .rposition(|&ch| !is_removable(ch, true))
            .map_or(0, |index| index + 1)
    };

    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    out.extend(
        chars[..it_end]
            .iter()
            .copied()
            .filter(|&ch| !is_removable(ch, false)),
    );
    if !erase_tail {
        out.extend_from_slice(&chars[it_end..]);
    }
    *str = out.into_iter().collect();
}

////////////////////////////////////////////////////////////////////////////////

/// v1's `ReplaceString` (whole-word and replace-all flavors): replaces
/// every (or the first) occurrence of `find_this` in `str`, optionally
/// requiring word boundaries around it, and reports whether anything was
/// replaced.
///
/// A non-whole-word match is skipped over without being consumed, exactly
/// like v1's `pos += find_this.length()`.
pub(crate) fn replace_string(
    str: &mut String,
    find_this: &str,
    replace_with: &str,
    whole_word_only: bool,
    replace_all_instances: bool,
) -> bool {
    if find_this.is_empty() || find_this == replace_with {
        return false;
    }

    let source: Vec<char> = str.chars().collect();
    let find: Vec<char> = find_this.chars().collect();
    let replace: Vec<char> = replace_with.chars().collect();
    if source.len() < find.len() {
        return false;
    }

    let matches_at = |index: usize| -> bool {
        index + find.len() <= source.len() && source[index..index + find.len()] == find[..]
    };
    let is_whole_word = |index: usize| -> bool {
        let start_ok = index == 0 || is_word_boundary(source[index - 1]);
        let end = index + find.len();
        start_ok && (end >= source.len() || is_word_boundary(source[end]))
    };

    let mut out: Vec<char> = Vec::with_capacity(source.len());
    let mut found = false;
    let mut index = 0;
    while index < source.len() {
        if matches_at(index) && (!whole_word_only || is_whole_word(index)) {
            let end = index + find.len();
            out.extend_from_slice(&replace);
            index = end;
            found = true;
            if !replace_all_instances {
                out.extend_from_slice(&source[index..]);
                break;
            }
        } else if matches_at(index) {
            // Not a whole word: v1 steps over the candidate.
            let end = index + find.len();
            out.extend_from_slice(&source[index..end]);
            index = end;
        } else {
            out.push(source[index]);
            index += 1;
        }
    }

    *str = out.into_iter().collect();
    found
}

/// v1's word boundary for `ReplaceString`: `iswspace(c) || iswpunct(c)`
/// under the C locale, i.e. ASCII whitespace and ASCII punctuation.
fn is_word_boundary(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0B' | '\x0C') || ch.is_ascii_punctuation()
}

/// ASCII-only alphanumeric test, same as v1's `IsAlphanumericChar`.
fn is_ascii_alphanumeric(ch: char) -> bool {
    ch.is_ascii_digit() || ch.is_ascii_alphabetic()
}

/// utf8proc's `UTF8PROC_LUMP` subset: characters that should compare as
/// their common ASCII equivalent. `None` means "keep as is".
fn lump_char(ch: char) -> Option<&'static str> {
    let mapped = match ch {
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
        | '\u{2212}' => "-",
        '\u{2044}' | '\u{2215}' => "/",
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{02BC}' | '\u{2032}'
        | '\u{2035}' => "'",
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' | '\u{2037}' => "\"",
        '\u{2022}' | '\u{2023}' | '\u{2043}' | '\u{2219}' | '\u{00B7}' | '\u{22C5}' => "*",
        _ => return None,
    };
    Some(mapped)
}

/// Control characters (utf8proc's `UTF8PROC_STRIPCC`).
fn is_control(ch: char) -> bool {
    matches!(ch as u32, 0x00..=0x1F | 0x7F..=0x9F)
}

/// Default-ignorable code points (utf8proc's `UTF8PROC_IGNORE`): zero
/// width characters, variation selectors, BOMs and friends.
fn is_default_ignorable(ch: char) -> bool {
    matches!(
        ch as u32,
        0x00AD
            | 0x034F
            | 0x061C
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2065
            | 0x206A..=0x206F
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF0..=0xFFF8
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    )
}

/// Unicode case folding per character (utf8proc's `UTF8PROC_CASEFOLD`),
/// with the handful of multi-character mappings Rust's lowercasing does
/// not perform.
fn casefold_char(ch: char, out: &mut String) {
    match ch {
        '\u{00DF}' | '\u{1E9E}' => out.push_str("ss"), // sharp s
        '\u{03C2}' => out.push('\u{03C3}'),            // final sigma -> sigma
        _ => out.extend(ch.to_lowercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercases_and_strips_punctuation_for_trigrams() {
        assert_eq!(
            normalize("Steins;Gate", NormalizeKind::ForTrigrams, false),
            "steinsgate"
        );
        // Spaces survive the trigram level...
        assert_eq!(
            normalize("Show Name", NormalizeKind::ForTrigrams, false),
            "show name"
        );
        // ...but not the lookup level.
        assert_eq!(
            normalize("Show Name", NormalizeKind::ForLookup, false),
            "showname"
        );
        assert_eq!(
            normalize("Show Name", NormalizeKind::Full, false),
            "showname"
        );
    }

    #[test]
    fn tail_punctuation_is_preserved_except_at_full_level() {
        // Spaces survive the trigram level, so only the "!" is relevant.
        assert_eq!(
            normalize("Show Name!", NormalizeKind::ForTrigrams, false),
            "show name!"
        );
        assert_eq!(
            normalize("Show Name!", NormalizeKind::ForLookup, false),
            "showname!"
        );
        assert_eq!(
            normalize("Show Name!", NormalizeKind::Full, false),
            "showname"
        );
    }

    #[test]
    fn pre_pipeline_skipped_when_already_normalized() {
        let once = normalize("Steins;Gate", NormalizeKind::ForTrigrams, false);
        assert_eq!(
            normalize(&once, NormalizeKind::ForLookup, true),
            "steinsgate"
        );
        // Without the flag the pipeline would run again (idempotent here,
        // but the tail bookkeeping differs).
        assert_eq!(
            normalize(&once, NormalizeKind::ForLookup, false),
            "steinsgate"
        );
    }

    #[test]
    fn season_phrases_collapse_to_a_number() {
        for input in [
            "Show Season 2",
            "Show 2nd Season",
            "Show Second Season",
            "Show Series 2",
            "Show S2",
        ] {
            assert_eq!(
                normalize(input, NormalizeKind::ForTrigrams, false),
                "show 2",
                "{input}"
            );
        }
    }

    #[test]
    fn roman_numerals_become_digits() {
        assert_eq!(
            normalize("Show II", NormalizeKind::ForTrigrams, false),
            "show 2"
        );
        assert_eq!(
            normalize("Show VIII", NormalizeKind::ForTrigrams, false),
            "show 8"
        );
        // Lower-case "ii" runs before case folding, so it stays put - as in
        // v1, where the conversion is case sensitive.
        assert_eq!(
            normalize("Show ii", NormalizeKind::ForTrigrams, false),
            "show ii"
        );
        // Single "I" and "X" are never treated as numerals.
        assert_eq!(normalize("I", NormalizeKind::ForTrigrams, false), "i");
        assert_eq!(
            normalize("Show X", NormalizeKind::ForTrigrams, false),
            "show x"
        );
    }

    #[test]
    fn unnecessary_words_are_erased_whole_word() {
        assert_eq!(
            normalize("Show The Animation", NormalizeKind::ForTrigrams, false),
            "show"
        );
        // Substrings of words are untouched.
        assert_eq!(
            normalize("Theater", NormalizeKind::ForTrigrams, false),
            "theater"
        );
        assert_eq!(
            normalize("Show OAD", NormalizeKind::ForTrigrams, false),
            "show ova"
        );
    }

    #[test]
    fn unicode_is_folded_and_marks_stripped() {
        assert_eq!(
            normalize("STEINS;GATE", NormalizeKind::ForTrigrams, false),
            "steinsgate"
        );
        assert_eq!(
            normalize("K-ON!", NormalizeKind::ForTrigrams, false),
            "kon!"
        );
        // Colons are punctuation and go at the trigram level.
        assert_eq!(
            normalize("Tokyo Ghoul:re", NormalizeKind::ForTrigrams, false),
            "tokyo ghoulre"
        );
        // Soft hyphens and zero-width spaces disappear.
        assert_eq!(
            normalize(
                "Spy\u{00AD}x\u{200B}Family",
                NormalizeKind::ForTrigrams,
                false
            ),
            "spyxfamily"
        );
        // Fullwidth forms fold to ASCII via NFKD.
        assert_eq!(
            normalize("Ｆｌａｇ", NormalizeKind::ForTrigrams, false),
            "flag"
        );
    }

    #[test]
    fn transliteration_handles_equivalences() {
        assert_eq!(
            normalize("iDOLM@STER", NormalizeKind::ForTrigrams, false),
            "idolmaster"
        );
        assert_eq!(
            normalize(
                "Tasogare Otome \u{00D7} Amnesia",
                NormalizeKind::ForTrigrams,
                false
            ),
            "tasogare otome x amnesia"
        );
        // Whole-word particles only.
        assert_eq!(normalize("e", NormalizeKind::ForTrigrams, false), "he");
        assert_eq!(
            normalize("Steins Gate", NormalizeKind::ForTrigrams, false),
            "steins gate"
        );
    }

    #[test]
    fn double_spaces_collapse_below_full_level() {
        assert_eq!(
            normalize("Show   Name", NormalizeKind::ForTrigrams, false),
            "show name"
        );
    }

    #[test]
    fn replacement_requires_whole_words() {
        let mut text = String::from("theater show");
        // "the" only matches at the start of a word.
        assert!(!replace_string(&mut text, "the", "", true, true));
        assert_eq!(text, "theater show");

        let mut text = String::from("the show");
        assert!(replace_string(&mut text, "the", "", true, true));
        assert_eq!(text, " show");
    }

    #[test]
    fn replacement_can_stop_after_the_first_hit() {
        let mut text = String::from("a a a");
        assert!(replace_string(&mut text, "a", "b", false, false));
        assert_eq!(text, "b a a");
    }

    #[test]
    fn replacement_returns_false_when_nothing_matches() {
        let mut text = String::from("abc");
        assert!(!replace_string(&mut text, "zzz", "x", false, true));
        assert!(!replace_string(&mut text, "", "x", false, true));
        assert!(!replace_string(&mut text, "abc", "abc", false, true));
        assert_eq!(text, "abc");
    }

    #[test]
    fn minimal_level_keeps_punctuation() {
        assert_eq!(
            normalize("Show-Name!", NormalizeKind::Minimal, false),
            "show-name!"
        );
    }

    #[test]
    fn empty_title_stays_empty() {
        assert_eq!(normalize("", NormalizeKind::Full, false), "");
        assert_eq!(normalize("", NormalizeKind::ForLookup, true), "");
    }
}
