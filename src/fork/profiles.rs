//! Fork: audio profiles. A song, or a playlist, can keep its own equalizer, speed, pitch,
//! reverb and stereo settings; they're applied as the song starts (track, then playlist, then
//! the listener's own). This is the logic, with no UI in it: `crate::ui::fork_profiles`
//! reads and sets the `App`'s fields and calls in here.
//!
//! The listener's own ("global") settings are kept aside in `Active::globals` for as long as
//! a profile is sounding, so `App::save` writes those, and leaving the profiled song puts
//! them back. Changes made meanwhile only reach the live sound until saved to the profile.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use serde::{Deserialize, Serialize};

use crate::audio::eq;
use crate::audio::tempo::{MAX_SEMITONES, MAX_SPEED, MIN_SPEED};

/// Profiles kept per kind. Past this, new ones aren't taken (there's a message).
pub const MAX_PROFILES: usize = 5000;
const FILE: &str = "profiles.json";

/// All the audio settings a profile holds: what `App` keeps for the sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub eq_on: bool,
    pub eq_gains: eq::Gains,
    /// `Crossfeed::key`.
    pub crossfeed: String,
    pub mono: bool,
    pub balance: i8,
    pub tempo_on: bool,
    pub speed: f32,
    pub keep_pitch: bool,
    pub transpose: i32,
    pub reverb: u8,
    /// `RoomSize::key`.
    pub reverb_room: String,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            eq_on: false,
            eq_gains: [0.0; 10],
            crossfeed: "off".into(),
            mono: false,
            balance: 0,
            tempo_on: false,
            speed: 1.0,
            keep_pitch: true,
            transpose: 0,
            reverb: 0,
            reverb_room: "room".into(),
        }
    }
}

impl Snapshot {
    /// A file edited by hand, or from another version, can't push the sound out of range.
    pub fn sanitized(mut self) -> Self {
        for g in &mut self.eq_gains {
            *g = if g.is_finite() { g.clamp(-eq::MAX_DB, eq::MAX_DB) } else { 0.0 };
        }
        self.speed = if self.speed.is_finite() { self.speed.clamp(MIN_SPEED, MAX_SPEED) } else { 1.0 };
        self.transpose = self.transpose.clamp(-MAX_SEMITONES, MAX_SEMITONES);
        self.reverb = self.reverb.min(100);
        self.balance = self.balance.clamp(-100, 100);
        self
    }

    /// Speed, transpose or reverb off normal: the speed button must be on for it to sound.
    pub fn tempo_changed(&self) -> bool {
        (self.speed - 1.0).abs() > 0.001 || self.transpose != 0 || self.reverb > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Track,
    Playlist,
}

/// What's kept on disk: `profiles.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub tracks: BTreeMap<String, Snapshot>,
    pub playlists: BTreeMap<String, Snapshot>,
}

impl Store {
    /// Track beats playlist.
    pub fn resolve(&self, track: Option<&str>, list: Option<&str>) -> Option<(Source, &Snapshot)> {
        track
            .and_then(|t| self.tracks.get(t))
            .map(|p| (Source::Track, p))
            .or_else(|| list.and_then(|l| self.playlists.get(l)).map(|p| (Source::Playlist, p)))
    }

    fn map(&mut self, source: Source) -> &mut BTreeMap<String, Snapshot> {
        match source {
            Source::Track => &mut self.tracks,
            Source::Playlist => &mut self.playlists,
        }
    }
}

/// A profile sounding now, and what to go back to.
#[derive(Clone, Debug, PartialEq)]
pub struct Active {
    pub source: Source,
    pub globals: Snapshot,
}

#[derive(Default)]
pub struct State {
    pub store: Store,
    pub active: Option<Active>,
    /// The listener's settings as the current song started with no profile: what to keep
    /// aside if they save one to it.
    baseline: Option<Snapshot>,
    /// (song, list) the last switch was for, so seeks, rebuilt streams and repeats don't
    /// undo what was tweaked since.
    last: Option<(String, Option<String>)>,
    jam_seen: bool,
    /// Whether the last frame had profiles on.
    on_seen: bool,
    dir: Option<PathBuf>,
    loading: Option<Receiver<Store>>,
    writer: Option<Writer>,
}

