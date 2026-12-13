//! Playback and streaming detection, ported from Taiga v1's
//! `track/media.cpp`, `track/media_stream.cpp` and `track/monitor.cpp`.
//!
//! v1 talks to `anisthesia`, which walks the window tree and reads titles
//! off it. That is unavoidably platform specific (Win32 messages, X11
//! window properties, the Accessibility API on macOS), so it sits behind
//! the [`MediaDetector`] trait; [`NoopDetector`] is what the portable
//! crates use until a platform backend lands.
//!
//! The other half of the job — turning a browser page title into an anime
//! title — is plain string work and lives here for real. It is a port of
//! `media_stream.cpp`: the provider table, the per-provider title
//! patterns, and the browser-chrome noise v1 strips before parsing.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::normalize::replace_string;

////////////////////////////////////////////////////////////////////////////////
// Provider table

/// v1's `track::recognition::Stream`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stream {
    Animelab,
    Adn,
    Ann,
    Bilibili,
    Jellyfin,
    Plex,
    RokuChannel,
    Tubi,
    Veoh,
    Viz,
    Vrv,
    Wakanim,
    Yahoo,
    Youtube,
}

/// v1's `StreamData`, with the regexes kept as source text so that a
/// settings page can list them without paying for compilation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamData {
    pub id: Stream,
    /// Display name, as v1's settings dialog shows it.
    pub name: &'static str,
    /// Where the provider is watched from.
    pub url: &'static str,
    /// Matches the address of a watch page (v1's `url_pattern`).
    pub url_pattern: &'static str,
    /// Digs the anime title out of the page title (v1's `title_pattern`).
    pub title_pattern: &'static str,
}

/// Every provider v1 knows about, in the order v1 tries them.
pub static STREAM_DATA: &[StreamData] = &[
    StreamData {
        id: Stream::Animelab,
        name: "AnimeLab",
        url: "https://www.animelab.com",
        url_pattern: r"animelab\.com/player/",
        title_pattern: "AnimeLab - (.+)",
    },
    StreamData {
        id: Stream::Adn,
        name: "Anime Digital Network",
        url: "https://animedigitalnetwork.fr/video/",
        url_pattern: r"animedigitalnetwork.fr/video/[^/]+/[0-9]+",
        title_pattern: "(.+) - streaming -.* ADN",
    },
    StreamData {
        id: Stream::Ann,
        name: "Anime News Network",
        url: "https://www.animenewsnetwork.com/video/",
        url_pattern: r"animenewsnetwork\.(?:com|cc)/video/[0-9]+",
        title_pattern: "(.+) - Anime News Network",
    },
    StreamData {
        id: Stream::Bilibili,
        name: "Bilibili",
        url: "https://www.bilibili.tv/en/anime",
        url_pattern: r"bilibili.tv/[^/]+/play/[0-9]+",
        title_pattern: "(.+) - Bilibili",
    },
    StreamData {
        id: Stream::Jellyfin,
        name: "Jellyfin Web App",
        url: "https://jellyfin.org",
        url_pattern: r"^.+/web/(?:index\.html)?#!/video",
        title_pattern: "Jellyfin|(.+)",
    },
    StreamData {
        id: Stream::Plex,
        name: "Plex Web App",
        url: "https://www.plex.tv",
        url_pattern: concat!(
            r"^app\.plex\.tv/desktop|",
            r"^[^/]*?plex\.tv/web/|",
            r"^localhost:32400/web/|",
            r"^\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}:32400/web/|",
            r"^plex\.[a-z0-9-]+\.[a-z0-9-]+|",
            r"^[^/]*[a-z0-9-]+\.[a-z0-9-]+/plex",
        ),
        title_pattern: "Plex|(?:▶ )?(.+)",
    },
    StreamData {
        id: Stream::RokuChannel,
        name: "Roku Channel",
        url: "https://therokuchannel.roku.com",
        url_pattern: r"therokuchannel\.roku\.com/watch/.+",
        title_pattern: r"Watch (.+) Online for Free \| The Roku Channel \| Roku",
    },
    StreamData {
        id: Stream::Tubi,
        name: "Tubi",
        url: "https://tubitv.com",
        url_pattern: r"tubitv\.com/tv-shows/.+",
        title_pattern: r"Watch (.+) - Free TV Shows \| Tubi",
    },
    StreamData {
        id: Stream::Veoh,
        name: "Veoh",
        url: "http://www.veoh.com",
        url_pattern: r"veoh\.com/watch/",
        title_pattern: r"Watch Videos Online \| (.+) \| Veoh\.com",
    },
    StreamData {
        id: Stream::Viz,
        name: "VIZ",
        url: "https://www.viz.com/watch",
        url_pattern: r"viz\.com/watch/streaming/[^/]+-(?:episode-[0-9]+|movie)/",
        title_pattern: "(.+) // VIZ",
    },
    StreamData {
        id: Stream::Vrv,
        name: "VRV",
        url: "https://vrv.co",
        url_pattern: r"vrv\.co/watch/",
        title_pattern: "(.+) - Watch on VRV",
    },
    StreamData {
        id: Stream::Wakanim,
        name: "Wakanim",
        url: "https://www.wakanim.tv",
        url_pattern: r"wakanim\.tv/[^/]+/v2/catalogue/episode/[^/]+/",
        title_pattern: r"(.+) (?:auf|on|sur) Wakanim\.TV.*",
    },
    StreamData {
        id: Stream::Yahoo,
        name: "Yahoo View",
        url: "https://view.yahoo.com",
        url_pattern: r"view.yahoo.com/show/[^/]+/episode/[^/]+/",
        title_pattern: r"Watch .+ Free Online - (.+) \| Yahoo View",
    },
    StreamData {
        id: Stream::Youtube,
        name: "YouTube",
        url: "https://www.youtube.com",
        url_pattern: r"youtube\.com/watch",
        title_pattern: "YouTube|(?:▶ )?(.+) - YouTube",
    },
];

