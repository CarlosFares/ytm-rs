//! Home carousels of recommendations from the scrobbling services the listener is signed in to:
//!
//! * ListenBrainz "Created for you" playlists (Weekly Jams, Weekly Exploration, Daily
//!   Jams): `/1/user/{name}/playlists/createdfor`, then each playlist's JSPF.
//! * ListenBrainz collaborative-filtering recordings:
//!   `/1/cf/recommendation/user/{name}/recording`, named through `/1/metadata/recording/`.
//! * Last.fm tracks and artists similar to the listener's top ones (`user.getTopTracks`,
//!   `track.getSimilar`, `user.getTopArtists`, `artist.getSimilar`). Only when the build
//!   has a Last.fm API key; without one these two shelves are silently left out.
//!
//! Every recommendation is an artist and a title; each is resolved to a playable song
//! with YouTube Music's own song search (a few at a time, at most `PER_SHELF` songs a
//! shelf, a miss is dropped). The result is kept in `fork_recs.json` so Home shows it at
//! once, and is rebuilt at most every `TTL`. The ListenBrainz endpoints used are public:
//! no token is read or sent. Its rate-limit headers are honoured.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::backend::{Req, Resp};
use crate::model::Track;
use crate::ytmapi::Api;

const ROOT: &str = "https://api.listenbrainz.org/1/";
const FILE: &str = "fork_recs.json";
/// How long a fetched set stays current (seconds).
pub const TTL: u64 = 6 * 3600;
/// Songs a shelf shows at most.
const PER_SHELF: usize = 15;
/// Song searches in flight at once.
const SEARCHES: usize = 4;
/// Recommendations tried a shelf: a few more than shown, as some have no match.
const TRIES: usize = 22;
/// Last.fm top items used as seeds, and similar ones asked of each.
const SEEDS: usize = 5;
const SIMILAR: usize = 6;
/// Longest wait a rate-limit header can make us take (seconds).
const MAX_WAIT: u64 = 20;

/// The shelf kinds, in the order Home shows them.
pub const KINDS: [&str; 6] = ["lb-weekly-jams", "lb-weekly-exploration", "lb-daily-jams", "lb-cf", "lf-tracks", "lf-artists"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    /// One of `KINDS`; the title is chosen from it when drawn.
    pub kind: String,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recs {
    /// Unix seconds.
    pub fetched: u64,
    /// Whose recommendations these are, so another account's are never shown.
    pub lb_user: Option<String>,
    pub lf_user: Option<String>,
    pub shelves: Vec<Shelf>,
}

impl Recs {
    pub fn fresh(&self, now: u64) -> bool {
        now.saturating_sub(self.fetched) < TTL
    }
}

/// An artist and a title, as a service names a recommendation.
#[derive(Clone, Debug, PartialEq)]
pub struct Seed {
    pub artist: String,
    pub title: String,
}

// ------------------------------------------------------------------ parsing

/// What a "Created for you" list holds: playlist ids with their kind. Only the three
/// weekly/daily lists are used, told by the generator's `source_patch` (or the title).
pub fn created_for(v: &Value) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for p in v["playlists"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let p = &p["playlist"];
        let patch = p["extension"]["https://musicbrainz.org/doc/jspf#playlist"]["additional_metadata"]["algorithm_metadata"]["source_patch"].as_str().unwrap_or_default();
        let title = p["title"].as_str().unwrap_or_default().to_lowercase();
        let kind = match patch {
            "weekly-jams" => KINDS[0],
            "weekly-exploration" => KINDS[1],
            "daily-jams" => KINDS[2],
            _ if title.contains("weekly jams") => KINDS[0],
            _ if title.contains("weekly exploration") => KINDS[1],
            _ if title.contains("daily jams") => KINDS[2],
            _ => continue,
        };
        // The newest of each kind comes first.
        if out.iter().any(|(k, _)| *k == kind) {
            continue;
        }
        let Some(mbid) = p["identifier"].as_str().and_then(|i| i.rsplit('/').next()).filter(|m| !m.is_empty()) else { continue };
        out.push((kind, mbid.to_owned()));
    }
    out
}

