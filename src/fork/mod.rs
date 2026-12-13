//! Carl's fork: everything not in upstream lives under this module, so
//! `git pull upstream main` only ever has to merge the few one-line hooks
//! listed in docs/FORK.md.

/// Kill switch for the self-updater (see `updatable()` in ui/mod.rs). The updater
/// reads the fork's own releases (`REPO`), built daily by
/// .github/workflows/fork-release.yml, never upstream's.
pub const NO_SELF_UPDATE: bool = false;

/// `REPO` as a literal, for `concat!` (which can't take a const).
#[macro_export]
macro_rules! fork_repo {
    () => {
        "CarlosFares/ytm-rs"
    };
}

pub mod dump;
pub mod home_ext;
pub mod listen_log;
pub mod profiles;
#[cfg(test)]
mod raster;
pub mod recs;
pub mod replay_ui;
pub mod suggestions;

/// What the fork keeps in the `App` (one field, `App::fork`).
#[derive(Default)]
pub struct State {
    pub suggestions: suggestions::State,
    pub profiles: profiles::State,
    pub recs: recs::State,
    pub tracker: listen_log::Tracker,
    pub replay: replay_ui::ReplayState,
}

/// The GitHub repo the updater reads releases from.
#[allow(dead_code)]
pub const REPO: &str = fork_repo!();
