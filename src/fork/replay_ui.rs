//! The Replay page: a Wrapped-style summary of the listening log. The numbers are summed
//! on a thread whenever the page opens, goes stale or the period changes; everything the
//! page shows (texts, covers' shapes, the track a click plays) is built there once, so a
//! frame only draws.
//!
//! Layout is fixed up front: the hero, the artist cells and the song rows have their size
//! whether or not their picture is there yet, so nothing moves while artwork arrives.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, Rect, Sense, Ui, pos2, vec2};

use super::listen_log::{self, Period, Stats};
use crate::model::{Link, Thumb, Track};
use crate::theme::{self, icon};
use crate::ui::fork_kit::{icon_at, paint_cover, paint_remote};
use crate::ui::{Action, Page};

/// A gap this long between frames means the page was closed and opened again.
const REOPEN: Duration = Duration::from_secs(2);
/// Song rows shown.
const ROWS: usize = 20;
/// Artists after the first, shown as pictures (at most two rows of four).
const CARDS: usize = 8;
/// The page's widest column.
const WIDTH: f32 = 860.0;
/// Artist picture lookups made in one run of the app: each is a search on YouTube Music.
const MAX_ASKS: usize = 48;
const HERO_H: f32 = 252.0;
const ROW_H: f32 = 64.0;
const CELL_H: f32 = 218.0;

/// A picture found for an artist, at the two sizes the page draws it.
struct Pic {
    small: String,
    big: String,
}

struct ArtistCard {
    /// What the picture is looked up by: the channel id, else the lowercased name.
    key: String,
    name: String,
    id: Option<String>,
    initial: String,
    /// "128 plays \u{b7} 12 h 3 min".
    sub: String,
    pic: Option<Pic>,
}

struct SongRow {
    title: String,
    sub: String,
    right: String,
    thumbs: Vec<Thumb>,
    track: Track,
}

/// Everything the page draws for one period.
pub struct View {
    period: Period,
    empty: bool,
    /// The listening time as (number, unit) pieces: `[("126", "h"), ("40", "min")]`.
    total: Vec<(String, &'static str)>,
    /// The three small figures beside it, as (number, label).
    chips: [(String, &'static str); 3],
    /// The top artist's share of the listening, when it's worth a line.
    share: Option<String>,
    artists: Vec<ArtistCard>,
    songs: Vec<SongRow>,
}

/// What a lookup of an artist's picture found.
pub enum Look {
    Have(String),
    /// Asked for already, not answered (or nothing found).
    Wait,
    /// Never asked for.
    Ask,
}

impl View {
    fn build(period: Period, s: &Stats) -> Self {
        let artists: Vec<ArtistCard> = s
            .artists
            .iter()
            .take(1 + CARDS)
            .map(|a| ArtistCard {
                key: a.id.clone().unwrap_or_else(|| format!("name:{}", a.name.to_lowercase())),
                name: a.name.clone(),
                id: a.id.clone(),
                initial: a.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default(),
                sub: stat_text(a.plays, a.secs),
                pic: None,
            })
            .collect();
        let songs = s
            .songs
            .iter()
            .take(ROWS)
            .map(|x| SongRow {
                title: x.title.clone(),
                sub: x.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
                right: stat_text(x.plays, x.secs),
                thumbs: x.thumbs.clone(),
                track: Track {
                    id: x.id.clone(),
                    title: x.title.clone(),
                    artists: x.artists.iter().map(|a| Link { name: a.name.clone(), id: a.id.clone() }).collect(),
                    album: x.album.as_ref().map(|n| Link { name: n.clone(), id: None }),
                    thumbs: x.thumbs.clone(),
                    ..Track::default()
                },
            })
            .collect();
        let share = s.artists.first().filter(|_| s.total_secs > 0).and_then(|a| {
            let percent = (a.secs * 100 / s.total_secs).min(100);
            (percent >= 1).then(|| crate::tr!("replay-share", percent = percent))
        });
        Self {
            period,
            empty: s.plays == 0 && s.total_secs == 0,
            total: duration_parts(s.total_secs),
            chips: [
                (s.plays.to_string(), crate::tr!("replay-plays")),
                (s.songs.len().to_string(), crate::tr!("replay-songs")),
                (s.artists.len().to_string(), crate::tr!("replay-artists")),
            ],
            share,
            artists,
            songs,
        }
    }
}

type Slot = Arc<Mutex<Option<View>>>;

#[derive(Default)]
pub struct ReplayState {
    period: Period,
    view: Option<View>,
    /// When the page last drew; `None` asks for a fresh read.
    seen: Option<Instant>,
    slot: Slot,
    loading: bool,
    paused: Option<bool>,
    confirm_clear: bool,
    /// Picture lookups handed out so far.
    asked: usize,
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
            *slot.lock().unwrap() = Some(View::build(period, &stats));
            ctx.request_repaint();
        });
        if spawned.is_err() {
            self.loading = false;
        }
    }