/// A JSPF playlist's tracks as seeds.
pub fn jspf(v: &Value) -> Vec<Seed> {
    v["playlist"]["track"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|t| seed(t["creator"].as_str()?, t["title"].as_str()?))
        .collect()
}

fn seed(artist: &str, title: &str) -> Option<Seed> {
    let (artist, title) = (artist.trim(), title.trim());
    (!artist.is_empty() && !title.is_empty()).then(|| Seed { artist: artist.to_owned(), title: title.to_owned() })
}

/// The recording ids of a collaborative-filtering answer, best first.
pub fn cf_mbids(v: &Value) -> Vec<String> {
    v["payload"]["mbids"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(|m| m["recording_mbid"].as_str()).map(str::to_owned).collect()
}

/// The names `/metadata/recording/` gives those ids, in `ids` order.
pub fn cf_seeds(ids: &[String], meta: &Value) -> Vec<Seed> {
    ids.iter().filter_map(|id| seed(meta[id.as_str()]["artist"]["name"].as_str()?, meta[id.as_str()]["recording"]["name"].as_str()?)).collect()
}

/// Last.fm sends one result as an object, not a list.
fn items(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![v],
        _ => Vec::new(),
    }
}

/// `(artist, title)` of Last.fm tracks (`artist` is `{name}` there).
pub fn lf_tracks(list: &Value) -> Vec<Seed> {
    items(list).into_iter().filter_map(|t| seed(t["artist"]["name"].as_str()?, t["name"].as_str()?)).collect()
}

