//! Fork: Home's recommendation shelves from ListenBrainz and Last.fm (state, fetching and
//! caching in `crate::fork::recs`). Drawn under the feed's own shelves like them (songs in
//! columns, a click plays, the shelf's menu hides it, and Settings › Home brings it back).

use egui::{Sense, Ui, vec2};

use super::pages::{Rows, song_grid};
use super::{App, widgets};
use crate::theme;
use crate::fork::recs::KINDS;

/// The shelf's title, which is also what hiding it is remembered by.
fn title(kind: &str) -> &'static str {
    match kind {
        "lb-weekly-jams" => tr!("fork-recs-lb-weekly-jams"),
        "lb-weekly-exploration" => tr!("fork-recs-lb-weekly-exploration"),
        "lb-daily-jams" => tr!("fork-recs-lb-daily-jams"),
        "lb-cf" => tr!("fork-recs-lb-cf"),
        "lf-tracks" => tr!("fork-recs-lf-tracks"),
        _ => tr!("fork-recs-lf-artists"),
    }
}

/// Rows a shelf's grid holds, as Home's other song shelves.
const ROWS: usize = 4;

pub(super) fn section(app: &mut App, ui: &mut Ui, rows: &Rows, now: f64) {
    if !app.fork.settings.recs {
        return;
    }
    let (lb, lf) = (app.listenbrainz_user.as_deref(), app.lastfm_user.as_deref());
    if let Some(req) = app.fork.recs.want(now, lb, lf) {
        app.backend.request(req);
    }
    let Some(recs) = &app.fork.recs.recs else {
        // The space a shelf will take, so what it brings in doesn't push what follows.
        if app.fork.recs.loading() {
            ui.add_space(26.0);
            let (title, _) = ui.allocate_exact_size(vec2(220.0, 26.0), Sense::hover());
            ui.painter().rect_filled(title, 6.0, theme::glass_panel(0.06));
            widgets::shimmer_band(ui, title, 6.0, now);
            ui.add_space(14.0);
            widgets::skeleton_rows(ui, now, ROWS);
        }
        return;
    };
    let mut hide = None;
    for shelf in recs.shelves.iter().filter(|s| KINDS.contains(&s.kind.as_str())) {
        let label = title(&shelf.kind);
        if app.hidden_home.iter().any(|h| h == label) {
            continue;
        }
        let mut hidden = false;
        song_grid(ui, rows, &app.liked, &mut app.actions, &format!("fork-recs-{}", shelf.kind), label, None, &shelf.tracks, ROWS, true, false, Some(&mut hidden));
        if hidden {
            hide = Some(label);
        }
    }
    if let Some(l) = hide {
        app.hidden_home.push(l.to_owned());
    }
}
