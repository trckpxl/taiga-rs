# Taiga RS

[![CI](https://github.com/trckpxl/taiga-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/trckpxl/taiga-rs/actions/workflows/ci.yml)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)

Cross-platform anime tracker written in **pure Rust** — a rewrite of
[erengy/taiga](https://github.com/erengy/taiga) (v1.4.1, C++/Win32) targeting
Windows, Linux and macOS.

Taiga automatically detects the anime videos you watch on your computer and
synchronizes your progress with **[AniList](https://anilist.co)** and
**[MyAnimeList](https://myanimelist.net)**.

> Status: **Phase 3 complete** - the recognition engine is in: Anitomy-based
> filename parsing, title scoring against the anime database, anime
> relations, validation, and the directory scanner that records which
> episodes are on disk. Playback/streaming detection is behind a trait with
> a no-op implementation until a platform backend lands. The UI comes next
> (see Roadmap).

## Design decisions

| Decision | Choice | Why |
|---|---|---|
| UI | `egui`/`eframe` with the **glow** backend | Pure Rust, consistent look across platforms; glow keeps idle RAM ~30-40 MB (wgpu would be far heavier) and roughly halves binary size |
| Storage | SQLite | Replaces Taiga v1's XML files; a v1 XML importer migrates existing users |
| Services | AniList + MyAnimeList | Kitsu from v1 is dropped; AniDB is under evaluation (HTTP metadata + UDP MyList spike) |
| Scope | Core first | Library → sync → recognition → UI; feeds/torrents, Discord, stats and themes come later |

## Workspace layout

```
crates/
├── taiga-core      # Domain models: anime, episodes, library, services
├── taiga-storage   # SQLite persistence + Taiga v1 XML importer
├── taiga-services  # Service trait + AniList/MyAnimeList clients
├── taiga-sync      # Sync engine: library pull + sync-queue flush
├── taiga-track     # Filename recognition, scanning, playback detection
└── taiga-app       # egui/glow desktop application (binary: `taiga`)
```

## Migrating from Taiga v1

If you have existing Taiga v1 data (Windows: `%APPDATA%\Taiga\data`), import
it into the new SQLite database:

```sh
cargo run -p taiga-storage --example import_v1 -- \
    "%APPDATA%/Taiga/data" "./taiga.sqlite"
```

The importer reads v1's `db/anime.xml` (metadata cache) and every
`user/<account>/anime.xml` + `history.xml` (library, watch history, pending
sync queue). It is idempotent — re-running it does not duplicate rows — and
finishes with an integrity check that every library/history row resolves to
a cached anime.

## Building

Requires Rust 1.95+ (`rustup update stable`).

```sh
cargo build --workspace        # debug
cargo run -p taiga-app         # run the app
cargo test --workspace         # run tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

### Linux build dependencies

```sh
sudo apt-get install -y libxkbcommon-dev libwayland-dev libgl1-mesa-dev \
  libegl1-mesa-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
  libgtk-3-dev libssl-dev
```

## Releases

Pushing a tag `vX.Y.Z` (matching the version in `crates/taiga-app/Cargo.toml`)
triggers the [release workflow](.github/workflows/release.yml), which builds
release binaries for:

- `x86_64-pc-windows-msvc` (`.zip`)
- `x86_64-unknown-linux-gnu` (`.tar.gz`)
- `aarch64-apple-darwin` (`.tar.gz`)
- `x86_64-apple-darwin` (`.tar.gz`)

and publishes them to a GitHub Release with auto-generated notes.

## Roadmap

- [x] **Phase 0** — Workspace, CI, release pipeline, UI shell
- [x] **Phase 1** — Domain models, SQLite schema, v1 XML importer
- [x] **Phase 2** — AniList + MyAnimeList sync: service clients (OAuth2
      implicit/PKCE, GraphQL, REST v2) and the sync engine (library pull,
      ordered queue flush with per-event acknowledgement)
- [x] **Phase 3** — Recognition engine (`anitomy-ng`): parsing, scoring,
      relations, validation, library scanning and availability tracking
- [ ] **Phase 4** — Full UI: library table, dialogs, tray icon, OAuth flows
- [ ] **Phase 5** — Feeds/torrents, stats, Discord Rich Presence, themes
- [ ] **Spike** — AniDB HTTP+UDP feasibility (rate limits, MyList writes)

## Credits

- Original Taiga by [erengy](https://github.com/erengy/taiga) — GPL-3.0
- Related projects: [anitomy](https://github.com/erengy/anitomy) (filename
  parser; Rust port: `anitomy-ng`), [anisthesia](https://github.com/erengy/anisthesia)
  (media detection), [anime-relations](https://github.com/erengy/anime-relations)

## License

GNU General Public License v3.0 or later — see [LICENSE](LICENSE).