impl State {
    /// Starts reading the file, once, off the UI thread.
    pub fn begin(&mut self, dir: &Path) {
        if self.dir.is_some() {
            return;
        }
        self.dir = Some(dir.to_owned());
        let (tx, rx) = channel();
        let path = dir.join(FILE);
        let spawned = std::thread::Builder::new().name("profiles-load".into()).spawn(move || {
            let store = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Store>(&b).ok()).unwrap_or_default();
            let _ = tx.send(store);
        });
        if spawned.is_ok() {
            self.loading = Some(rx);
        }
    }

    /// Every frame (cheap): takes the file in when it's read. True the frame it arrives.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else { return false };
        match rx.try_recv() {
            Ok(mut store) => {
                for p in store.tracks.values_mut().chain(store.playlists.values_mut()) {
                    *p = std::mem::take(p).sanitized();
                }
                // Keep what was saved this session before it arrived.
                for (k, v) in std::mem::take(&mut self.store.tracks) {
                    store.tracks.insert(k, v);
                }
                for (k, v) in std::mem::take(&mut self.store.playlists) {
                    store.playlists.insert(k, v);
                }
                self.store = store;
                self.loading = None;
                self.last = None;
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(_) => {
                self.loading = None;
                false
            }
        }
    }

    /// The song sounding changed (or may have): what to put on the sound, if anything.
    /// `live`: the settings as they are now. `Some` is to be applied; `restore` says it's
    /// the listener's own back (so the speed button isn't kept on for it).
    pub fn switch(&mut self, track: Option<&str>, list: Option<&str>, jam: bool, live: &Snapshot) -> Option<Change> {
        let key = track.map(|t| (t.to_owned(), list.map(str::to_owned)));
        let want = if jam { None } else { self.store.resolve(track, list).map(|(s, p)| (s, p.clone())) };
        if !jam && key == self.last && self.active.is_some() == want.is_some() {
            return None;
        }
        self.last = if jam { None } else { key };
        match want {
            None => {
                self.baseline = Some(live.clone());
                self.active.take().map(|a| Change::Restore(a.globals))
            }
            Some((source, profile)) => {
                let globals = self.active.take().map_or_else(|| live.clone(), |a| a.globals);
                self.baseline = None;
                self.active = Some(Active { source, globals });
                Some(Change::Apply(profile))
            }
        }
    }

    /// Nothing is playing any more (the queue ended or was cleared), or a jam began: the
    /// listener's own settings come back, and the next song starts afresh.
    pub fn release(&mut self) -> Option<Snapshot> {
        self.last = None;
        self.active.take().map(|a| a.globals)
    }

    /// True the first frame profiles are on after having been off.
    pub fn switched_on(&mut self) -> bool {
        !std::mem::replace(&mut self.on_seen, true)
    }

    pub fn switched_off(&mut self) {
        self.on_seen = false;
    }

    /// Jam started or ended since the last call.
    pub fn jam_changed(&mut self, jam: bool) -> bool {
        std::mem::replace(&mut self.jam_seen, jam) != jam
    }

    /// Keeps `live` as the profile of `source` for `id`. False if there's no room.
    pub fn save(&mut self, source: Source, id: &str, track: Option<&str>, list: Option<&str>, live: &Snapshot) -> bool {
        let map = self.store.map(source);
        if !map.contains_key(id) && map.len() >= MAX_PROFILES {
            return false;
        }
        map.insert(id.to_owned(), live.clone());
        let now = self.store.resolve(track, list).map(|(s, _)| s);
        match (&mut self.active, now) {
            (Some(a), Some(s)) => a.source = s,
            (None, Some(s)) => {
                let globals = self.baseline.take().unwrap_or_else(|| live.clone());
                self.active = Some(Active { source: s, globals });
            }
            _ => {}
        }
        self.persist();
        true
    }

    /// Removes the profile sounding (the track's, else the playlist's). The caller switches again.
    pub fn reset(&mut self, track: Option<&str>, list: Option<&str>) -> bool {
        let Some((source, id)) = (match self.store.resolve(track, list) {
            Some((Source::Track, _)) => track.map(|t| (Source::Track, t)),
            Some((Source::Playlist, _)) => list.map(|l| (Source::Playlist, l)),
            None => None,
        }) else {
            return false;
        };
        self.store.map(source).remove(id);
        self.last = None;
        self.persist();
        true
    }

    /// Hands the file to the writer thread: the latest wins, and it's written whole to a
    /// temporary and renamed over, so a crash never leaves half of it.
    fn persist(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        let Ok(json) = serde_json::to_string(&self.store) else { return };
        self.writer.get_or_insert_with(|| Writer::spawn(dir)).send(json);
    }
}

/// What a switch asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Apply(Snapshot),
    Restore(Snapshot),
}

