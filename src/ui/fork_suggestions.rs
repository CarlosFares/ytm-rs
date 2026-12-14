//! Fork: the "Recommended songs" section under one of your own playlists (state and
//! parsing in `crate::fork::suggestions`). Drawn only while that page shows it, and
//! asked for once per playlist.

use egui::{Align, Layout, RichText, Ui, vec2};

use super::pages::Rows;
use super::widgets;
use super::{Action, App};
use crate::theme::{self, icon};
use crate::ytm::Duplicates;

/// Rows the section holds while its songs are on their way (a batch is about 7).
const PLACEHOLDER_ROWS: usize = 5;

/// The section's heading, the same whether it is loading or loaded; `refresh` draws the
/// button, if given, and says whether it was clicked.
fn heading(ui: &mut Ui, refresh: Option<bool>) -> bool {
    ui.add_space(30.0);
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("fork-suggestions-title")).font(theme::bold(20.0)).color(theme::text()));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(can) = refresh
                && widgets::pill(ui, tr!("fork-suggestions-refresh"), None, false).clicked()
            {
                clicked = can;
            }
        });
    });
    ui.add_space(6.0);
    clicked
}

/// `show`: the page is your own, whole playlist (so the section is wanted at all). Below
/// the playlist's songs, so what loads here never moves anything above it.
pub(super) fn section(app: &mut App, ui: &mut Ui, id: &str, show: bool, now: f64) {
    if !show || !app.fork.settings.suggestions {
        return;
    }
    if let Some(req) = app.fork.suggestions.want(id, now) {
        app.backend.request(req);
    }
    let rows = Rows::new(app, now);
    let Some(ready) = app.fork.suggestions.ready(id, now) else {
        // The space the songs will take, so they don't push what follows.
        if app.fork.suggestions.loading(id, now) {
            heading(ui, None);
            widgets::skeleton_rows(ui, now, PLACEHOLDER_ROWS);
        }
        return;
    };
    let (can_refresh, refreshing) = (ready.can_refresh(), ready.refreshing());
    // Nothing offered (YouTube had none for it): no section at all.
    if ready.open().next().is_none() && !can_refresh && !refreshing {
        return;
    }
    let refresh = heading(ui, (can_refresh || refreshing).then_some(can_refresh));
    let mut add = None;
    let mut play = None;
    let height = widgets::row_height(ui);
    // A refresh swaps the whole batch, so its placeholder takes the old rows' place
    // (same count, nothing below moves) instead of sitting under songs about to go.
    if refreshing {
        widgets::skeleton_rows(ui, now, ready.open().count().max(1));
    }
    for (i, t) in ready.open().enumerate().filter(|_| !refreshing) {
        ui.push_id(("fork-suggestion", &t.id), |ui| {
            let o = rows.opts(&app.liked, t, None, false);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 46.0).max(1.0);
                let resp = ui.allocate_ui_with_layout(vec2(w, height), Layout::top_down(Align::Min), |ui| widgets::track_row(ui, t, &o, &mut app.actions)).inner;
                if resp.clicked() {
                    play = Some(i);
                }
                if widgets::icon_button(ui, icon::LIST_PLUS, 18.0, tr!("fork-suggestions-add"), false).clicked() {
                    add = Some(i);
                }
            });
        });
    }
    if let Some(i) = play {
        let songs: Vec<_> = ready.open().cloned().collect();
        app.actions.push(Action::Play(songs, i));
    }
    if let Some(t) = add.and_then(|i| ready.open().nth(i).cloned()) {
        app.fork.suggestions.added(id, &t.id);
        app.add_to_playlist(id.to_owned(), std::slice::from_ref(&t), Duplicates::Skip, false);
    }
    if refresh && let Some(req) = app.fork.suggestions.refresh(id, now) {
        app.backend.request(req);
    }
}