/// The compiled form of [`STREAM_DATA`], built on first use.
///
/// v1 keeps the `std::regex` objects inside the table itself; doing the
/// same here would mean a lazily-initialised static full of `Regex`, so
/// the two live in parallel maps keyed by [`Stream`].
fn compiled() -> &'static BTreeMap<Stream, Compiled> {
    static COMPILED: OnceLock<BTreeMap<Stream, Compiled>> = OnceLock::new();
    COMPILED.get_or_init(|| {
        STREAM_DATA
            .iter()
            .map(|data| {
                (
                    data.id,
                    Compiled {
                        // v1 runs `regex_search` over the address...
                        url: Regex::new(data.url_pattern).expect("valid url pattern"),
                        // ...and `regex_match` over the page title, so the
                        // pattern has to cover the whole string.
                        title: Regex::new(&format!("^(?:{})$", data.title_pattern))
                            .expect("valid title pattern"),
                    },
                )
            })
            .collect()
    })
}

struct Compiled {
    url: Regex,
    title: Regex,
}

fn compiled_for(id: Stream) -> &'static Compiled {
    compiled().get(&id).expect("every stream is compiled")
}

////////////////////////////////////////////////////////////////////////////////
// Provider lookup

/// Finds the provider a watch page belongs to, after v1's
/// `FindStreamFromUrl` has dropped the scheme.
///
/// v1 also consults the per-provider enable setting here; every provider
/// defaults to on, and those settings are not wired up yet, so this
/// returns the first match regardless.
pub fn find_stream_from_url(url: &str) -> Option<&'static StreamData> {
    // v1 erases "http://" first and "https://" second; neither prefix
    // can strip the other, so the order only matters for `http://`.
    let stripped = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);

    if stripped.is_empty() {
        return None;
    }

    STREAM_DATA
        .iter()
        .find(|data| compiled_for(data.id).url.is_match(stripped))
}

/// v1's `GetTitleFromStreamingMediaProvider`: turns a page title into an
/// anime title, or reports that the page is not worth parsing.
pub fn streaming_title(url: &str, title: &str) -> Option<String> {
    let data = find_stream_from_url(url)?;
    let mut title = title.to_owned();
    clean_stream_title(data, &mut title);
    (!title.is_empty()).then_some(title)
}

