//! String similarity helpers used by the recognition engine.
//!
//! Direct ports of Taiga v1's `base/string.cpp`: trigram generation and
//! comparison, Jaro-Winkler, Levenshtein similarity, longest common
//! subsequence and the `CustomScore` heuristic from
//! `track/recognition_score.cpp`.

/// A three-character window over a normalized title.
pub type Trigram = [char; 3];

/// Sorted list of trigrams, matching v1's `trigram_container_t`.
pub type Trigrams = Vec<Trigram>;

/// Builds the sorted trigram multiset of `input`.
///
/// Strings shorter than three characters produce a single, NUL-padded
/// trigram, exactly like v1's `GetTrigrams`.
pub fn get_trigrams(input: &str) -> Trigrams {
    const N: usize = 3;
    let chars: Vec<char> = input.chars().collect();

    if chars.len() <= N {
        let mut buffer = ['\0'; N];
        for (slot, ch) in buffer.iter_mut().zip(chars.iter()) {
            *slot = *ch;
        }
        return vec![buffer];
    }

    let mut trigrams = Vec::with_capacity(chars.len() - N + 1);
    for window in chars.windows(N) {
        trigrams.push([window[0], window[1], window[2]]);
    }
    trigrams.sort_unstable();
    trigrams
}

/// Sørensen-Dice coefficient over trigram multisets
/// (v1's `CompareTrigrams`): `|A ∩ B| / max(|A|, |B|)`.
pub fn compare_trigrams(a: &[Trigram], b: &[Trigram]) -> f64 {
    let denominator = a.len().max(b.len());
    if denominator == 0 {
        return 0.0;
    }
    intersection_count(a, b) as f64 / denominator as f64
}

/// `std::set_intersection` over two sorted slices: counts matched
/// elements, pairing duplicates one-for-one.
fn intersection_count<T: Ord>(a: &[T], b: &[T]) -> usize {
    let (mut i, mut j, mut count) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                count += 1;
                i += 1;
                j += 1;
            }
        }
    }
    count
}

/// Jaro-Winkler similarity in `0..=1`
/// (v1's `JaroWinklerDistance`, based on Miguel Serrano's implementation).
pub fn jaro_winkler(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let len1 = a.len() as i64;
    let len2 = b.len() as i64;

    if len1 == 0 || len2 == 0 {
        return 0.0;
    }

    let mut in_a = vec![false; a.len()];
    let mut in_b = vec![false; b.len()];
    let mut matches = 0i64;
    let mut transpositions = 0i64;

    // Matching characters, within a window of half the longer string.
    let range = ((len1.max(len2)) / 2 - 1).max(0);
    for i in 0..len2 {
        let start = (i - range).max(0);
        let end = (i + range + 1).min(len1);
        for j in start..end {
            let (j, i) = (j as usize, i as usize);
            if b[i] == a[j] && !in_a[j] {
                in_a[j] = true;
                in_b[i] = true;
                matches += 1;
                break;
            }
        }
    }

    if matches == 0 {
        return 0.0;
    }

    // Half the number of matched characters that appear out of order.
    let mut k = 0usize;
    for i in 0..b.len() {
        if in_b[i] {
            while k < a.len() {
                if in_a[k] {
                    break;
                }
                k += 1;
            }
            if k < a.len() && b[i] != a[k] {
                transpositions += 1;
            }
            k += 1;
        }
    }
    transpositions /= 2;

    let jaro = (matches as f64 / len1 as f64
        + matches as f64 / len2 as f64
        + (matches - transpositions) as f64 / matches as f64)
        / 3.0;

    // Boost by the common prefix, up to four characters.
    let prefix = a
        .iter()
        .zip(b.iter())
        .take(4)
        .take_while(|(x, y)| x == y)
        .count();

    jaro + prefix as f64 * 0.1 * (1.0 - jaro)
}

/// Levenshtein *similarity* in `0..=1` — `1 - distance / max_len`
/// (v1's `LevenshteinDistance` returns a similarity, despite the name).
pub fn levenshtein_similarity(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let len1 = a.len();
    let len2 = b.len();

    if len1 == 0 || len2 == 0 {
        return if len1 == len2 { 1.0 } else { 0.0 };
    }

    let mut previous: Vec<usize> = (0..=len2).collect();
    let mut current = vec![0usize; len2 + 1];

    for (i, &left) in a.iter().enumerate() {
        current[0] = i + 1;
        for j in 0..len2 {
            let substitution = previous[j] + usize::from(left != b[j]);
            current[j + 1] = (1 + current[j]).min(previous[j + 1]).min(substitution);
        }
        std::mem::swap(&mut previous, &mut current);
    }

    let longest = len1.max(len2) as f64;
    1.0 - previous[len2] as f64 / longest
}