    fn poll(&mut self) {
        if let Some(mut v) = self.slot.lock().unwrap().take() {
            // The pictures already found stay on the same artists: no blank frame.
            if let Some(old) = self.view.take() {
                for a in v.artists.iter_mut() {
                    a.pic = old.artists.iter().find(|o| o.key == a.key).and_then(|o| o.pic.as_ref().map(|p| Pic { small: p.small.clone(), big: p.big.clone() }));
                }
            }
            self.view = Some(v);
            self.loading = false;
        }
    }

    /// Finds pictures for the artists shown: `look` says what is known of each key. The
    /// ones never asked for come back as (key, name), to be fetched off the UI thread, up
    /// to [`MAX_ASKS`] in all.
    pub fn pictures(&mut self, mut look: impl FnMut(&str) -> Look) -> Vec<(String, String)> {
        let mut asks = Vec::new();
        let Some(view) = &mut self.view else { return asks };
        for a in view.artists.iter_mut().filter(|a| a.pic.is_none()) {
            match look(&a.key) {
                Look::Have(url) => a.pic = Some(Pic { small: crate::model::sized(&url, 240), big: crate::model::sized(&url, 544) }),
                Look::Ask if self.asked < MAX_ASKS => {
                    self.asked += 1;
                    asks.push((a.key.clone(), a.name.clone()));
                }
                _ => {}
            }
        }
        asks
    }