pub fn lf_artists(list: &Value) -> Vec<String> {
    items(list).into_iter().filter_map(|a| a["name"].as_str()).map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

/// Lists dealt out one item at a time, so each seed is heard from, without repeats of
/// what `skip` already holds.
pub fn interleave(lists: Vec<Vec<Seed>>, skip: &HashSet<String>) -> Vec<Seed> {
    let mut seen = skip.clone();
    let mut out = Vec::new();
    for i in 0..lists.iter().map(Vec::len).max().unwrap_or(0) {
        for l in &lists {
            if let Some(s) = l.get(i)
                && seen.insert(key(&s.artist, &s.title))
            {
                out.push(s.clone());
            }
        }
    }
    out
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn key(artist: &str, title: &str) -> String {
    format!("{}\n{}", norm(artist), norm(title))
}

/// Whether search result `t` is the song `s` names: the title contains one another (a
/// "(Remastered)" tail is fine) and one of its artists is the artist, or contains it.
pub fn matches(t: &Track, s: &Seed) -> bool {
    let (want_t, got_t, want_a) = (norm(&s.title), norm(&t.title), norm(&s.artist));
    if want_t.is_empty() || got_t.is_empty() || want_a.is_empty() {
        return false;
    }
    (got_t.contains(&want_t) || want_t.contains(&got_t)) && t.artists.iter().any(|a| {
        let g = norm(&a.name);
        !g.is_empty() && (g.contains(&want_a) || want_a.contains(&g))
    })
}

// ------------------------------------------------------------------ rate limits

/// How long ListenBrainz asks us to wait before the next call: its `X-RateLimit-*`
/// headers say how many calls are left in the window and when it resets.
pub fn pause(remaining: Option<u64>, reset_in: Option<u64>, limited: bool) -> Duration {
    let reset = reset_in.unwrap_or(1).clamp(1, MAX_WAIT);
    if limited || remaining.is_some_and(|r| r <= 1) { Duration::from_secs(reset) } else { Duration::ZERO }
}

fn header(r: &reqwest::Response, name: &str) -> Option<u64> {
    r.headers().get(name)?.to_str().ok()?.trim().parse().ok()
}

/// A GET to ListenBrainz, one call at a time (the caller awaits it), waiting out the
/// limit it reports; a 429 is retried once.
async fn lb_get(http: &reqwest::Client, path: &[&str], query: &[(&str, &str)]) -> anyhow::Result<Value> {
    let mut url = reqwest::Url::parse(ROOT)?;
    url.path_segments_mut().map_err(|()| anyhow::anyhow!("bad root"))?.pop_if_empty().extend(path);
    for attempt in 0..2 {
        let r = http.get(url.clone()).query(query).header("User-Agent", "ytm-rs-fork (recommendations)").timeout(Duration::from_secs(20)).send().await?;
        let limited = r.status().as_u16() == 429;
        let wait = pause(header(&r, "X-RateLimit-Remaining"), header(&r, "X-RateLimit-Reset-In"), limited);
        if limited && attempt == 0 {
            tokio::time::sleep(wait).await;
            continue;
        }
        let status = r.status();
        anyhow::ensure!(status.is_success(), "ListenBrainz answered {status}");
        let v = r.json().await?;
        tokio::time::sleep(wait).await;
        return Ok(v);
    }
    anyhow::bail!("ListenBrainz is rate limiting")
}

// ------------------------------------------------------------------ sources

fn lb_user() -> Option<String> {
    // Another server (Koito, Maloja...) doesn't have these endpoints.
    crate::listenbrainz::user().filter(|_| crate::listenbrainz::server().is_none())
}

fn lf_user() -> Option<String> {
    crate::lastfm::available().then(crate::lastfm::user).flatten()
}

async fn lb_created_for(http: &reqwest::Client, user: &str) -> anyhow::Result<Vec<(&'static str, Vec<Seed>)>> {
    let list = lb_get(http, &["user", user, "playlists", "createdfor"], &[("count", "25")]).await?;
    let mut out = Vec::new();
    for (kind, mbid) in created_for(&list) {
        match lb_get(http, &["playlist", &mbid], &[]).await {
            Ok(v) => out.push((kind, jspf(&v))),
            Err(e) => log::warn!("recs: playlist {kind}: {e:#}"),
        }
    }
    Ok(out)
}

async fn lb_cf(http: &reqwest::Client, user: &str) -> anyhow::Result<Vec<Seed>> {
    let v = lb_get(http, &["cf", "recommendation", "user", user, "recording"], &[("count", &TRIES.to_string())]).await?;
    let mut ids = cf_mbids(&v);
    ids.truncate(TRIES);
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let joined = ids.join(",");
    let meta = lb_get(http, &["metadata", "recording"], &[("recording_mbids", &joined), ("inc", "artist")]).await?;
    Ok(cf_seeds(&ids, &meta))
}

/// A Last.fm read call. Its errors can carry the request's address, which holds the API
/// key, so they are replaced by a plain one.
async fn lf_get(http: &reqwest::Client, method: &str, params: &[(&str, &str)]) -> anyhow::Result<Value> {
    crate::lastfm::call(http, method, params, None, false).await.map_err(|e| anyhow::anyhow!("Last.fm {method} failed ({})", e.downcast_ref::<reqwest::Error>().map_or("error reply", |_| "network")))
}

/// Tracks similar to their top tracks, and artists similar to their top artists.
async fn lf_similar(http: &reqwest::Client, user: &str) -> anyhow::Result<(Vec<Seed>, Vec<Seed>)> {
    let n = SEEDS.to_string();
    let top = lf_get(http, "user.getTopTracks", &[("user", user), ("period", "3month"), ("limit", &n)]).await?;
    let top = lf_tracks(&top["toptracks"]["track"]);
    let lim = SIMILAR.to_string();
    let mut lists = Vec::new();
    for s in &top {
        // One seed failing leaves the others.
        match lf_get(http, "track.getSimilar", &[("artist", &s.artist), ("track", &s.title), ("limit", &lim), ("autocorrect", "1")]).await {
            Ok(v) => lists.push(lf_tracks(&v["similartracks"]["track"])),
            Err(e) => log::warn!("recs: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let skip: HashSet<String> = top.iter().map(|s| key(&s.artist, &s.title)).collect();
    let tracks = interleave(lists, &skip);

    let arts = lf_get(http, "user.getTopArtists", &[("user", user), ("period", "3month"), ("limit", &n)]).await?;
    let arts = lf_artists(&arts["topartists"]["artist"]);
    let mut lists = Vec::new();
    for a in &arts {
        match lf_get(http, "artist.getSimilar", &[("artist", a), ("limit", &lim), ("autocorrect", "1")]).await {
            // An artist is a seed with no title: resolved to their first song.
            Ok(v) => lists.push(lf_artists(&v["similarartists"]["artist"]).into_iter().map(|a| Seed { artist: a, title: String::new() }).collect()),
            Err(e) => log::warn!("recs: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let skip: HashSet<String> = arts.iter().map(|a| key(a, "")).collect();
    Ok((tracks, interleave(lists, &skip)))
}

// ------------------------------------------------------------------ resolving

/// The playable song for `s`: its first song-search match. An artist (no title) is their
/// first song. Searched anonymously: as the account, each would land in its search history.
async fn resolve_one(api: &Api, s: &Seed) -> Option<Track> {
    let query = format!("{} {}", s.artist, s.title);
    let found = crate::ytm::search_songs(api, query.trim(), false).await.inspect_err(|e| log::debug!("recs: search: {e:#}")).ok()?;
    pick(found, s)
}

/// The search result that is `s`: for an artist (no title) their first song.
fn pick(found: Vec<Track>, s: &Seed) -> Option<Track> {
    if s.title.is_empty() {
        let want = norm(&s.artist);
        return found.into_iter().find(|t| t.artists.first().is_some_and(|a| norm(&a.name) == want));
    }
    found.into_iter().find(|t| matches(t, s))
}

/// Up to `PER_SHELF` songs for `seeds`, `SEARCHES` searches at a time, in order. Stops
/// searching (the rest are dropped unstarted or cancelled) once the shelf is full. `memo`
/// remembers answers across shelves.
async fn resolve(api: &Api, seeds: &[Seed], memo: &mut HashMap<String, Option<Track>>) -> Vec<Track> {
    let mut out: Vec<Track> = Vec::new();
    let mut ids = HashSet::new();
    // In chunks of `SEARCHES`, so a full shelf stops the rest unstarted.
    for chunk in seeds.iter().take(TRIES).collect::<Vec<_>>().chunks(SEARCHES) {
        let found = futures_util::future::join_all(chunk.iter().map(|s| async {
            match memo.get(&key(&s.artist, &s.title)) {
                Some(t) => t.clone(),
                None => resolve_one(api, s).await,
            }
        }))
        .await;
        for (s, t) in chunk.iter().zip(found) {
            memo.insert(key(&s.artist, &s.title), t.clone());
            if let Some(t) = t
                && ids.insert(t.id.clone())
                && out.len() < PER_SHELF
            {
                out.push(t);
            }
        }
        if out.len() >= PER_SHELF {
            break;
        }
    }
    out
}

/// Everything Home shows, built from the services the listener is signed in to. No answer from a
/// service leaves its shelves out. Errors only when nothing at all could be asked.
pub async fn fetch(api: &Api, http: &reqwest::Client, now: u64) -> anyhow::Result<Recs> {
    let (lb, lf) = (lb_user(), lf_user());
    anyhow::ensure!(lb.is_some() || lf.is_some(), "not signed in to ListenBrainz or Last.fm");
    let mut sources: Vec<(&'static str, Vec<Seed>)> = Vec::new();
    let mut failed = 0;
    if let Some(u) = &lb {
        match lb_created_for(http, u).await {
            Ok(v) => sources.extend(v),
            Err(e) => {
                failed += 1;
                log::warn!("recs: created for you: {e:#}");
            }
        }
        match lb_cf(http, u).await {
            Ok(v) => sources.push((KINDS[3], v)),
            Err(e) => {
                failed += 1;
                log::warn!("recs: cf: {e:#}");
            }
        }
    }
    if let Some(u) = &lf {
        match lf_similar(http, u).await {
            Ok((t, a)) => sources.extend([(KINDS[4], t), (KINDS[5], a)]),
            Err(e) => {
                failed += 1;
                log::warn!("recs: {e}");
            }
        }
    }
    anyhow::ensure!(failed == 0 || !sources.is_empty(), "no recommendations could be fetched");
    sources.sort_by_key(|(k, _)| KINDS.iter().position(|x| x == k));
    let mut memo = HashMap::new();
    let mut shelves = Vec::new();
    for (kind, seeds) in sources {
        let tracks = resolve(api, &seeds, &mut memo).await;
        if !tracks.is_empty() {
            shelves.push(Shelf { kind: kind.to_owned(), tracks });
        }
    }
    Ok(Recs { fetched: now, lb_user: lb, lf_user: lf, shelves })
}

// ------------------------------------------------------------------ cache

fn load(dir: &Path) -> Option<Recs> {
    serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()
}

fn store(dir: &Path, r: &Recs) {
    let path = dir.join(FILE);
    let tmp = path.with_extension("json.tmp");
    if let Ok(json) = serde_json::to_vec(r) {
        let _ = std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, &path));
    }
}

/// The backend's answer to `Req::Recs`. `refresh: false` is the cache as it is (`stale`
/// says it should be rebuilt); `true` rebuilds it unless it is still fresh. A failure is
/// logged and keeps what was cached.
pub async fn answer(api: &Api, http: &reqwest::Client, dir: &Path, refresh: bool) -> Resp {
    let now = crate::unix_secs();
    let (lb, lf) = (lb_user(), lf_user());
    if lb.is_none() && lf.is_none() {
        return Resp::Recs { recs: None, stale: false };
    }
    // Off the async worker: these are blocking reads and writes.
    let cached = tokio::task::spawn_blocking({
        let dir = dir.to_owned();
        move || load(&dir)
    })
    .await
    .ok()
    .flatten()
    .filter(|c| c.lb_user == lb && c.lf_user == lf);
    if !refresh {
        let stale = cached.as_ref().is_none_or(|c| !c.fresh(now));
        return Resp::Recs { recs: cached, stale };
    }
    if cached.as_ref().is_some_and(|c| c.fresh(now)) {
        return Resp::Recs { recs: cached, stale: false };
    }
    match fetch(api, http, now).await {
        Ok(r) => {
            let (dir, kept) = (dir.to_owned(), r.clone());
            let _ = tokio::task::spawn_blocking(move || store(&dir, &kept)).await;
            Resp::Recs { recs: Some(r), stale: false }
        }
        Err(e) => {
            log::warn!("recs: {e:#}");
            Resp::Recs { recs: cached, stale: false }
        }
    }
}

// ------------------------------------------------------------------ state

enum Phase {
    Idle,
    /// Waiting for the cache or the rebuild.
    Loading,
    /// Done at this time (the UI clock, seconds).
    Done(f64),
}

/// What the Home page keeps: the shelves, and where the fetching is.
pub struct State {
    phase: Phase,
    pub recs: Option<Recs>,
    /// The ListenBrainz and Last.fm users these are for.
    who: (Option<String>, Option<String>),
}

impl Default for State {
    fn default() -> Self {
        Self { phase: Phase::Idle, recs: None, who: (None, None) }
    }
}

impl State {
    /// Called while Home is on screen, with the users signed in to ListenBrainz and
    /// Last.fm: the request to make, if any. The cache is asked for first; a long-open
    /// app rebuilds again after `TTL`. Other users than last time start over.
    pub fn want(&mut self, now: f64, lb: Option<&str>, lf: Option<&str>) -> Option<Req> {
        if self.who.0.as_deref() != lb || self.who.1.as_deref() != lf {
            *self = Self { who: (lb.map(str::to_owned), lf.map(str::to_owned)), ..Self::default() };
        }
        if lb.is_none() && lf.is_none() {
            return None;
        }
        match self.phase {
            Phase::Idle => {
                self.phase = Phase::Loading;
                Some(Req::Recs { refresh: false })
            }
            Phase::Done(at) if now - at > TTL as f64 => {
                self.phase = Phase::Loading;
                Some(Req::Recs { refresh: true })
            }
            _ => None,
        }
    }

    /// Whether the shelves are still on their way (so Home keeps room for them).
    pub fn loading(&self) -> bool {
        self.recs.is_none() && matches!(self.phase, Phase::Idle | Phase::Loading)
    }

    /// The backend's answer. A stale cache is shown while the rebuild is asked for.
    pub fn on_resp(&mut self, recs: Option<Recs>, stale: bool, now: f64) -> Option<Req> {
        if recs.is_some() {
            self.recs = recs;
        }
        if stale {
            self.phase = Phase::Loading;
            return Some(Req::Recs { refresh: true });
        }
        self.phase = Phase::Done(now);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Link;
    use serde_json::json;

    fn track(title: &str, artist: &str) -> Track {
        Track { id: format!("{title}-id"), title: title.into(), artists: vec![Link { name: artist.into(), id: None }], album: None, duration: None, thumbs: vec![], track_nr: None, plays: None, music_video: false, video: false, explicit: false, stands_for: None }
    }

    fn seed_of(a: &str, t: &str) -> Seed {
        Seed { artist: a.into(), title: t.into() }
    }

    #[test]
    fn created_for_keeps_the_newest_of_the_three_lists() {
        let ext = |patch: &str| json!({"https://musicbrainz.org/doc/jspf#playlist": {"additional_metadata": {"algorithm_metadata": {"source_patch": patch}}}});
        let v = json!({"playlists": [
            {"playlist": {"title": "Weekly Jams for x, week of 2026-12-07 Mon", "identifier": "https://listenbrainz.org/playlist/aaaa-1", "extension": ext("weekly-jams")}},
            {"playlist": {"title": "Weekly Jams for x, week of 2026-11-30 Mon", "identifier": "https://listenbrainz.org/playlist/old", "extension": ext("weekly-jams")}},
            {"playlist": {"title": "Weekly Exploration for x", "identifier": "https://listenbrainz.org/playlist/bbbb-2", "extension": ext("weekly-exploration")}},
            {"playlist": {"title": "Daily Jams for x", "identifier": "https://listenbrainz.org/playlist/cccc-3"}},
            {"playlist": {"title": "Top Missed Recordings of 2025", "identifier": "https://listenbrainz.org/playlist/dddd-4", "extension": ext("top-missed-recordings-2025")}},
        ]});
        assert_eq!(created_for(&v), [(KINDS[0], "aaaa-1".to_owned()), (KINDS[1], "bbbb-2".to_owned()), (KINDS[2], "cccc-3".to_owned())]);
        assert!(created_for(&json!({})).is_empty());
    }

    #[test]
    fn jspf_tracks_become_seeds() {
        let v = json!({"playlist": {"track": [
            {"title": "Song", "creator": "Artist", "identifier": ["https://musicbrainz.org/recording/1"]},
            {"title": "", "creator": "Nobody"},
            {"title": "Other", "creator": " Band "},
        ]}});
        assert_eq!(jspf(&v), [seed_of("Artist", "Song"), seed_of("Band", "Other")]);
    }

    #[test]
    fn cf_ids_resolve_through_metadata_in_order() {
        let v = json!({"payload": {"mbids": [{"recording_mbid": "m1", "score": 0.9}, {"recording_mbid": "m2", "score": 0.5}, {"recording_mbid": "m3", "score": 0.4}]}});
        let ids = cf_mbids(&v);
        assert_eq!(ids, ["m1", "m2", "m3"]);
        let meta = json!({"m2": {"artist": {"name": "B"}, "recording": {"name": "Two"}}, "m1": {"artist": {"name": "A"}, "recording": {"name": "One"}}});
        // m3 has no metadata and is dropped.
        assert_eq!(cf_seeds(&ids, &meta), [seed_of("A", "One"), seed_of("B", "Two")]);
    }

    #[test]
    fn lastfm_lists_take_one_result_as_an_object() {
        let many = json!([{"name": "S", "artist": {"name": "A"}}, {"name": "T", "artist": {"name": "B"}}]);
        let one = json!({"name": "S", "artist": {"name": "A"}});
        assert_eq!(lf_tracks(&many), [seed_of("A", "S"), seed_of("B", "T")]);
        assert_eq!(lf_tracks(&one), [seed_of("A", "S")]);
        assert!(lf_tracks(&json!(null)).is_empty());
        assert_eq!(lf_artists(&json!([{"name": "X"}, {"name": " "}, {"name": "Y"}])), ["X", "Y"]);
    }

    #[test]
    fn interleave_deals_round_robin_and_skips_repeats() {
        let a = vec![seed_of("A", "1"), seed_of("A", "2")];
        let b = vec![seed_of("B", "1"), seed_of("a", "1"), seed_of("B", "2")];
        let skip = HashSet::from([key("B", "2")]);
        let out = interleave(vec![a, b], &skip);
        let names: Vec<String> = out.iter().map(|s| format!("{}{}", s.artist, s.title)).collect();
        assert_eq!(names, ["A1", "B1", "A2"]);
    }

    #[test]
    fn matching_wants_the_artist_and_a_similar_title() {
        let s = seed_of("Kendrick Lamar", "Money Trees");
        assert!(matches(&track("Money Trees", "Kendrick Lamar"), &s));
        assert!(matches(&track("Money Trees (Remastered 2022)", "kendrick lamar"), &s));
        assert!(!matches(&track("Money Trees", "Some Cover Band"), &s));
        assert!(!matches(&track("Swimming Pools", "Kendrick Lamar"), &s));
        assert!(!matches(&track("!!!", "Kendrick Lamar"), &seed_of("Kendrick Lamar", "???")));
    }

    /// What Last.fm answers (trimmed from real replies, names made up).
    #[test]
    fn last_fm_answers_become_seeds() {
        let top = json!({"toptracks": {"track": [
            {"name": "Song A", "playcount": "40", "artist": {"name": "Artist X", "mbid": ""}, "@attr": {"rank": "1"}},
            {"name": "Song B", "artist": {"name": "Artist Y"}, "@attr": {"rank": "2"}}
        ], "@attr": {"user": "u", "total": "2"}}});
        assert_eq!(lf_tracks(&top["toptracks"]["track"]), [seed_of("Artist X", "Song A"), seed_of("Artist Y", "Song B")]);
        let similar = json!({"similartracks": {"track": [
            {"name": "Near", "match": 1, "artist": {"name": "Artist Z", "url": "https://www.last.fm/music/Artist+Z"}}
        ], "@attr": {"artist": "Artist X"}}});
        assert_eq!(lf_tracks(&similar["similartracks"]["track"]), [seed_of("Artist Z", "Near")]);
        // A user with no history gets an empty list, or no key at all.
        assert!(lf_tracks(&json!({"toptracks": {"track": [], "@attr": {}}})["toptracks"]["track"]).is_empty());
        assert!(lf_tracks(&json!({"toptracks": {"@attr": {}}})["toptracks"]["track"]).is_empty());
        let arts = json!({"similarartists": {"artist": [{"name": "Near One", "match": "1"}, {"name": "Near Two"}]}});
        assert_eq!(lf_artists(&arts["similarartists"]["artist"]), ["Near One", "Near Two"]);
        assert_eq!(lf_artists(&json!({"topartists": {"artist": {"name": "Only"}}})["topartists"]["artist"]), ["Only"]);
    }

    #[test]
    fn last_fm_seeds_pick_a_youtube_music_song() {
        let found = || vec![track("Near (Live)", "Someone Else"), track("Near - Remastered", "Artist Z"), track("Other", "Artist Z")];
        assert_eq!(pick(found(), &seed_of("Artist Z", "Near")).map(|t| t.title), Some("Near - Remastered".to_owned()));
        assert_eq!(pick(found(), &seed_of("artist z", "")).map(|t| t.title), Some("Near - Remastered".to_owned()), "an artist is their first song");
        assert!(pick(found(), &seed_of("Nobody", "")).is_none());
        assert!(pick(vec![], &seed_of("Artist Z", "Near")).is_none());
    }

    #[test]
    fn last_fm_requests_are_signed_like_its_docs() {
        // Sorted by name, no separators, the secret last (format and api_sig are not signed).
        let sig = crate::lastfm::signature(&[("method", "auth.getSession"), ("token", "yyyyyyy"), ("api_key", "xxxxxxxx")], "mysecret");
        assert_eq!(sig, "a5a32f5a2fef8690ff405269a532a1c3");
        // Not percent-encoded, and non-ASCII is hashed as UTF-8.
        let sig = crate::lastfm::signature(&[("track", "a b(sk)"), ("method", "track.getSimilar"), ("artist", "Björk & Co."), ("api_key", "K"), ("sk", "SK")], "mysecret");
        assert_eq!(sig, "bd4ccae5beff0a8c8671145ec4790a95");
    }

    /// Run with YTM_LASTFM_API_KEY and YTM_LASTFM_API_SECRET set to see the other side.
    #[test]
    fn last_fm_is_on_only_with_a_key_in_the_build() {
        let keyed = ["YTM_LASTFM_API_KEY", "YTM_LASTFM_API_SECRET"].iter().all(|v| std::env::var(v).is_ok_and(|x| !x.trim().is_empty()));
        assert_eq!(crate::lastfm::available(), keyed);
        if !keyed {
            assert!(lf_user().is_none(), "no key: no Last.fm shelves");
        }
    }

    #[test]
    fn nobody_signed_in_asks_for_nothing_and_users_changing_starts_over() {
        let mut s = State::default();
        assert!(s.want(0.0, None, None).is_none());
        assert!(!s.loading() || s.recs.is_none());
        assert!(matches!(s.want(1.0, None, Some("fm")), Some(Req::Recs { refresh: false })));
        assert!(s.loading());
        s.on_resp(Some(Recs::default()), false, 2.0);
        assert!(!s.loading());
        assert!(matches!(s.want(3.0, Some("lb"), Some("fm")), Some(Req::Recs { refresh: false })), "another set of users");
        assert!(s.recs.is_none());
    }

    #[test]
    fn rate_limit_headers_set_the_pause() {
        assert_eq!(pause(Some(20), Some(5), false), Duration::ZERO);
        assert_eq!(pause(Some(1), Some(5), false), Duration::from_secs(5));
        assert_eq!(pause(None, None, false), Duration::ZERO);
        assert_eq!(pause(Some(0), Some(900), false), Duration::from_secs(MAX_WAIT));
        assert_eq!(pause(None, None, true), Duration::from_secs(1));
    }

    #[test]
    fn a_set_is_fresh_for_the_ttl() {
        let r = Recs { fetched: 1000, ..Default::default() };
        assert!(r.fresh(1000 + TTL - 1));
        assert!(!r.fresh(1000 + TTL));
    }

    #[test]
    fn the_cache_survives_a_round_trip() {
        let r = Recs { fetched: 5, lb_user: Some("u".into()), lf_user: None, shelves: vec![Shelf { kind: KINDS[3].into(), tracks: vec![track("T", "A")] }] };
        let dir = std::env::temp_dir().join(format!("ytm-recs-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        store(&dir, &r);
        assert_eq!(load(&dir), Some(r));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn state_shows_a_stale_cache_while_it_rebuilds() {
        let mut s = State::default();
        assert!(matches!(s.want(0.0, Some("u"), None), Some(Req::Recs { refresh: false })));
        assert!(s.want(1.0, Some("u"), None).is_none(), "asked once");
        let old = Recs { fetched: 1, ..Default::default() };
        assert!(matches!(s.on_resp(Some(old.clone()), true, 2.0), Some(Req::Recs { refresh: true })));
        assert_eq!(s.recs, Some(old));
        assert!(s.on_resp(None, false, 3.0).is_none());
        assert!(s.recs.is_some(), "a failed rebuild keeps the old shelves");
        assert!(s.want(10.0, Some("u"), None).is_none());
        assert!(matches!(s.want(3.0 + TTL as f64 + 1.0, Some("u"), None), Some(Req::Recs { refresh: true })));
    }
}