////////////////////////////////////////////////////////////////////////////////
// Title cleanup

/// v1's `ApplyStreamTitleFormat`: applies the provider's title pattern
/// and keeps the first non-empty capture group.
fn apply_stream_title_format(data: &StreamData, title: &mut String) -> bool {
    let Some(captures) = compiled_for(data.id).title.captures(title) else {
        return false;
    };

    for index in 1..captures.len() {
        if let Some(group) = captures.get(index)
            && !group.as_str().is_empty()
        {
            *title = group.as_str().to_owned();
            return true;
        }
    }

    // The pattern matched, but every group came out empty.
    title.clear();
    true
}

/// v1's `CleanStreamTitle`: format first, then fix up the handful of
/// providers whose titles need more than a capture group.
fn clean_stream_title(data: &StreamData, title: &mut String) {
    if !apply_stream_title_format(data, title) {
        return;
    }

    match data.id {
        Stream::Adn => {
            *title = title.replace(" : ", " - ");
        }
        Stream::Ann => {
            *title = ann_uncut().replace_all(title, "").into_owned();
        }
        Stream::Plex => {
            *title = title.replace(" · ", "");
        }
        Stream::RokuChannel | Stream::Tubi => {
            *title = season_episode()
                .replace_all(title, " S${1}E${2} ")
                .into_owned();
        }
        Stream::Vrv => {
            // v1 replaces only the first occurrence.
            replace_string(title, ": EP ", " - EP ", false, false);
        }
        Stream::Wakanim => {
            let Some(captures) = wakanim().captures(title) else {
                return;
            };
            let number = captures.get(1).map_or("", |group| group.as_str());
            let name = captures.get(2).map_or("", |group| group.as_str());
            *title = if number.is_empty() {
                name.to_owned()
            } else {
                format!("{name} - Episode {number}")
            };
        }
        _ => {}
    }
}

/// v1's `" \\((?:s|d)(?:, uncut)?\\)"`.
static ANN_UNCUT: OnceLock<Regex> = OnceLock::new();

/// v1's `" S(\\d+):E(\\d+) "`.
static SEASON_EPISODE: OnceLock<Regex> = OnceLock::new();

/// v1's Wakanim re-format pattern.
static WAKANIM: OnceLock<Regex> = OnceLock::new();

fn ann_uncut() -> &'static Regex {
    ANN_UNCUT.get_or_init(|| Regex::new(r" \((?:s|d)(?:, uncut)?\)").expect("valid pattern"))
}

fn season_episode() -> &'static Regex {
    SEASON_EPISODE.get_or_init(|| Regex::new(r" S(\d+):E(\d+) ").expect("valid pattern"))
}

fn wakanim() -> &'static Regex {
    WAKANIM.get_or_init(|| {
        Regex::new(r"^(?:Episode (\d+)|Film|Movie) - (?:ENGDUB - )?(.+)$").expect("valid pattern")
    })
}

////////////////////////////////////////////////////////////////////////////////
// Browser titles

/// Page titles v1 recognises as "nothing is playing" (v1's
/// `IgnoreCommonWebBrowserTitles`).
const COMMON_TITLES: &[&str] = &[
    "Blank Page",           // Internet Explorer
    "InPrivate",            // Internet Explorer
    "New Tab",              // Chrome, Firefox
    "Private Browsing",     // Firefox
    "Private browsing",     // Opera
    "Problem loading page", // Firefox
    "Speed Dial",           // Opera
    "Untitled",             // Chrome
];

/// Suffixes v1 treats as "nothing is playing".
const COMMON_TITLE_SUFFIXES: &[&str] = &[
    " - Crashed",       // Chrome
    " - Network error", // Chrome
];

/// Suffixes v1 trims off a live title (v1's
/// `RemoveCommonWebBrowserAffixes`). Chrome is available in 50+ languages,
/// so only the English ones are listed.
const COMMON_TITLE_AFFIXES: &[&str] = &[
    " - Audio muted",   // Chrome
    " - Audio playing", // Chrome
];

