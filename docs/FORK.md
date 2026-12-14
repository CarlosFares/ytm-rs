# Carl's fork of ytm-rs

Branch `carl` on top of `upstream/main`. Fork code lives in `src/fork/` and
`locales/en-US/fork.ftl`; upstream files only get the hooks below. Keep this
list current: it is the merge checklist.

| Upstream file | Hook |
|---|---|
| src/main.rs | `mod fork;` |
| src/ui/mod.rs | `updatable()` returns false when `fork::NO_SELF_UPDATE` (kill switch, now false) |
| src/update.rs | `ALL_RELEASES`, `BY_TAG`, `RELEASES` use `crate::fork_repo!()` (the fork's repo) instead of grapedjuice/ytm-rs |
| src/ytm.rs | `shelves` and `list_item` are `pub(crate)`; `shelf_with()` keeps song rows that `is_video` flags (`fork::home_ext::keep_video`, off with the Settings switch) on top of upstream's opt-in `include_videos` (Show music videos on Home, which also keeps video cards) |
| src/backend.rs | `Req::Suggestions` / `Resp::Suggestions`, its `Req::name()` arm and its `handle` arm (`fork::suggestions::answer`) |
| src/ui/mod.rs | `mod fork_suggestions;`, `App::fork: fork::State` (+ `fork: Default::default()` in the constructor) |
| src/ui/responses.rs | `Resp::Suggestions` arm in `on_resp`, and `fork.suggestions.clear()` in the account switch |
| src/ui/pages.rs | `collection()`: `let suggest = ...` and a call to `fork_suggestions::section` after the song list (own, whole playlists only) |
| src/ui/mod.rs | `mod fork_profiles;`; `fork_profile_tick()` before `sync_tempo()` in the frame; `save` (which calls `save_to`): `let fork_live = self.fork_profile_hide();` first and `self.fork_profile_show(fork_live);` after `save_to` (writes the listener's own audio settings, not a profile's) |
| src/ui/playback.rs | `start_current`: `self.fork_profile_switch();` after `let Some(track)`; `on_gapless_advanced`: same after `self.generation = generation;` |
| src/ui/shell.rs | player bar: `speed_w` adds `fork_profiles::bar_width(app)`, and the badge is drawn after the speed button (`fork_profiles::badge`) |
| src/backend.rs | `Req::Recs` / `Resp::Recs`, its `Req::name()` arm, its `quiet()` entry and its `handle` arm (`fork::recs::answer`) |
| src/ui/mod.rs | `mod fork_recs;` (Home's ListenBrainz/Last.fm shelves; `App::fork` also holds `recs::State`) |
| src/ui/responses.rs | `Resp::Recs` arm in `on_resp` |
| src/ui/pages.rs | `song_grid` is `pub(super)`; `home()` calls `fork_recs::section` after the feed's shelves |
| src/lastfm.rs | `call` is `pub(crate)` (read-only Last.fm calls from `fork::recs`) |
| src/ui/mod.rs | Replay: `Page::Replay` variant, `fork_listen_tick()` after `sync_scrobbles`, flush in `on_exit` (after `settle_now`), `replay` deep link, `mod fork_replay;`, `fork_kit` re-exports (`page_title`, `section_label`, `setting_row`, `settings_card`, `pill`, `icon_at`, `paint_cover`, `paint_remote`); `App::fork` also holds `tracker` and `replay` |
| src/ui/pages.rs | Replay: `Page::Replay` dispatch arm (calls `fork_replay::page`, src/ui/fork_replay.rs: asks `Req::ArtistPicture` once per artist, answers kept in `artist_pics`); `page_title`, `section_label`, `settings_card`, `setting_row`, `divider`, `toggle` are `pub(crate)` |
| src/ui/shell.rs | Replay: sidebar `nav(...)` row |
| src/ui/mod.rs | Settings: `mod fork_settings;`, `fork: crate::fork::State::load(get)` (instead of `Default`), `self.fork.settings.save(...)` in `save` |
| src/ui/pages.rs | `settings_tab` General: `super::fork_settings::section(app, ui);` after `settings_home` |
| src/ui/shell.rs | Replay's sidebar `nav(...)` and the `replay` deep link only with `fork.settings.replay_page` |
| src/lastfm.rs | `signature` is `pub(crate)` (fork test of request signing) |
| .github/workflows/fork-release.yml | fork-only: daily merge + release (not an upstream file) |

## How updates work

The in-app updater reads releases of `CarlosFares/ytm-rs` (`fork_repo!`), not upstream's.
`.github/workflows/fork-release.yml` runs daily (06:17 UTC), on demand, and on pushes to
`carl` that touch the app. It merges `upstream/main` into `carl` (a conflict fails the job
and emails Carl; fix by merging by hand and pushing), runs clippy and tests, builds on
ubuntu-22.04, pushes the merged branch, and publishes release `v<Cargo version>.<UTC
yyyymmddHHMM>` with the install and portable Linux tarballs. It does nothing if `carl` is
already what the newest fork release was built from. The newest 10 releases are kept.
That version sorts newer than every upstream release in `update::newer` and is not a
nightly. Only tarballs are built: deb/rpm/AppImage/pacman installs won't find an asset.
Needs the `FORK_DEPLOY_KEY` secret (write deploy key); the Last.fm secrets (`LASTFM_API_KEY`, `LASTFM_API_SECRET`) are optional: without them the build has no Last.fm.
To stop the app updating itself, set `fork::NO_SELF_UPDATE` to true.

## Settings

Settings › General › Extra features (`src/ui/fork_settings.rs`, `fork::settings`) has one
switch per feature, all on by default and saved as `fork_*` keys (not in Export settings):
Home song shelves, playlist suggestions, ListenBrainz/Last.fm shelves, Replay tracking,
the Replay page, audio profiles, and a Clear Replay history button (with a confirm step). Off means no requests, no file reads or writes, no
counting. Scrobbling is upstream's: connecting or disconnecting Last.fm/ListenBrainz is
its switch. Last.fm needs `YTM_LASTFM_API_KEY` and `YTM_LASTFM_API_SECRET` at build time;
without them its shelves are left out.

## Replay

`src/fork/listen_log.rs` is the log (one JSON line per listen: song, artists, album and its id,
seconds) and the sums for the lists; `insights.rs` is the rest of the math (clock, heatmap,
timeline, streaks, taste, archetype), pure and tested; `replay_ui.rs` (page, tabs, view
building), `replay_charts.rs` and `replay_taste.rs` draw it. Everything is summed on a thread
when the page opens or the period changes; a frame only paints. `cargo test --lib preview --
--ignored` draws the page to `target/replay-preview-*.png` (run by .github/workflows/fork-check.yml,
which also covers any `ci/*` branch: push one to check a change, read the PNGs from the run's
artifact, delete the branch).