    #[cfg(test)]
    pub fn preview(period: Period, view: View) -> Self {
        Self { period, view: Some(view), seen: Some(Instant::now()), ..Self::default() }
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

/// [`duration_text`] in pieces, for drawing the numbers big and the units small.
fn duration_parts(secs: u64) -> Vec<(String, &'static str)> {
    let (m, h, d) = (secs / 60, secs / 3600, secs / 86_400);
    let (d_u, h_u, m_u) = (crate::tr!("replay-unit-d"), crate::tr!("replay-unit-h"), crate::tr!("replay-unit-min"));
    if d > 0 {
        vec![(d.to_string(), d_u), ((h % 24).to_string(), h_u)]
    } else if h > 0 {
        vec![(h.to_string(), h_u), ((m % 60).to_string(), m_u)]
    } else {
        vec![(m.to_string(), m_u)]
    }
}

fn stat_text(plays: u32, secs: u64) -> String {
    format!("{} \u{b7} {}", crate::tr!("replay-plays-count", count = plays), duration_text(secs))
}

pub fn page(st: &mut ReplayState, data_dir: &std::path::Path, actions: &mut Vec<Action>, ui: &mut Ui, accent: Color32) {
    st.poll();
    let ctx = ui.ctx().clone();
    let current = st.view.as_ref().is_some_and(|v| v.period == st.period);
    // The log is read (on a thread) when the page opens and when the period changes: never per frame.
    let opened = st.seen.is_none_or(|t| t.elapsed() > REOPEN);
    st.seen = Some(Instant::now());
    if !st.loading && (!current || opened) {
        st.reload(&ctx, data_dir);
    }
    if st.view.is_none() {
        ctx.request_repaint_after(Duration::from_millis(50));
    }
    let avail = ui.available_width();
    let w = avail.min(WIDTH);
    ui.horizontal(|ui| {
        ui.add_space(((avail - w) / 2.0).max(0.0));
        ui.vertical(|ui| {
            ui.set_width(w);
            crate::ui::fork_kit::page_title(ui, crate::tr!("replay-title"));
            let time = ui.input(|i| i.time);
            // What was drawn last stays up while another period loads.
            match &st.view {
                Some(v) => total(ui, w, Some(v), accent, time),
                None => total(ui, w, None, accent, time),
            }
            periods(st, ui);
            ui.add_space(22.0);
            match &st.view {
                None => skeleton(ui, w, time),
                Some(v) if v.empty => empty(ui, w, accent),
                Some(v) => {
                    hero(ui, w, v, accent, actions);
                    if v.artists.len() > 1 {
                        crate::ui::fork_kit::section_label(ui, crate::tr!("replay-top-artists"), None);
                        artist_grid(ui, w, v, accent, actions);
                    }
                    crate::ui::fork_kit::section_label(ui, crate::tr!("replay-top-songs"), None);
                    for (i, song) in v.songs.iter().enumerate() {
                        song_row(ui, i, song, accent, actions);
                    }
                }
            }
            settings(st, data_dir, ui);
        });
    });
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

fn pulse(time: f64) -> f32 {
    0.05 + 0.035 * (time * 2.6).sin() as f32
}

/// The headline: the listening time, big, with the three counts beside it.
fn total(ui: &mut Ui, w: f32, v: Option<&View>, accent: Color32, time: f64) {
    let narrow = w < 640.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, if narrow { 124.0 } else { 150.0 }), Sense::hover());
    let p = ui.painter();
    p.text(pos2(rect.left() + 2.0, rect.top() + 18.0), Align2::LEFT_CENTER, crate::tr!("replay-listened-for"), theme::semibold(16.0), theme::text_dim());
    let size = if narrow { 66.0 } else { 92.0 };
    let base_y = rect.top() + 36.0;
    match v {
        Some(v) => {
            let ink = if v.empty { theme::text_faint() } else { theme::text() };
            let mut x = rect.left() + 2.0;
            for (n, unit) in &v.total {
                let num = p.layout_no_wrap(n.clone(), theme::bold(size), ink);
                let nw = num.size().x;
                p.galley(pos2(x, base_y), num, ink);
                x += nw + 6.0;
                let u = p.layout_no_wrap((*unit).to_owned(), theme::semibold(size * 0.34), accent);
                let (uw, uh) = (u.size().x, u.size().y);
                p.galley(pos2(x, base_y + size * 1.17 - uh - size * 0.2), u, accent);
                x += uw + size * 0.26;
            }
            if !narrow {
                let mut x = rect.right() - 4.0;
                for (n, label) in v.chips.iter().rev() {
                    let nw = p.layout_no_wrap(n.clone(), theme::bold(30.0), theme::text()).size().x;
                    let lw = p.layout_no_wrap((*label).to_owned(), theme::regular(13.0), theme::text_dim()).size().x;
                    let cw = nw.max(lw);
                    p.text(pos2(x, rect.top() + 66.0), Align2::RIGHT_CENTER, n, theme::bold(30.0), theme::text());
                    p.text(pos2(x, rect.top() + 92.0), Align2::RIGHT_CENTER, label, theme::regular(13.0), theme::text_dim());
                    x -= cw + 30.0;
                }
            }
        }
        None => {
            let bar = Rect::from_min_size(pos2(rect.left() + 2.0, base_y + 8.0), vec2(if narrow { 220.0 } else { 330.0 }, size * 0.86));
            p.rect_filled(bar, theme::corner(16.0), theme::glass(pulse(time)));
        }
    }
}

/// The hero's picture: a circle with the artist's initial under it until it arrives.
fn circle_pic(ui: &Ui, center: egui::Pos2, d: f32, a: &ArtistCard, url: Option<&str>) {
    let rect = Rect::from_center_size(center, vec2(d, d));
    ui.painter().circle_filled(center, d / 2.0, theme::glass_panel(0.09));
    ui.painter().text(center, Align2::CENTER_CENTER, &a.initial, theme::bold(d * 0.4), theme::text_faint());
    if let Some(url) = url {
        paint_remote(ui, url, rect, d / 2.0, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
}

/// Your #1 artist, big, with their picture enlarged.
fn hero(ui: &mut Ui, w: f32, v: &View, accent: Color32, actions: &mut Vec<Action>) {
    let Some(a) = v.artists.first() else { return };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HERO_H), if a.id.is_some() { Sense::click() } else { Sense::hover() });
    let r = theme::corner(22.0);
    let p = ui.painter();
    p.rect_filled(rect, r, theme::glass(0.06));
    p.rect_filled(rect, r, theme::with_alpha(accent, if resp.hovered() { 0.24 } else { 0.18 }));
    let d = 188.0;
    let c = pos2(rect.left() + 34.0 + d / 2.0, rect.center().y);
    p.circle_filled(c, d / 2.0 + 30.0, theme::with_alpha(accent, 0.10));
    p.circle_filled(c, d / 2.0 + 14.0, theme::with_alpha(accent, 0.16));
    circle_pic(ui, c, d, a, a.pic.as_ref().map(|p| p.big.as_str()));
    ui.painter().circle_stroke(c, d / 2.0 + 1.5, egui::Stroke::new(3.0, accent));
    let x = rect.left() + 34.0 + d + 38.0;
    let room = rect.right() - 28.0 - x;
    let p = ui.painter();
    p.text(pos2(x, rect.top() + 62.0), Align2::LEFT_CENTER, crate::tr!("replay-top-artist").to_uppercase(), theme::bold(13.0), accent);
    // The longest name fits the card by shrinking before it clips.
    let mut size = 58.0;
    let galley = loop {
        let g = p.layout_no_wrap(a.name.clone(), theme::bold(size), theme::text());
        if g.size().x <= room || size <= 30.0 {
            break g;
        }
        size -= 6.0;
    };
    let name_h = galley.size().y;
    let clip = p.with_clip_rect(Rect::from_min_max(pos2(x, rect.top()), pos2(rect.right() - 20.0, rect.bottom())));
    clip.galley(pos2(x, rect.top() + 80.0), galley, theme::text());
    let mut y = rect.top() + 80.0 + name_h + 12.0;
    clip.text(pos2(x, y), Align2::LEFT_TOP, &a.sub, theme::semibold(16.0), theme::text());
    if let Some(share) = &v.share {
        y += 26.0;
        clip.text(pos2(x, y), Align2::LEFT_TOP, share, theme::regular(14.5), theme::text_dim());
    }
    if resp.clicked()
        && let Some(id) = &a.id
    {
        actions.push(Action::Go(Page::Artist(id.clone())));
    }
    if a.id.is_some() {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

/// The next artists, in round pictures, four to a row.
fn artist_grid(ui: &mut Ui, w: f32, v: &View, accent: Color32, actions: &mut Vec<Action>) {
    let cols = if w >= 640.0 { 4 } else { 3 };
    let gap = 12.0;
    let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
    let d = (cw * 0.72).min(138.0);
    let cards = &v.artists[1..];
    for (r, row) in cards.chunks(cols).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            for (j, a) in row.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(cw, CELL_H), if a.id.is_some() { Sense::click() } else { Sense::hover() });
                artist_cell(ui, rect, &resp, a, (2 + r * cols + j, d), accent);
                if resp.clicked()
                    && let Some(id) = &a.id
                {
                    actions.push(Action::Go(Page::Artist(id.clone())));
                }
                if a.id.is_some() {
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
            }
        });
    }
}