/// v1's `NormalizeWebBrowserTitle`: drops browser chrome noise so what is
/// left is worth handing to the parser.
pub fn normalize_web_browser_title(url: &str, title: &mut String) {
    ignore_common_web_browser_titles(url, title);
    remove_common_web_browser_affixes(title);
}

/// v1's `IgnoreCommonWebBrowserTitles`.
fn ignore_common_web_browser_titles(address: &str, title: &mut String) {
    let has_http_scheme = |text: &str| text.starts_with("http://") || text.starts_with("https://");

    // Chrome puts the host at the front of the window title.
    if !address.is_empty() {
        let host = url_host(address);
        if !host.is_empty() && title.starts_with(&host) {
            title.clear();
        }
    }
    if has_http_scheme(title) {
        title.clear();
    }
    if COMMON_TITLES.contains(&title.as_str()) {
        title.clear();
    }
    if COMMON_TITLE_SUFFIXES
        .iter()
        .any(|suffix| title.ends_with(suffix))
    {
        title.clear();
    }
}

/// v1's `RemoveCommonWebBrowserAffixes`.
fn remove_common_web_browser_affixes(title: &mut String) {
    for affix in COMMON_TITLE_AFFIXES {
        if let Some(stripped) = title.strip_suffix(affix) {
            *title = stripped.to_owned();
        }
    }
}

/// The host part of an address.
///
/// v1 runs this through `hypp::uri`, which rejects anything that is not a
/// well-formed URI and yields an empty host then. This is a small
/// approximation of the same thing: strip the scheme, the path, the query
/// and the fragment, then any userinfo and port.
fn url_host(address: &str) -> String {
    let without_scheme = address
        .strip_prefix("http://")
        .or_else(|| address.strip_prefix("https://"))
        .unwrap_or(address);

    let authority = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = authority.split(':').next().unwrap_or_default();

    host.to_owned()
}

////////////////////////////////////////////////////////////////////////////////
// Detector

/// Whether a detected player is a plain media player or a web browser
/// (v1's `anisthesia::PlayerType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerKind {
    /// v1's `PlayerType::Default`: the reported title is a file path.
    Default,
    /// v1's `PlayerType::WebBrowser`: the reported title is a page title.
    WebBrowser,
}

/// One running player, as v1's monitor loop sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerStatus {
    /// Player name, e.g. `"MPC-HC"`.
    pub player: String,
    pub kind: PlayerKind,
    /// File path ([`PlayerKind::Default`]) or page title
    /// ([`PlayerKind::WebBrowser`]).
    pub title: String,
    /// Page address; empty for non-browser players.
    pub url: String,
}

impl PlayerStatus {
    /// The title v1 would hand to the parser, after normalization.
    pub fn recognized_title(&self) -> Option<String> {
        match self.kind {
            PlayerKind::Default => (!self.title.is_empty()).then(|| self.title.clone()),
            PlayerKind::WebBrowser => {
                let mut title = self.title.clone();
                normalize_web_browser_title(&self.url, &mut title);
                (!title.is_empty()).then_some(title)
            }
        }
    }

    /// `ParseOptions::streaming_media` for this player.
    pub fn is_streaming(&self) -> bool {
        self.kind == PlayerKind::WebBrowser
    }
}

/// Where the running-player info comes from.
///
/// v1's `MediaPlayers::CheckRunningPlayers` reads window titles through
/// `anisthesia`; the equivalent here has to be written per platform, so
/// the trait exists to keep that detail out of the tracking code.
pub trait MediaDetector {
    /// The player that is running right now, if any (v1's
    /// `MediaPlayers::CheckRunningPlayers`).
    fn detect_players(&mut self) -> Option<PlayerStatus> {
        None
    }

    /// v1's `GetTitleFromStreamingMediaProvider`.
    fn detect_streaming_title(&self, url: &str, title: &str) -> Option<String> {
        streaming_title(url, title)
    }
}

/// A detector that never sees a player.
///
/// Everything else still works: streaming titles are plain string work
/// and stay available through [`MediaDetector::detect_streaming_title`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoopDetector;

