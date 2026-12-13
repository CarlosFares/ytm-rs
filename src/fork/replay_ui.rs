//! The Replay page: listening stats from the local log, summed up on a thread whenever
//! the page opens, goes stale or the period changes.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, RichText, Sense, Ui, pos2, vec2};

use super::listen_log::{self, ArtistStat, Period, SongStat, Stats};
use crate::model::{Link, Track};
use crate::theme;
use crate::ui::{Action, Page};

/// The page's numbers are re-read after this long, while it's open.
const STALE: Duration = Duration::from_secs(30);
/// Rows shown per list.
const ROWS: usize = 25;

type Slot = Arc<Mutex<Option<(Period, Stats)>>>;

#[derive(Default)]
pub struct ReplayState {
    period: Period,
    stats: Option<(Period, Arc<Stats>)>,
    loaded: Option<Instant>,
    slot: Slot,
    loading: bool,
    paused: Option<bool>,
    confirm_clear: bool,
}

impl ReplayState {
    /// Whether logging is switched off (read from disk once).
    pub fn paused(&mut self, data_dir: &std::path::Path) -> bool {
        *self.paused.get_or_insert_with(|| listen_log::is_paused(data_dir))
    }

    fn reload(&mut self, ctx: &egui::Context, data_dir: &std::path::Path) {
        if self.loading {
            return;
        }
        self.loading = true;
        let (dir, slot, period, ctx) = (data_dir.to_owned(), self.slot.clone(), self.period, ctx.clone());
        let spawned = std::thread::Builder::new().name("replay-load".into()).spawn(move || {
            let stats = listen_log::aggregate(&listen_log::load(&dir), period.since(crate::unix_secs()));
            *slot.lock().unwrap() = Some((period, stats));
            ctx.request_repaint();
        });
        if spawned.is_err() {
            self.loading = false;
        }
    }

    fn poll(&mut self) {
        if let Some((p, s)) = self.slot.lock().unwrap().take() {
            self.stats = Some((p, Arc::new(s)));
            self.loaded = Some(Instant::now());
            self.loading = false;
        }
    }
}

fn period_label(p: Period) -> &'static str {
    match p {
        Period::Week => crate::tr!("replay-period-week"),
        Period::Month => crate::tr!("replay-period-month"),
        Period::Year => crate::tr!("replay-period-year"),
        Period::All => crate::tr!("replay-period-all"),
    }
}

/// "42 min", "3 h 20 min", "2 d 5 h".
pub fn duration_text(secs: u64) -> String {
    let (m, h, d) = (secs / 60, secs / 3600, secs / 86_400);
    if d > 0 {
        crate::tr!("replay-days-hours", days = d, hours = h % 24)
    } else if h > 0 {
        crate::tr!("replay-hours-minutes", hours = h, minutes = m % 60)
    } else {
        crate::tr!("replay-minutes", minutes = m)
    }
}

pub fn page(st: &mut ReplayState, data_dir: &std::path::Path, actions: &mut Vec<Action>, ui: &mut Ui) {
    st.poll();
    let ctx = ui.ctx().clone();
    let current = st.stats.as_ref().is_some_and(|(p, _)| *p == st.period);
    let fresh = st.loaded.is_some_and(|t| t.elapsed() < STALE);
    if !st.loading && (!current || !fresh) {
        st.period_reload(&ctx, data_dir);
    }
    if st.loading {
        ctx.request_repaint_after(Duration::from_millis(100));
    } else {
        ctx.request_repaint_after(STALE);
    }
    let avail = ui.available_width();
    let w = avail.min(720.0);
    ui.horizontal(|ui| {
        ui.add_space(((avail - w) / 2.0).max(0.0));
        ui.vertical(|ui| {
            ui.set_width(w);
            crate::ui::fork_kit::page_title(ui, crate::tr!("replay-title"));
            ui.label(RichText::new(crate::tr!("replay-intro")).font(theme::regular(13.5)).color(theme::text_dim()));
            ui.add_space(14.0);
            periods(st, ui);
            ui.add_space(8.0);
            let shown = st.stats.as_ref().filter(|(p, _)| *p == st.period).map(|(_, s)| s.clone());
            match shown {
                None => {
                    ui.add_space(20.0);
                    ui.label(RichText::new(crate::tr!("replay-loading")).font(theme::regular(14.0)).color(theme::text_dim()));
                }
                Some(s) if s.plays == 0 && s.total_secs == 0 => {
                    ui.add_space(20.0);
                    ui.label(RichText::new(crate::tr!("replay-empty")).font(theme::regular(14.0)).color(theme::text_dim()));
                }
                Some(s) => {
                    tiles(ui, &s, w);
                    crate::ui::fork_kit::section_label(ui, crate::tr!("replay-top-songs"), None);
                    for (i, song) in s.songs.iter().take(ROWS).enumerate() {
                        song_row(ui, i, song, actions);
                    }
                    crate::ui::fork_kit::section_label(ui, crate::tr!("replay-top-artists"), None);
                    for (i, a) in s.artists.iter().take(ROWS).enumerate() {
                        artist_row(ui, i, a, actions);
                    }
                }
            }
            settings(st, data_dir, ui);
        });
    });
}

impl ReplayState {
    fn period_reload(&mut self, ctx: &egui::Context, data_dir: &std::path::Path) {
        self.reload(ctx, data_dir);
    }
}