/// Length of the longest common subsequence (not substring).
pub fn longest_common_subsequence(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() || b.is_empty() {
        return 0;
    }

    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..a.len() {
        for j in 0..b.len() {
            table[i + 1][j + 1] = if a[i] == b[j] {
                table[i][j] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    table[a.len()][b.len()]
}

/// v1's `CustomScore`: prefix/substring/LCS hybrid used as one of the four
/// scoring signals in `track/recognition_score.cpp`.
pub fn custom_score(a: &str, b: &str) -> f64 {
    let len_min = a.chars().count().min(b.chars().count()) as f64;
    let len_max = a.chars().count().max(b.chars().count()) as f64;
    if len_max == 0.0 {
        return 0.0;
    }
    let length_ratio = len_min / len_max;

    if a.starts_with(b) || b.starts_with(a) {
        return length_ratio;
    }
    if a.contains(b) || b.contains(a) {
        return length_ratio * 0.9;
    }

    let lcs = longest_common_subsequence(a, b) as f64;
    let mut score = lcs / len_max * 0.8;

    // Shared prefix, weighted a little lower still.
    let prefix = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    if prefix > 0 {
        score = score.max(prefix as f64 / len_min * 0.7);
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn trigrams_are_sorted_and_padded() {
        assert_eq!(get_trigrams("abcd"), vec![['a', 'b', 'c'], ['b', 'c', 'd']]);
        // Short inputs collapse into one NUL-padded trigram (v1 behaviour).
        assert_eq!(get_trigrams("ab"), vec![['a', 'b', '\0']]);
        assert_eq!(get_trigrams(""), vec![['\0', '\0', '\0']]);
    }

    #[test]
    fn trigram_comparison_is_dice_coefficient() {
        let a = get_trigrams("steins gate");
        let b = get_trigrams("steins gate");
        assert!((compare_trigrams(&a, &b) - 1.0).abs() < f64::EPSILON);

        let c = get_trigrams("steins gate 0");
        let shared = compare_trigrams(&a, &c);
        assert!(shared > 0.5 && shared < 1.0, "{shared}");
        assert_eq!(compare_trigrams(&[], &[]), 0.0);
    }

    #[test]
    fn identical_strings_score_one() {
        assert!((jaro_winkler("steins gate", "steins gate") - 1.0).abs() < 1e-9);
        assert!((levenshtein_similarity("abc", "abc") - 1.0).abs() < f64::EPSILON);
        assert_eq!(custom_score("abc", "abc"), 1.0);
    }

    #[test]
    fn empty_strings_are_handled() {
        assert_eq!(jaro_winkler("", "abc"), 0.0);
        assert_eq!(jaro_winkler("abc", ""), 0.0);
        assert_eq!(levenshtein_similarity("", "abc"), 0.0);
        assert_eq!(custom_score("", ""), 0.0);
        assert_eq!(longest_common_subsequence("", "abc"), 0);
    }

    #[test]
    fn jaro_winkler_is_symmetric() {
        let a = chars("steins gate");
        let b = chars("steins;gate");
        // Call the slice-level helpers through the string API.
        let ab = jaro_winkler("steins gate", "steins;gate");
        let ba = jaro_winkler("steins;gate", "steins gate");
        assert!((ab - ba).abs() < 1e-12, "{ab} vs {ba}");
        assert!(ab > 0.8 && ab < 1.0, "{ab}");
        assert_eq!(a.len(), b.len());
    }

    #[test]
    fn levenshtein_penalises_edit_distance() {
        let similar = levenshtein_similarity("steins gate", "steinsgate");
        let distant = levenshtein_similarity("steins gate", "toradora");
        assert!(similar > distant, "{similar} vs {distant}");
        assert!(similar > 0.7);
    }

    #[test]
    fn lcs_counts_subsequence_length() {
        assert_eq!(longest_common_subsequence("abcde", "ace"), 3);
        assert_eq!(longest_common_subsequence("abc", "abc"), 3);
        assert_eq!(longest_common_subsequence("abc", "xyz"), 0);
    }

    #[test]
    fn custom_score_prefers_prefix_matches() {
        let prefix = custom_score("steins gate", "steins");
        let contained = custom_score("steins gate", "gate");
        let unrelated = custom_score("steins gate", "toradora");
        assert!(prefix > contained, "{prefix} vs {contained}");
        assert!(contained > unrelated, "{contained} vs {unrelated}");
        // Substring matches are worth 90% of the length ratio.
        assert!((contained - (4.0 / 11.0) * 0.9).abs() < 1e-9);
    }
}