/// One artist: the picture with its rank on it, the name and the plays under it.
fn artist_cell(ui: &Ui, rect: Rect, resp: &egui::Response, a: &ArtistCard, (rank, d): (usize, f32), accent: Color32) {
    if resp.hovered() {
        ui.painter().rect_filled(rect, theme::corner(16.0), theme::glass(0.07));
    }
    let c = pos2(rect.center().x, rect.top() + 16.0 + d / 2.0);
    circle_pic(ui, c, d, a, a.pic.as_ref().map(|p| p.small.as_str()));
    let badge = c + vec2(d, d) * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    ui.painter().circle_filled(badge, 13.0, theme::bg());
    ui.painter().circle_filled(badge, 11.0, theme::with_alpha(accent, 0.9));
    ui.painter().text(badge, Align2::CENTER_CENTER, rank, theme::bold(12.5), theme::on_fill(accent));
    let clip = ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 0.0)));
    clip.text(pos2(rect.center().x, rect.top() + d + 34.0), Align2::CENTER_CENTER, &a.name, theme::semibold(15.0), theme::text());
    clip.text(pos2(rect.center().x, rect.top() + d + 54.0), Align2::CENTER_CENTER, &a.sub, theme::regular(12.5), theme::text_dim());
}

fn song_row(ui: &mut Ui, i: usize, s: &SongRow, accent: Color32, actions: &mut Vec<Action>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, theme::corner(12.0), theme::glass(0.08));
    }
    let art = Rect::from_min_size(pos2(rect.left() + 52.0, rect.center().y - 24.0), vec2(48.0, 48.0));
    paint_cover(ui, art, &s.thumbs, theme::thumb_radius().max(6.0), 1.0);
    let p = ui.painter();
    let rank = (i + 1).to_string();
    if i == 0 {
        p.text(pos2(rect.left() + 26.0, rect.center().y), Align2::CENTER_CENTER, rank, theme::bold(20.0), accent);
    } else {
        p.text(pos2(rect.left() + 26.0, rect.center().y), Align2::CENTER_CENTER, rank, theme::semibold(15.0), theme::text_dim());
    }
    let right_w = p.layout_no_wrap(s.right.clone(), theme::regular(13.0), theme::text_dim()).size().x;
    p.text(pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, &s.right, theme::regular(13.0), theme::text_dim());
    let x = art.right() + 16.0;
    let clip = p.with_clip_rect(Rect::from_min_max(rect.min, pos2((rect.right() - right_w - 28.0).max(x), rect.bottom())));
    if s.sub.is_empty() {
        clip.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, &s.title, theme::semibold(15.5), theme::text());
    } else {
        clip.text(pos2(x, rect.center().y - 10.0), Align2::LEFT_CENTER, &s.title, theme::semibold(15.5), theme::text());
        clip.text(pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, &s.sub, theme::regular(12.5), theme::text_dim());
    }
    if resp.clicked() {
        actions.push(Action::Play(vec![s.track.clone()], 0));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
}

