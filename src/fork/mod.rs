//! Carl's fork: everything not in upstream lives under this module, so
//! `git pull upstream main` only ever has to merge the few one-line hooks
//! listed in docs/FORK.md.

/// Kill switch for the self-updater (see `updatable()` in ui/mod.rs). The updater
/// reads the fork's own releases (`fork_repo!`), built daily by
/// .github/workflows/fork-release.yml, never upstream's.
pub const NO_SELF_UPDATE: bool = false;

/// The GitHub repo the updater reads releases from, as a literal for `concat!`.
#[macro_export]
macro_rules! fork_repo {
    () => {
        "CarlosFares/ytm-rs"
    };
}

pub mod home_ext;
pub mod insights;
pub mod listen_log;
pub mod profiles;
#[cfg(test)]
mod raster;
pub mod recs;
mod replay_charts;
mod replay_taste;
pub mod replay_ui;
pub mod settings;
pub mod suggestions;

/// What the fork keeps in the `App` (one field, `App::fork`).
#[derive(Default)]
pub struct State {
    pub settings: settings::Settings,
    pub suggestions: suggestions::State,
    pub profiles: profiles::State,
    pub recs: recs::State,
    pub tracker: listen_log::Tracker,
    pub replay: replay_ui::ReplayState,
}

impl State {
    /// From the saved settings (see `settings::Settings::load`).
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Self {
        Self { settings: settings::Settings::load(get), ..Default::default() }
    }
}