fn periods(st: &mut ReplayState, ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        for p in Period::ALL {
            if crate::ui::fork_kit::pill(ui, period_label(p), None, st.period == p).clicked() && st.period != p {
                st.period = p;
            }
        }
    });
}

fn tiles(ui: &mut Ui, s: &Stats, w: f32) {
    ui.add_space(12.0);
    let gap = 10.0;
    let tw = (w - gap * 3.0) / 4.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (label, value) in [
            (crate::tr!("replay-listening-time"), duration_text(s.total_secs)),
            (crate::tr!("replay-plays"), s.plays.to_string()),
            (crate::tr!("replay-songs"), s.songs.len().to_string()),
            (crate::tr!("replay-artists"), s.artists.len().to_string()),
        ] {
            let (rect, _) = ui.allocate_exact_size(vec2(tw, 74.0), Sense::hover());
            ui.painter().rect_filled(rect, theme::corner(14.0), theme::glass(0.07));
            ui.painter().text(pos2(rect.left() + 14.0, rect.top() + 26.0), Align2::LEFT_CENTER, value, theme::bold(22.0), theme::text());
            ui.painter().text(pos2(rect.left() + 14.0, rect.top() + 52.0), Align2::LEFT_CENTER, label, theme::regular(12.5), theme::text_dim());
        }
    });
}

fn row(ui: &mut Ui, i: usize, title: &str, sub: &str, right: &str, clickable: bool) -> egui::Response {
    let sense = if clickable { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), sense);
    if clickable && resp.hovered() {
        ui.painter().rect_filled(rect, theme::corner(10.0), theme::glass(0.08));
    }
    let p = ui.painter();
    p.text(pos2(rect.left() + 20.0, rect.center().y), Align2::CENTER_CENTER, (i + 1).to_string(), theme::semibold(14.0), theme::text_dim());
    let right_w = p.layout_no_wrap(right.to_owned(), theme::regular(13.0), theme::text_dim()).size().x;
    p.text(pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, right, theme::regular(13.0), theme::text_dim());
    let clip = ui.painter().with_clip_rect(egui::Rect::from_min_max(rect.min, pos2(rect.right() - right_w - 24.0, rect.bottom())));
    let (y1, y2) = if sub.is_empty() { (rect.center().y, rect.center().y) } else { (rect.center().y - 9.0, rect.center().y + 10.0) };
    clip.text(pos2(rect.left() + 46.0, y1), Align2::LEFT_CENTER, title, theme::semibold(15.0), theme::text());
    if !sub.is_empty() {
        clip.text(pos2(rect.left() + 46.0, y2), Align2::LEFT_CENTER, sub, theme::regular(12.5), theme::text_dim());
    }
    if clickable { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

fn song_track(s: &SongStat) -> Track {
    Track {
        id: s.id.clone(),
        title: s.title.clone(),
        artists: s.artists.iter().map(|a| Link { name: a.name.clone(), id: a.id.clone() }).collect(),
        album: s.album.as_ref().map(|n| Link { name: n.clone(), id: None }),
        ..Track::default()
    }
}

fn stat_text(plays: u32, secs: u64) -> String {
    format!("{} \u{b7} {}", crate::tr!("replay-plays-count", count = plays), duration_text(secs))
}

fn song_row(ui: &mut Ui, i: usize, s: &SongStat, actions: &mut Vec<Action>) {
    let artists = s.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
    if row(ui, i, &s.title, &artists, &stat_text(s.plays, s.secs), true).clicked() {
        actions.push(Action::Play(vec![song_track(s)], 0));
    }
}

fn artist_row(ui: &mut Ui, i: usize, a: &ArtistStat, actions: &mut Vec<Action>) {
    if row(ui, i, &a.name, "", &stat_text(a.plays, a.secs), a.id.is_some()).clicked()
        && let Some(id) = &a.id
    {
        actions.push(Action::Go(Page::Artist(id.clone())));
    }
}

fn settings(st: &mut ReplayState, data_dir: &std::path::Path, ui: &mut Ui) {
    ui.add_space(30.0);
    crate::ui::fork_kit::settings_card(ui, |ui| {
        let mut on = !st.paused(data_dir);
        crate::ui::fork_kit::setting_row(ui, crate::tr!("replay-pause"), Some(crate::tr!("replay-pause-desc")), |ui| {
            if crate::ui::fork_kit::toggle(ui, &mut on, crate::tr!("replay-pause")).changed() {
                listen_log::set_paused(data_dir, !on);
                st.paused = Some(!on);
            }
        });
        crate::ui::fork_kit::divider(ui);
        crate::ui::fork_kit::setting_row(ui, crate::tr!("replay-clear"), Some(crate::tr!("replay-clear-desc")), |ui| {
            if st.confirm_clear {
                if crate::ui::fork_kit::pill(ui, crate::tr!("replay-clear-confirm"), None, true).clicked() {
                    listen_log::clear(data_dir);
                    st.confirm_clear = false;
                    st.loaded = None;
                }
                if crate::ui::fork_kit::pill(ui, crate::tr!("replay-clear-cancel"), None, false).clicked() {
                    st.confirm_clear = false;
                }
            } else if crate::ui::fork_kit::pill(ui, crate::tr!("replay-clear"), None, false).clicked() {
                st.confirm_clear = true;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration_text(59), "0 min");
        assert_eq!(duration_text(42 * 60), "42 min");
        assert_eq!(duration_text(3 * 3600 + 20 * 60), "3 h 20 min");
        assert_eq!(duration_text(2 * 86_400 + 5 * 3600), "2 d 5 h");
    }
}
