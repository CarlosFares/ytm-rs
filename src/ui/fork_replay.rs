//! Fork: the Replay page's seam to the app. It hands the page the accent and the data
//! folder, and finds artists' pictures through the app's own `Req::ArtistPicture`
//! (answered off the UI thread, kept in `artist_pics`), each artist asked for once.

use egui::Ui;

use super::App;
use crate::backend::Req;
use crate::fork::replay_ui::{self, Look};

pub(super) fn page(app: &mut App, ui: &mut Ui) {
    let asks = app.fork.replay.pictures(|key| match app.artist_pics.get(key) {
        Some(Some(badge)) => Look::Have(badge.url.clone()),
        Some(None) => Look::Wait,
        None => Look::Ask,
    });
    for (id, name) in asks {
        // A placeholder, so nothing else asks again before the answer is in.
        app.artist_pics.insert(id.clone(), None);
        app.backend.request(Req::ArtistPicture { id, name });
    }
    let accent = app.accent_color();
    replay_ui::page(&mut app.fork.replay, app.backend.data_dir(), &mut app.actions, ui, accent);
}
