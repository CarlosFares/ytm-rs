//! Fork: which of the fork's features are on (Settings › General › Extras). All start on.
//! A feature that is off does no work: it asks for nothing, reads and writes nothing.

use std::sync::atomic::{AtomicBool, Ordering};

/// `Settings::home_shelves`, for `home_ext::keep_video`, which runs where the `App` isn't
/// at hand (the feed's parser, on the backend's thread).
static HOME_SHELVES: AtomicBool = AtomicBool::new(true);

/// Whether the feed keeps the video rows of its song shelves (see `home_ext`).
pub fn home_shelves() -> bool {
    HOME_SHELVES.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// YouTube Music's own song shelves on Home, in full.
    pub home_shelves: bool,
    /// "Recommended songs" under your own playlists.
    pub suggestions: bool,
    /// Home shelves from ListenBrainz and Last.fm.
    pub recs: bool,
    /// Counting what is heard, for Replay.
    pub replay_track: bool,
    /// The Replay page, and its row in the sidebar.
    pub replay_page: bool,
    /// A song's or playlist's own sound settings.
    pub profiles: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { home_shelves: true, suggestions: true, recs: true, replay_track: true, replay_page: true, profiles: true }
    }
}

/// The saved key of each setting, in `Settings`' order.
const KEYS: [&str; 6] = ["fork_home_shelves", "fork_suggestions", "fork_recs", "fork_replay_track", "fork_replay_page", "fork_profiles"];

impl Settings {
    /// From the saved settings; anything not saved is on.
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Self {
        let on = |i: usize| get(KEYS[i]).is_none_or(|v| v == "1");
        let s = Self { home_shelves: on(0), suggestions: on(1), recs: on(2), replay_track: on(3), replay_page: on(4), profiles: on(5) };
        s.publish();
        s
    }

    pub fn save(&self, mut set: impl FnMut(&str, String)) {
        let values = [self.home_shelves, self.suggestions, self.recs, self.replay_track, self.replay_page, self.profiles];
        for (k, v) in KEYS.into_iter().zip(values) {
            set(k, if v { "1" } else { "0" }.to_owned());
        }
    }

    /// Hands on what code outside the `App` reads. Call after a change.
    pub fn publish(&self) {
        HOME_SHELVES.store(self.home_shelves, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn everything_starts_on() {
        assert_eq!(Settings::load(|_| None), Settings::default());
        assert!(Settings::default().recs);
    }

    #[test]
    fn saved_values_come_back() {
        let s = Settings { suggestions: false, replay_track: false, ..Default::default() };
        let mut saved = HashMap::new();
        s.save(|k, v| {
            saved.insert(k.to_owned(), v);
        });
        assert_eq!(Settings::load(|k| saved.get(k).cloned()), s);
        Settings::default().publish();
    }
}