/// What the page looks like before the numbers are in: the same blocks, empty.
fn skeleton(ui: &mut Ui, w: f32, time: f64) {
    let a = pulse(time);
    let (rect, _) = ui.allocate_exact_size(vec2(w, HERO_H), Sense::hover());
    let r = theme::corner(22.0);
    ui.painter().rect_filled(rect, r, theme::glass(a));
    let d = 188.0;
    ui.painter().circle_filled(pos2(rect.left() + 34.0 + d / 2.0, rect.center().y), d / 2.0, theme::glass(a + 0.03));
    let x = rect.left() + 34.0 + d + 38.0;
    for (dy, bw, bh) in [(62.0_f32, 120.0_f32, 12.0_f32), (96.0, 300.0, 44.0), (160.0, 190.0, 14.0)] {
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, rect.top() + dy), vec2(bw.min(w - d - 100.0), bh)), 8.0, theme::glass(a + 0.02));
    }
    crate::ui::fork_kit::section_label(ui, crate::tr!("replay-top-artists"), None);
    let cols = if w >= 640.0 { 4 } else { 3 };
    let gap = 12.0;
    let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
    let d = (cw * 0.72).min(138.0);
    for _ in 0..2 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            for _ in 0..cols {
                let (cell, _) = ui.allocate_exact_size(vec2(cw, CELL_H), Sense::hover());
                let c = pos2(cell.center().x, cell.top() + 16.0 + d / 2.0);
                ui.painter().circle_filled(c, d / 2.0, theme::glass(a));
                ui.painter().rect_filled(Rect::from_center_size(pos2(c.x, cell.top() + d + 34.0), vec2(d * 0.8, 12.0)), 6.0, theme::glass(a));
                ui.painter().rect_filled(Rect::from_center_size(pos2(c.x, cell.top() + d + 54.0), vec2(d * 0.55, 10.0)), 5.0, theme::glass(a));
            }
        });
    }
    crate::ui::fork_kit::section_label(ui, crate::tr!("replay-top-songs"), None);
    for _ in 0..6 {
        let (row, _) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::hover());
        ui.painter().rect_filled(Rect::from_min_size(pos2(row.left() + 52.0, row.center().y - 24.0), vec2(48.0, 48.0)), 8.0, theme::glass(a));
        ui.painter().rect_filled(Rect::from_min_size(pos2(row.left() + 116.0, row.center().y - 14.0), vec2(w * 0.4, 12.0)), 6.0, theme::glass(a));
        ui.painter().rect_filled(Rect::from_min_size(pos2(row.left() + 116.0, row.center().y + 6.0), vec2(w * 0.22, 10.0)), 5.0, theme::glass(a));
    }
}