impl MediaDetector for NoopDetector {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_are_found_by_their_watch_url() {
        assert_eq!(
            find_stream_from_url("https://www.youtube.com/watch?v=abc").map(|data| data.id),
            Some(Stream::Youtube)
        );
        // The scheme is irrelevant, and so is everything around it.
        assert_eq!(
            find_stream_from_url("http://tubitv.com/tv-shows/1").map(|data| data.id),
            Some(Stream::Tubi)
        );
        assert_eq!(
            find_stream_from_url("https://app.plex.tv/desktop").map(|data| data.id),
            Some(Stream::Plex)
        );
        assert_eq!(
            find_stream_from_url("https://example.com/watch").map(|data| data.id),
            None
        );
        assert_eq!(find_stream_from_url("https://").map(|data| data.id), None);
        assert_eq!(find_stream_from_url("").map(|data| data.id), None);
    }

    #[test]
    fn title_patterns_pull_out_the_first_non_empty_group() {
        assert_eq!(
            streaming_title("https://www.youtube.com/watch?v=abc", "Foo - YouTube").as_deref(),
            Some("Foo")
        );
        assert_eq!(
            streaming_title(
                "https://www.animenewsnetwork.com/video/1",
                "Foo - Anime News Network"
            )
            .as_deref(),
            Some("Foo")
        );
        // A page from an unknown provider is not worth parsing.
        assert_eq!(
            streaming_title("https://example.com/", "Foo - YouTube"),
            None
        );
        // A known provider whose pattern does not fit keeps the raw title:
        // v1 only empties it when the pattern matched but captured nothing.
        assert_eq!(
            streaming_title("https://www.youtube.com/watch?v=abc", "Nothing").as_deref(),
            Some("Nothing")
        );
    }

    #[test]
    fn a_matched_pattern_with_nothing_captured_yields_no_title() {
        // v1 keeps the successful match but empties the title, which then
        // fails the `!title.empty()` check.
        assert_eq!(
            streaming_title("https://www.youtube.com/watch?v=abc", "YouTube").as_deref(),
            None
        );
    }

    #[test]
    fn adn_colons_become_dashes() {
        assert_eq!(
            streaming_title(
                "https://animedigitalnetwork.fr/video/series/123",
                "Foo : Bar - streaming - ADN"
            )
            .as_deref(),
            Some("Foo - Bar")
        );
    }

    #[test]
    fn ann_uncut_markers_are_dropped() {
        assert_eq!(
            streaming_title(
                "https://www.animenewsnetwork.com/video/1",
                "Foo (s, uncut) - Anime News Network"
            )
            .as_deref(),
            Some("Foo")
        );
    }

    #[test]
    fn plex_titles_are_normalized() {
        // The `▶ ` prefix is optional, so it goes away with the match.
        assert_eq!(
            streaming_title("http://localhost:32400/web/index.html", "▶ Foo").as_deref(),
            Some("Foo")
        );
        // A bare "Plex" carries no title, so v1 clears it.
        assert_eq!(
            streaming_title("http://localhost:32400/web/index.html", "Plex").as_deref(),
            None
        );
        // v1 captures the whole title first and only then drops Plex's
        // middle dot, which concatenates whatever it separated.
        assert_eq!(
            streaming_title("http://localhost:32400/web/index.html", "Foo · Bar").as_deref(),
            Some("FooBar")
        );
    }

    #[test]
    fn tubi_and_roku_episode_markers_are_normalized() {
        // v1's pattern is ` S(\d+):E(\d+) `, which needs a space on both
        // sides of the marker.
        assert_eq!(
            streaming_title(
                "https://tubitv.com/tv-shows/1",
                "Watch Foo S1:E2 - Part 2 - Free TV Shows | Tubi"
            )
            .as_deref(),
            Some("Foo S1E2 - Part 2")
        );
        // Tubi's usual `S1:Ep2` form has an extra `p`, which that pattern
        // does not match, so v1 leaves it alone.
        assert_eq!(
            streaming_title(
                "https://tubitv.com/tv-shows/1",
                "Watch Foo S1:Ep2 - Free TV Shows | Tubi"
            )
            .as_deref(),
            Some("Foo S1:Ep2")
        );
        assert_eq!(
            streaming_title(
                "https://therokuchannel.roku.com/watch/1",
                "Watch Foo S1:E2 - Trailer Online for Free | The Roku Channel | Roku"
            )
            .as_deref(),
            Some("Foo S1E2 - Trailer")
        );
    }

