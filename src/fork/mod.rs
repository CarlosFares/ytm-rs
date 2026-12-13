//! Carl's fork additions, kept out of upstream files (hooks listed in docs/FORK.md).

pub mod listen_log;
pub mod replay_ui;

/// The fork's state on the app.
#[derive(Default)]
pub struct ForkState {
    pub tracker: listen_log::Tracker,
    pub replay: replay_ui::ReplayState,
}
