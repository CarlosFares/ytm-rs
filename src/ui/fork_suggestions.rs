//! Fork: the "Recommended songs" section under one of your own playlists (state and
//! parsing in `crate::fork::suggestions`). Drawn only while that page shows it, and
//! asked for once per playlist.

use egui::{Align, Layout, RichText, Ui, vec2};

use super::pages::Rows;
use super::widgets;
use super::{Action, App};
use crate::theme::{self, icon};
use crate::ytm::Duplicates;

/// `show`: the page is your own, whole playlist (so the section is wanted at all).
pub(super) fn section(app: &mut App, ui: &mut Ui, id: &str, show: bool, now: f64) {
    if !show {
        return;
    }
    if let Some(req) = app.fork.suggestions.want(id, now) {
        app.backend.request(req);
    }
    let rows = Rows::new(app, now);
    let (songs, can_refresh, refreshing) = match app.fork.suggestions.ready(id) {
        Some(r) => (r.open().collect::<Vec<_>>(), r.can_refresh(), r.refreshing()),
        None if app.fork.suggestions.loading(id, now) => {
            ui.add_space(26.0);
            ui.label(RichText::new(tr!("fork-suggestions-title")).font(theme::bold(20.0)).color(theme::text()));
            ui.add_space(8.0);
            ui.label(RichText::new(tr!("fork-suggestions-loading")).font(theme::regular(14.0)).color(theme::text_dim()));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            return;
        }
        None => return,
    };
    // Nothing offered (YouTube had none for it): no section at all.
    if songs.is_empty() && !can_refresh && !refreshing {
        return;
    }
    ui.add_space(30.0);
    let mut refresh = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("fork-suggestions-title")).font(theme::bold(20.0)).color(theme::text()));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if (can_refresh || refreshing) && widgets::pill(ui, tr!("fork-suggestions-refresh"), None, false).clicked() && can_refresh {
                refresh = true;
            }
        });
    });
    ui.add_space(6.0);
    let mut add = None;
    let mut play = None;
    let height = widgets::row_height(ui);
    for (i, t) in songs.iter().enumerate() {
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
    if refreshing {
        widgets::skeleton_rows(ui, now, 2);
    }
    if let Some(i) = play {
        app.actions.push(Action::Play(songs.iter().map(|t| (*t).clone()).collect(), i));
    }
    if let Some(i) = add {
        let t = songs[i].clone();
        app.fork.suggestions.added(id, &t.id);
        app.add_to_playlist(id.to_owned(), std::slice::from_ref(&t), Duplicates::Skip, false);
    }
    if refresh && let Some(req) = app.fork.suggestions.refresh(id) {
        app.backend.request(req);
    }
}
