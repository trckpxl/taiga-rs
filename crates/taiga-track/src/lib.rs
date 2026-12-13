//! Tracking: filename recognition (via `anitomy-ng`), anime relations,
//! directory scanning and playback detection across platforms.

mod detector;
mod distance;
mod engine;
mod episode;
mod normalize;
mod parse;
mod relations;
mod scanner;
mod score;
mod translate;
mod validate;

pub use detector::{
    MediaDetector, NoopDetector, PlayerKind, PlayerStatus, STREAM_DATA, Stream, StreamData,
    find_stream_from_url, normalize_web_browser_title, streaming_title,
};
pub use distance::{
    Trigram, Trigrams, compare_trigrams, custom_score, get_trigrams, jaro_winkler,
    levenshtein_similarity,
};
pub use engine::Engine;
pub use episode::{
    Episode, episode_high, episode_low, episode_range, normalize_video_resolution, range_to_string,
    to_int, video_resolution_height, volume_range,
};
pub use normalize::{NormalizeKind, normalize};
pub use parse::{ParseOptions, extend_anime_title, get_title_from_path, join_path, parse};
pub use relations::Relations;
pub use scanner::{
    FileSearch, FileSearchOptions, FileSearchResult, ScanResult, ScanTarget, Scanner,
    folder_exists, scan_available_episodes, scan_available_episodes_quick, scan_library,
    validate_folders,
};
pub use score::{
    EXACT_SCORE, MAX_SCORES, MIN_SCORE, MIN_TRIGRAM_SCORE, ScoreStore, bonus_score,
    collect_trigram_results, decide_winner, score_title,
};
pub use translate::{translate_type, translate_type_back};
pub use validate::{
    MatchOptions, Validator, is_audio_file_extension, is_batch_release, is_valid_anime_type,
    is_valid_anime_type_keyword, is_valid_file_extension, is_valid_file_extension_str,
};
