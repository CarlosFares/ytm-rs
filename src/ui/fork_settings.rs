//! Fork: Settings › General › Extra features, one switch for each thing the fork adds
//! (the settings are `crate::fork::settings::Settings`, saved with the others).

use egui::Ui;

use super::App;
use super::fork_kit::pill;
use super::pages::{divider, setting_row, settings_section, toggle};

pub(super) fn section(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("fork-settings-title"), None, None, |ui| {
        let s = &mut app.fork.settings;
        let rows = [
            (tr!("fork-settings-home-shelves"), tr!("fork-settings-home-shelves-desc"), &mut s.home_shelves),
            (tr!("fork-settings-suggestions"), tr!("fork-settings-suggestions-desc"), &mut s.suggestions),
            (tr!("fork-settings-recs"), tr!("fork-settings-recs-desc"), &mut s.recs),
            (tr!("fork-settings-replay-track"), tr!("fork-settings-replay-track-desc"), &mut s.replay_track),
            (tr!("fork-settings-replay-page"), tr!("fork-settings-replay-page-desc"), &mut s.replay_page),
            (tr!("fork-settings-profiles"), tr!("fork-settings-profiles-desc"), &mut s.profiles),
        ];
        let mut changed = false;
        for (i, (title, desc, on)) in rows.into_iter().enumerate() {
            if i != 0 {
                divider(ui);
            }
            setting_row(ui, title, Some(desc), |ui| changed |= toggle(ui, on, title).changed());
        }
        if changed {
            s.publish();
        }
        divider(ui);
        clear_history(app, ui);
    });
}

/// Replay's Clear history: a first click asks, a second deletes (off the UI thread).
fn clear_history(app: &mut App, ui: &mut Ui) {
    let dir = app.backend.data_dir().to_owned();
    let replay = &mut app.fork.replay;
    setting_row(ui, tr!("replay-clear"), Some(tr!("replay-clear-desc")), |ui| {
        if replay.confirm_clear {
            if pill(ui, tr!("replay-clear-confirm"), None, true).clicked() {
                replay.confirm_clear = false;
                replay.invalidate();
                let _ = std::thread::Builder::new().name("replay-clear".into()).spawn(move || crate::fork::listen_log::clear(&dir));
            }
            if pill(ui, tr!("replay-clear-cancel"), None, false).clicked() {
                replay.confirm_clear = false;
            }
        } else if pill(ui, tr!("replay-clear"), None, false).clicked() {
            replay.confirm_clear = true;
        }
    });
}
