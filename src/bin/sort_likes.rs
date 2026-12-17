//! Dev-only: sort liked songs into your own playlists. Not part of the app.
//!
//!   sort_likes                    dump liked songs + owned playlists to library.json
//!   sort_likes --apply plan.json  create the plan's new playlists and add its songs
//!   sort_likes --apply plan.json --dry-run   say what it would do, change nothing
//!
//! plan.json: {"playlists": [{"id": "PL..." (absent for a new one), "title": "...", "videoIds": ["..."]}]}
//! Songs a playlist already has are skipped, nothing is ever removed, and adds go in
//! small batches with pauses so YouTube doesn't rate-limit the account.
//!
//! Built only with `--features dev-tools`. The crate has no lib target, so this pulls in
//! the app's module tree as-is (same Api, same keyring session) without touching main.rs.
//! A module upstream adds to main.rs has to be added to the list below too.
#![allow(dead_code, unused_imports, unused_macros, clippy::all)]

#[path = ".."]
mod app {
    #[macro_use]
    pub mod i18n;
    pub mod fork;
    pub mod appicon;
    pub mod autostart;
    pub mod fullscreen;
    pub mod hls;
    pub mod proxy;
    pub mod quality;
    pub mod renderer;
    pub mod rtss;
    pub mod airplay;
    pub mod chromecast;
    pub mod art;
    pub mod audio;
    pub mod awake;
    pub mod backdrop;
    pub mod backend;
    pub mod bidi;
    pub mod audio_cache;
    pub mod cache;
    pub mod canvas;
    pub mod deeplink;
    pub mod destination;
    pub mod discord;
    #[cfg(target_os = "macos")]
    pub mod dock_icon;
    pub mod downloads;
    pub mod hotkeys;
    pub mod images;
    pub mod jam;
    pub mod innertube;
    pub mod jsc;
    pub mod heatmap;
    pub mod hook;
    pub mod lastfm;
    pub mod scrobble_store;
    pub mod login;
    pub mod link;
    pub mod listenbrainz;
    pub mod locale;
    pub mod lyrics;
    pub mod lyrics_cache;
    #[cfg(target_os = "macos")]
    pub mod macos;
    pub mod m4a;
    pub mod mp3;
    pub mod media;
    pub mod model;
    pub mod node;
    pub mod notify;
    pub mod occluded;
    pub mod open;
    pub mod opus;
    pub mod playlist_export;
    pub mod preset;
    pub mod recognize;
    pub mod remote;
    pub mod shader;
    pub mod sponsorblock;
    pub mod stream;
    pub mod theme;
    pub mod themes_site;
    pub mod transfer;
    pub mod translate;
    pub mod tray;
    pub mod trim;
    pub mod turnstile;
    pub mod ui;
    pub mod update;
    pub mod video;
    pub mod webmusic;
    pub mod ytdlp;
    pub mod ytm;
    pub mod vault;
    pub mod ytmapi;
}
pub use app::*;

// Crate-root items main.rs defines that the modules reach for as `crate::...`.
pub const DEFAULT_SIZE: [f32; 2] = [1200.0, 780.0];
pub const MIN_SIZE: [f32; 2] = [760.0, 480.0];
pub fn wayland_session() -> bool {
    false
}
pub fn wayland_window() -> bool {
    false
}
pub fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
pub fn unix_secs() -> u64 {
    unix_ms() / 1000
}
/// Must match main.rs's, or the saved session isn't found.
pub fn data_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("YTM_DATA_DIR") {
        return d.into();
    }
    if let Some(dir) = update::portable_dir() {
        return dir.join("data");
    }
    directories::ProjectDirs::from("", "", "ytm-rs").expect("no home directory").data_dir().to_path_buf()
}

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

use crate::model::Target;
use crate::ytm::Duplicates;
use crate::ytmapi::Api;

/// Songs per add request, and the pause between requests.
const BATCH: usize = 25;
const PAUSE: Duration = Duration::from_secs(3);
/// Pause between reading one playlist and the next.
const READ_PAUSE: Duration = Duration::from_millis(800);

#[derive(Serialize, Deserialize)]
struct Playlist {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    title: String,
    #[serde(rename = "videoIds", default)]
    video_ids: Vec<String>,
}

#[derive(Serialize)]
struct Song {
    #[serde(rename = "videoId")]
    video_id: String,
    title: String,
    artists: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    album: Option<String>,
}

#[derive(Serialize)]
struct Library {
    liked: Vec<Song>,
    playlists: Vec<Playlist>,
}

#[derive(Deserialize)]
struct Plan {
    playlists: Vec<Playlist>,
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dry = args.iter().any(|a| a == "--dry-run");
    let apply = match args.iter().position(|a| a == "--apply") {
        Some(i) => Some(args.get(i + 1).context("--apply needs a plan.json")?.clone()),
        None => None,
    };
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("sort_likes [--apply plan.json [--dry-run]]");
        return Ok(());
    }

    let dir = data_dir();
    proxy::init(&dir);
    i18n::init(None);
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let api = Api::new(&dir);
    if api.account().is_none() {
        bail!("not signed in: no saved ytm-rs session in the keyring (data dir {})", dir.display());
    }
    rt.block_on(async {
        api.ensure_visitor().await;
        match apply {
            None => dump(&api).await,
            Some(path) => run_plan(&api, &path, dry).await,
        }
    })
}