/// One thread, alive as long as the state is: dropping it flushes what's queued and ends it.
struct Writer {
    tx: Option<Sender<String>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Writer {
    fn spawn(dir: PathBuf) -> Self {
        let (tx, rx) = channel::<String>();
        let handle = std::thread::Builder::new()
            .name("profiles-save".into())
            .spawn(move || {
                while let Ok(mut json) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        json = newer;
                    }
                    let tmp = dir.join(format!("{FILE}.tmp"));
                    if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&tmp, json).is_ok() {
                        let _ = std::fs::rename(&tmp, dir.join(FILE));
                    }
                }
            })
            .ok();
        Self { tx: Some(tx), handle }
    }

    fn send(&self, json: String) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(json);
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(speed: f32) -> Snapshot {
        Snapshot { speed, tempo_on: true, ..Default::default() }
    }

    fn state() -> State {
        let mut s = State::default();
        s.store.tracks.insert("t1".into(), snap(1.5));
        s.store.playlists.insert("pl".into(), snap(0.8));
        s
    }

    #[test]
    fn track_beats_playlist_beats_global() {
        let s = state();
        assert_eq!(s.store.resolve(Some("t1"), Some("pl")).map(|(k, p)| (k, p.speed)), Some((Source::Track, 1.5)));
        assert_eq!(s.store.resolve(Some("t2"), Some("pl")).map(|(k, p)| (k, p.speed)), Some((Source::Playlist, 0.8)));
        assert!(s.store.resolve(Some("t2"), Some("other")).is_none());
        assert!(s.store.resolve(Some("t2"), None).is_none());
    }

    #[test]
    fn globals_are_kept_and_restored() {
        let mut s = state();
        let global = Snapshot { eq_on: true, ..Default::default() };
        assert_eq!(s.switch(Some("t1"), Some("pl"), false, &global), Some(Change::Apply(snap(1.5))));
        assert_eq!(s.active.as_ref().unwrap().globals, global);
        // Tweaked meanwhile: the next profile still goes back to the real globals.
        let tweaked = Snapshot { eq_on: false, speed: 1.7, ..snap(1.5) };
        assert_eq!(s.switch(Some("t3"), Some("pl"), false, &tweaked), Some(Change::Apply(snap(0.8))));
        assert_eq!(s.active.as_ref().unwrap().globals, global);
        assert_eq!(s.switch(Some("t4"), None, false, &tweaked), Some(Change::Restore(global)));
        assert!(s.active.is_none());
        assert_eq!(s.switch(Some("t5"), None, false, &Snapshot::default()), None);
    }

    #[test]
    fn same_song_again_keeps_tweaks() {
        let mut s = state();
        let g = Snapshot::default();
        assert!(s.switch(Some("t1"), None, false, &g).is_some());
        // A seek rebuilding the stream, or repeat-one: no reapply over what was tweaked.
        assert_eq!(s.switch(Some("t1"), None, false, &snap(1.9)), None);
        assert_eq!(s.active.as_ref().unwrap().globals, g);
    }

    #[test]
    fn gapless_switch_from_profile_to_plain_and_back() {
        let mut s = state();
        let g = Snapshot::default();
        s.switch(Some("t1"), None, false, &g);
        assert_eq!(s.switch(Some("t2"), None, false, &snap(1.5)), Some(Change::Restore(g.clone())));
        assert_eq!(s.switch(Some("t1"), None, false, &g), Some(Change::Apply(snap(1.5))));
    }

    #[test]
    fn jam_and_queue_end_release() {
        let mut s = state();
        let g = Snapshot::default();
        s.switch(Some("t1"), None, false, &g);
        assert_eq!(s.switch(Some("t1"), None, true, &snap(1.5)), Some(Change::Restore(g.clone())));
        assert_eq!(s.switch(Some("t1"), None, false, &g), Some(Change::Apply(snap(1.5))));
        assert_eq!(s.release(), Some(g.clone()));
        assert_eq!(s.release(), None);
        // The same song started again after the queue ended gets its profile.
        assert!(s.switch(Some("t1"), None, false, &g).is_some());
    }

    #[test]
    fn save_and_reset() {
        let mut s = State::default();
        let g = Snapshot::default();
        s.switch(Some("a"), Some("pl"), false, &g);
        let live = snap(1.25);
        assert!(s.save(Source::Playlist, "pl", Some("a"), Some("pl"), &live));
        assert_eq!(s.active, Some(Active { source: Source::Playlist, globals: g.clone() }));
        assert!(s.save(Source::Track, "a", Some("a"), Some("pl"), &snap(1.1)));
        assert_eq!(s.active.as_ref().unwrap().source, Source::Track);
        // Removing the track's falls back to the playlist's.
        assert!(s.reset(Some("a"), Some("pl")));
        assert_eq!(s.switch(Some("a"), Some("pl"), false, &snap(1.1)), Some(Change::Apply(live)));
        assert!(s.reset(Some("a"), Some("pl")));
        assert_eq!(s.switch(Some("a"), Some("pl"), false, &snap(1.1)), Some(Change::Restore(g)));
        assert!(!s.reset(Some("a"), Some("pl")));
    }

    #[test]
    fn sanitized_clamps() {
        let p = Snapshot { speed: 9.0, transpose: 40, reverb: 200, balance: 120, eq_gains: [99.0; 10], ..Default::default() }.sanitized();
        assert_eq!((p.speed, p.transpose, p.reverb, p.balance, p.eq_gains[0]), (MAX_SPEED, MAX_SEMITONES, 100, 100, eq::MAX_DB));
        assert_eq!(Snapshot { speed: f32::NAN, ..Default::default() }.sanitized().speed, 1.0);
    }

    #[test]
    fn file_round_trips_off_thread() {
        let dir = std::env::temp_dir().join(format!("ytm-profiles-test-{}", std::process::id()));
        {
            let mut s = State::default();
            s.begin(&dir);
            s.save(Source::Track, "x", Some("x"), None, &snap(1.3));
        } // dropping flushes the writer
        let mut s = State::default();
        s.begin(&dir);
        let t = std::time::Instant::now();
        while !s.poll() && t.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(s.store.tracks.get("x").map(|p| p.speed), Some(1.3));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
