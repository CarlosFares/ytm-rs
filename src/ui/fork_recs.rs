//! Fork: Home's recommendation shelves from ListenBrainz and Last.fm (state, fetching and
//! caching in `crate::fork::recs`). Drawn under the feed's own shelves like them (songs in
//! columns, a click plays, the shelf's menu hides it, and Settings › Home brings it back).

use egui::Ui;

use super::pages::{Rows, song_grid};
use super::{App};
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

pub(super) fn section(app: &mut App, ui: &mut Ui, rows: &Rows, now: f64) {
    if let Some(req) = app.fork.recs.want(now) {
        app.backend.request(req);
    }
    let Some(recs) = &app.fork.recs.recs else { return };
    let mut hide = None;
    for shelf in recs.shelves.iter().filter(|s| KINDS.contains(&s.kind.as_str())) {
        let label = title(&shelf.kind);
        if app.hidden_home.iter().any(|h| h == label) {
            continue;
        }
        let mut hidden = false;
        // Four rows of songs a column, like Home's other song shelves.
        song_grid(ui, rows, &app.liked, &mut app.actions, &format!("fork-recs-{}", shelf.kind), label, None, &shelf.tracks, 4, false, Some(&mut hidden));
        if hidden {
            hide = Some(label);
        }
    }
    if let Some(l) = hide {
        app.hidden_home.push(l.to_owned());
    }
}