/// Every playlist in the library that's the account's own, with all its songs.
async fn owned_playlists(api: &Api) -> anyhow::Result<Vec<Playlist>> {
    let cards = ytm::saved_playlists(api).await.context("reading library playlists")?;
    let mut out = Vec::new();
    for card in cards {
        let Target::Playlist(id) = &card.target else { continue };
        if id == "LM" || id == "SE" || id.starts_with("RD") {
            continue;
        }
        tokio::time::sleep(READ_PAUSE).await;
        match ytm::playlist(api, id, true, None).await {
            Ok(pl) if pl.owned => out.push(Playlist { id: Some(id.clone()), title: pl.title, video_ids: pl.tracks.into_iter().map(|t| t.id).collect() }),
            Ok(_) => {}
            Err(e) => eprintln!("skipped {} ({id}): {e:#}", card.title),
        }
    }
    Ok(out)
}

async fn dump(api: &Api) -> anyhow::Result<()> {
    let liked = ytm::playlist(api, "LM", true, None).await.context("reading liked songs")?;
    let liked: Vec<Song> = liked
        .tracks
        .into_iter()
        .map(|t| Song { video_id: t.id, title: t.title, artists: t.artists.into_iter().map(|a| a.name).collect(), album: t.album.map(|a| a.name) })
        .collect();
    let playlists = owned_playlists(api).await?;
    let in_lists: usize = playlists.iter().map(|p| p.video_ids.len()).sum();
    let lib = Library { liked, playlists };
    std::fs::write("library.json", serde_json::to_vec_pretty(&lib)?)?;
    println!("library.json: {} liked songs, {} owned playlists ({} songs in them)", lib.liked.len(), lib.playlists.len(), in_lists);
    Ok(())
}

async fn run_plan(api: &Api, path: &str, dry: bool) -> anyhow::Result<()> {
    let plan: Plan = serde_json::from_slice(&std::fs::read(path).with_context(|| format!("reading {path}"))?).with_context(|| format!("parsing {path}"))?;
    // Read fresh, not from library.json: only playlists of your own get touched, and
    // only with songs they don't have now.
    let owned = owned_playlists(api).await?;
    let (mut created, mut added, mut skipped) = (0usize, 0usize, 0usize);
    for entry in plan.playlists {
        let existing = match &entry.id {
            Some(id) => match owned.iter().find(|p| p.id.as_deref() == Some(id)) {
                Some(p) => Some(p),
                None => {
                    eprintln!("! {} ({id}): not one of your playlists, left alone", entry.title);
                    continue;
                }
            },
            // A "new" playlist whose title you already have goes into that one.
            None => owned.iter().find(|p| p.title.trim().eq_ignore_ascii_case(entry.title.trim())),
        };
        let have: HashSet<&str> = existing.map(|p| p.video_ids.iter().map(String::as_str).collect()).unwrap_or_default();
        let mut seen = HashSet::new();
        let todo: Vec<String> = entry.video_ids.iter().filter(|v| !have.contains(v.as_str()) && seen.insert(v.as_str())).cloned().collect();
        skipped += entry.video_ids.len() - todo.len();
        let label = &entry.title;
        if todo.is_empty() {
            println!("= {label}: nothing to add");
            continue;
        }
        if dry {
            println!("{} {label}: would add {}", if existing.is_some() { "+" } else { "new" }, todo.len());
            continue;
        }
        let mut batches = todo.chunks(BATCH);
        let id = match existing {
            Some(p) => p.id.clone().unwrap_or_default(),
            None => {
                let first = batches.next().unwrap_or_default();
                let id = with_retry(|| ytm::create_playlist_with(api, label, first)).await.with_context(|| format!("creating {label}"))?;
                created += 1;
                added += first.len();
                println!("new {label} ({id}): {}", first.len());
                tokio::time::sleep(PAUSE).await;
                id
            }
        };
        for batch in batches {
            with_retry(|| ytm::add_videos(api, &id, batch, Duplicates::Skip)).await.with_context(|| format!("adding to {label}"))?;
            added += batch.len();
            println!("+ {label}: {}", batch.len());
            tokio::time::sleep(PAUSE).await;
        }
    }
    let verb = if dry { "would be " } else { "" };
    println!("{created} playlists {verb}created, {added} songs {verb}added, {skipped} skipped (already there or repeated)");
    Ok(())
}

/// Three tries, backing off 30 s then 90 s: a refusal is usually YouTube asking us to slow down.
async fn with_retry<T, F, Fut>(mut f: F) -> anyhow::Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<T>>,
{
    let mut wait = 30;
    for attempt in 1.. {
        match f().await {
            Ok(v) => return Ok(v),
            Err(e) if attempt < 3 => {
                eprintln!("  retrying in {wait}s: {e:#}");
                tokio::time::sleep(Duration::from_secs(wait)).await;
                wait *= 3;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}