    #[test]
    fn vrv_only_rewrites_the_first_episode_marker() {
        assert_eq!(
            streaming_title("https://vrv.co/watch/1", ": EP Foo - Watch on VRV").as_deref(),
            Some(" - EP Foo")
        );
    }

    #[test]
    fn wakanim_titles_are_reassembled() {
        assert_eq!(
            streaming_title(
                "https://www.wakanim.tv/en/v2/catalogue/episode/1/",
                "Episode 3 - ENGDUB - Foo on Wakanim.TV"
            )
            .as_deref(),
            Some("Foo - Episode 3")
        );
        assert_eq!(
            streaming_title(
                "https://www.wakanim.tv/en/v2/catalogue/episode/1/",
                "Movie - Foo on Wakanim.TV"
            )
            .as_deref(),
            Some("Foo")
        );
    }

    #[test]
    fn browser_chrome_noise_is_stripped() {
        let mut title = String::from("New Tab");
        normalize_web_browser_title("https://example.com/", &mut title);
        assert_eq!(title, "");

        // Chrome prefixes the host.
        let mut title = String::from("example.com - YouTube");
        normalize_web_browser_title("https://example.com/", &mut title);
        assert_eq!(title, "");

        // So does a bare address.
        let mut title = String::from("example.com/somewhere");
        normalize_web_browser_title("example.com/somewhere", &mut title);
        assert_eq!(title, "");

        let mut title = String::from("https://example.com/");
        normalize_web_browser_title("", &mut title);
        assert_eq!(title, "");

        let mut title = String::from("Foo - Crashed");
        normalize_web_browser_title("https://example.com/", &mut title);
        assert_eq!(title, "");
    }

    #[test]
    fn browser_audio_state_is_trimmed_but_content_is_not() {
        let mut title = String::from("Foo - Audio playing");
        normalize_web_browser_title("https://example.com/", &mut title);
        assert_eq!(title, "Foo");

        let mut title = String::from("Foo - Bar");
        normalize_web_browser_title("https://example.com/", &mut title);
        assert_eq!(title, "Foo - Bar");
    }

    #[test]
    fn url_host_handles_schemes_userinfo_and_ports() {
        assert_eq!(url_host("https://www.example.com/a/b"), "www.example.com");
        assert_eq!(url_host("http://localhost:32400/web"), "localhost");
        assert_eq!(url_host("example.com/path"), "example.com");
        assert_eq!(url_host("user:pass@example.com/"), "example.com");
        assert_eq!(url_host("https://example.com"), "example.com");
        assert_eq!(url_host(""), "");
    }

    #[test]
    fn a_noop_detector_reports_no_player_but_still_reads_titles() {
        let mut detector = NoopDetector;
        assert_eq!(detector.detect_players(), None);
        assert_eq!(
            detector
                .detect_streaming_title("https://www.youtube.com/watch?v=abc", "Foo - YouTube")
                .as_deref(),
            Some("Foo")
        );
    }

    #[test]
    fn player_status_maps_onto_recognition_options() {
        let player = PlayerStatus {
            player: "MPC-HC".to_owned(),
            kind: PlayerKind::Default,
            title: r"C:\anime\Foo - 01.mkv".to_owned(),
            url: String::new(),
        };
        assert!(!player.is_streaming());
        assert_eq!(
            player.recognized_title().as_deref(),
            Some(r"C:\anime\Foo - 01.mkv")
        );

        let browser = PlayerStatus {
            player: "Chrome".to_owned(),
            kind: PlayerKind::WebBrowser,
            title: "New Tab".to_owned(),
            url: "https://example.com/".to_owned(),
        };
        assert!(browser.is_streaming());
        assert_eq!(browser.recognized_title(), None);
    }
}