/// Nothing logged in this period: the hero's place, with a short note.
fn empty(ui: &mut Ui, w: f32, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, HERO_H), Sense::hover());
    ui.painter().rect_filled(rect, theme::corner(22.0), theme::glass(0.06));
    ui.painter().rect_filled(rect, theme::corner(22.0), theme::with_alpha(accent, 0.07));
    let c = pos2(rect.center().x, rect.center().y - 46.0);
    ui.painter().circle_filled(c, 34.0, theme::with_alpha(accent, 0.18));
    icon_at(ui, c, icon::HISTORY, 32.0, accent);
    ui.painter().text(pos2(rect.center().x, rect.center().y + 14.0), Align2::CENTER_CENTER, crate::tr!("replay-empty-title"), theme::bold(24.0), theme::text());
    ui.painter().text(pos2(rect.center().x, rect.center().y + 46.0), Align2::CENTER_CENTER, crate::tr!("replay-empty"), theme::regular(14.5), theme::text_dim());
}

fn settings(st: &mut ReplayState, data_dir: &std::path::Path, ui: &mut Ui) {
    ui.add_space(30.0);
    crate::ui::fork_kit::settings_card(ui, |ui| {
        crate::ui::fork_kit::setting_row(ui, crate::tr!("replay-clear"), Some(crate::tr!("replay-clear-desc")), |ui| {
            if st.confirm_clear {
                if crate::ui::fork_kit::pill(ui, crate::tr!("replay-clear-confirm"), None, true).clicked() {
                    listen_log::clear(data_dir);
                    st.confirm_clear = false;
                    st.seen = None;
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

    #[test]
    fn duration_pieces() {
        assert_eq!(duration_parts(42 * 60), [("42".to_owned(), "min")]);
        assert_eq!(duration_parts(3 * 3600 + 20 * 60), [("3".to_owned(), "h"), ("20".to_owned(), "min")]);
        assert_eq!(duration_parts(2 * 86_400 + 5 * 3600), [("2".to_owned(), "d"), ("5".to_owned(), "h")]);
    }

    fn view() -> View {
        let rec = |id: &str, artist: &str, secs| listen_log::Record {
            ts: 5,
            id: id.into(),
            title: id.into(),
            artists: vec![listen_log::Artist { name: artist.into(), id: (artist != "B").then(|| format!("UC{artist}")) }],
            album: None,
            secs,
            dur: 200,
            thumb: None,
        };
        let recs = vec![rec("s1", "A", 200), rec("s2", "B", 100), rec("s3", "C", 60)];
        View::build(Period::All, &listen_log::aggregate(&recs, 0))
    }

    #[test]
    fn pictures_are_asked_for_once_and_kept_across_reloads() {
        let mut st = ReplayState::preview(Period::All, view());
        // Everything unknown: all three are asked for.
        let asks = st.pictures(|_| Look::Ask);
        assert_eq!(asks.len(), 3);
        assert!(asks.iter().any(|(k, n)| k == "name:b" && n == "B"), "an artist without an id is looked up by name");
        // Asked, no answer yet: nothing new is asked, and nothing is shown.
        assert!(st.pictures(|_| Look::Wait).is_empty());
        // One answer arrives.
        assert!(st.pictures(|k| if k == "UCA" { Look::Have("https://x.test/a".into()) } else { Look::Wait }).is_empty());
        assert!(st.view.as_ref().unwrap().artists[0].pic.is_some());
        // A reload of the same artists keeps the picture without another lookup.
        *st.slot.lock().unwrap() = Some(view());
        st.poll();
        assert!(st.view.as_ref().unwrap().artists[0].pic.is_some());
    }

    #[test]
    fn lookups_are_capped() {
        let mut st = ReplayState::preview(Period::All, view());
        st.asked = MAX_ASKS;
        assert!(st.pictures(|_| Look::Ask).is_empty());
    }

    #[test]
    fn empty_view_is_flagged() {
        assert!(View::build(Period::Week, &Stats::default()).empty);
        assert!(!view().empty);
    }

    /// A gradient square, as PNG bytes: stands in for a downloaded picture.
    fn art(hue: f32) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(240, 240, |x, y| {
            let t = (x + y) as f32 / 480.0;
            let c = egui::ecolor::Hsva::new((hue + 0.12 * t) % 1.0, 0.55, 0.95 - 0.5 * t, 1.0).to_srgb();
            image::Rgba([c[0], c[1], c[2], 255])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// Writes target/replay-preview-*.png (drawn on the CPU, no window):
    /// `cargo test --lib preview -- --ignored`.
    #[test]
    #[ignore = "writes the preview pictures"]
    fn preview() {
        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        theme::install_fonts(&ctx, "inter", &[]);
        egui_extras::install_image_loaders(&ctx);
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target");
        let out = if out.join("debug").is_dir() { out } else { std::path::PathBuf::from("/home/carlos/src/ytm-rs/target") };
        let pic = |i: usize| {
            let uri = format!("bytes://replay-pic-{i}.png");
            ctx.include_bytes(uri.clone(), art(i as f32 * 0.113));
            uri
        };
        let names = ["Kendrick Lamar", "J. Cole", "Joey Bad$$", "Mac Miller", "Logic", "Nas", "Bas", "Common", "Isaiah Rashad"];
        let titles = ["Money Trees", "No Role Modelz", "Devastated", "Self Care", "Under Pressure", "N.Y. State of Mind", "Tribe", "The Light", "Heaven's EP"];
        let artists: Vec<ArtistCard> = names
            .iter()
            .enumerate()
            .map(|(i, n)| ArtistCard {
                key: format!("UC{i}"),
                name: (*n).into(),
                id: (i != 3).then(|| format!("UC{i}")),
                initial: n.chars().next().unwrap().to_string(),
                sub: stat_text(240 - 24 * i as u32, 3600 * (30 - 3 * i as u64) + 600),
                // The fifth has none yet: its initial shows.
                pic: (i != 4).then(|| Pic { small: pic(i), big: pic(i) }),
            })
            .collect();
        let songs = (0..9)
            .map(|i| {
                let thumbs = vec![Thumb { url: pic(i + 20), width: 240, height: 240 }];
                SongRow {
                    title: titles[i].into(),
                    sub: names[i].into(),
                    right: stat_text(40 - 3 * i as u32, 900 * (40 - 3 * i as u64)),
                    track: Track { id: format!("s{i}"), thumbs: thumbs.clone(), ..Track::default() },
                    thumbs,
                }
            })
            .collect();
        let full = View {
            period: Period::Year,
            empty: false,
            total: duration_parts(126 * 3600 + 40 * 60),
            chips: [("1,284".into(), "Plays"), ("412".into(), "Songs"), ("96".into(), "Artists")],
            share: Some("23% of your listening".into()),
            artists,
            songs,
        };
        let empty = View { period: Period::Week, empty: true, total: duration_parts(0), chips: [("0".into(), "Plays"), ("0".into(), "Songs"), ("0".into(), "Artists")], share: None, artists: Vec::new(), songs: Vec::new() };
        let tmp = std::env::temp_dir().join("ytm-replay-preview");
        std::fs::create_dir_all(&tmp).unwrap();
        let accent = Color32::from_rgb(0xff, 0x4e, 0x45);
        for (name, view, period, h) in [("loading", None, Period::All, 1300.0), ("full", Some(full), Period::Year, 1780.0), ("empty", Some(empty), Period::Week, 760.0)] {
            let no_view = view.is_none();
            let mut st = ReplayState { period, view, seen: Some(Instant::now()), loading: no_view, ..ReplayState::default() };
            let mut actions = Vec::new();
            crate::fork::raster::snapshot(&ctx, vec2(1000.0, h), 14, theme::bg(), &out.join(format!("replay-preview-{name}.png")), |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    ui.vertical(|ui| {
                        ui.set_width(940.0);
                        ui.add_space(20.0);
                        page(&mut st, &tmp, &mut actions, ui, accent);
                    });
                });
            });
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
