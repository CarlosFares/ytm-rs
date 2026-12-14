//! The Replay page: a Wrapped-style look at the listening log, in five tabs (Overview,
//! Artists, Songs, Albums, Taste). The numbers are summed on a thread whenever the page
//! opens, goes stale or the period changes; everything the page shows (texts, covers'
//! shapes, the track a click plays) is built there once, so a frame only draws.
//!
//! Layout is fixed up front: the hero, the cards, the artist cells and the song rows have
//! their size whether or not their picture is there yet, so nothing moves while artwork
//! arrives. Blocks fade in one after another when a tab is shown (only then does the page
//! ask for frames).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, Rect, Sense, Ui, pos2, vec2};

use super::insights::{self, Archetype, Insights};
use super::listen_log::{self, Period, Stats};
use super::replay_charts::{self as charts, BarsView, ClockView, DonutView, Fact, HeatView, StreakView, enter, pair};
use super::replay_taste::{self as taste, TasteView};
use crate::model::{Link, Thumb, Track};
use crate::theme::{self, icon};
use crate::ui::fork_kit::{icon_at, paint_cover, paint_remote, pill, section_label};
use crate::ui::{Action, Page};

/// A gap this long between frames means the page was closed and opened again.
const REOPEN: Duration = Duration::from_secs(2);
/// Songs, artists and albums kept for the lists.
const SONGS: usize = 25;
const ARTISTS: usize = 16;
const ALBUMS: usize = 16;
/// Fewer plays than this and the page says it is only getting started.
const LIGHT_PLAYS: u32 = 20;
/// The page's widest column.
const WIDTH: f32 = 860.0;
/// Artist picture lookups made in one run of the app: each is a search on YouTube Music.
const MAX_ASKS: usize = 64;
const HERO_H: f32 = 252.0;
const ROW_H: f32 = 64.0;
const CELL_H: f32 = 218.0;
/// Seconds the entrances take in all.
const ENTRANCE: f64 = 1.5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Overview,
    Artists,
    Songs,
    Albums,
    Taste,
}

impl Tab {
    const ALL: [Tab; 5] = [Tab::Overview, Tab::Artists, Tab::Songs, Tab::Albums, Tab::Taste];

    fn label(self) -> &'static str {
        match self {
            Tab::Overview => crate::tr!("replay-tab-overview"),
            Tab::Artists => crate::tr!("replay-tab-artists"),
            Tab::Songs => crate::tr!("replay-tab-songs"),
            Tab::Albums => crate::tr!("replay-tab-albums"),
            Tab::Taste => crate::tr!("replay-tab-taste"),
        }
    }
}

/// A picture found for an artist, at the two sizes the page draws it.
pub struct Pic {
    small: String,
    big: String,
}

pub struct ArtistCard {
    /// What the picture is looked up by: the channel id, else the lowercased name.
    key: String,
    name: String,
    id: Option<String>,
    initial: String,
    /// "128 plays \u{b7} 12 h 3 min".
    sub: String,
    pic: Option<Pic>,
    /// 0 to 1, from the artist's key: the colour their cards take.
    hue: f32,
}

impl ArtistCard {
    pub fn pic_url_big(&self) -> Option<&str> {
        self.pic.as_ref().map(|p| p.big.as_str())
    }
}

struct SongRow {
    title: String,
    sub: String,
    right: String,
    thumbs: Vec<Thumb>,
    track: Track,
}

struct AlbumCard {
    title: String,
    artist: String,
    right: String,
    thumbs: Vec<Thumb>,
    id: Option<String>,
}

/// Everything the page draws for one period.
pub struct View {
    period: Period,
    empty: bool,
    light: bool,
    /// The listening time as (number, unit) pieces: `[("126", "h"), ("40", "min")]`.
    total: Vec<(String, &'static str)>,
    /// "About 2 days nonstop".
    context: String,
    /// "Up 30% on the 30 days before".
    versus: Option<String>,
    /// The three small figures beside it, as (number, label).
    chips: [(String, &'static str); 3],
    /// The top artist's share of the listening, when it's worth a line.
    share: Option<String>,
    artists: Vec<ArtistCard>,
    songs: Vec<SongRow>,
    albums: Vec<AlbumCard>,
    /// "X alone is 6% of your plays".
    songs_note: Option<String>,
    bars: BarsView,
    donut: DonutView,
    clock: ClockView,
    heat: HeatView,
    streaks: StreakView,
    facts: Vec<Fact>,
    taste: TasteView,
    archetype: Archetype,
    /// The closing line.
    summary: String,
}

/// What a lookup of an artist's picture found.
pub enum Look {
    Have(String),
    /// Asked for already, not answered (or nothing found).
    Wait,
    /// Never asked for.
    Ask,
}

fn hue_of(key: &str) -> f32 {
    let mut h: u32 = 2_166_136_261;
    for b in key.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(16_777_619);
    }
    (h % 360) as f32 / 360.0
}

/// The accent, pulled toward the artist's own colour.
fn tinted(accent: Color32, hue: f32) -> Color32 {
    let c = egui::ecolor::Hsva::new(hue, 0.6, 0.9, 1.0).to_srgb();
    theme::lerp_color(accent, Color32::from_rgb(c[0], c[1], c[2]), 0.4)
}

/// "About 2 days nonstop", "about 6 movies back to back".
fn context_line(secs: u64) -> String {
    let hours = secs / 3600;
    if hours >= 48 {
        crate::tr!("replay-ctx-days", days = ((secs as f64 / 86_400.0).round() as u64).max(1))
    } else if hours >= 4 {
        crate::tr!("replay-ctx-movies", count = hours / 2)
    } else {
        crate::tr!("replay-ctx-start").to_owned()
    }
}

/// "Up 30% on the 30 days before": only when it moved by at least 10%.
fn versus_line(period: Period, secs: u64, prev: Option<u64>) -> Option<String> {
    let prev = prev.filter(|p| *p > 0)?;
    let pct = (secs.abs_diff(prev) * 100 / prev).min(999);
    if pct < 10 {
        return None;
    }
    let before = match period {
        Period::Week => crate::tr!("replay-before-week"),
        Period::Month => crate::tr!("replay-before-month"),
        Period::Year => crate::tr!("replay-before-year"),
        Period::All => return None,
    };
    Some(if secs >= prev { crate::tr!("replay-vs-up", percent = pct, before = before) } else { crate::tr!("replay-vs-down", percent = pct, before = before) })
}

impl View {
    fn build(period: Period, s: &Stats, ins: &Insights) -> Self {
        let artists: Vec<ArtistCard> = s
            .artists
            .iter()
            .take(ARTISTS)
            .map(|a| {
                let key = a.id.clone().unwrap_or_else(|| format!("name:{}", a.name.to_lowercase()));
                ArtistCard {
                    hue: hue_of(&key),
                    key,
                    name: a.name.clone(),
                    id: a.id.clone(),
                    initial: a.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default(),
                    sub: stat_text(a.plays, a.secs),
                    pic: None,
                }
            })
            .collect();
        let songs: Vec<SongRow> = s
            .songs
            .iter()
            .take(SONGS)
            .map(|x| SongRow {
                title: x.title.clone(),
                sub: x.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
                right: stat_text(x.plays, x.secs),
                thumbs: x.thumbs.clone(),
                track: Track {
                    id: x.id.clone(),
                    title: x.title.clone(),
                    artists: x.artists.iter().map(|a| Link { name: a.name.clone(), id: a.id.clone() }).collect(),
                    album: x.album.as_ref().map(|n| Link { name: n.clone(), id: x.album_id.clone() }),
                    thumbs: x.thumbs.clone(),
                    ..Track::default()
                },
            })
            .collect();
        let albums = s.albums.iter().take(ALBUMS).map(|a| AlbumCard { title: a.name.clone(), artist: a.artist.clone(), right: stat_text(a.plays, a.secs), thumbs: a.thumbs.clone(), id: a.id.clone() }).collect();
        let share = s.artists.first().filter(|_| s.total_secs > 0).and_then(|a| {
            let percent = (a.secs * 100 / s.total_secs).min(100);
            (percent >= 1).then(|| crate::tr!("replay-share", percent = percent))
        });
        let songs_note = s.songs.first().filter(|_| s.plays > 0).and_then(|x| {
            let percent = u64::from(x.plays) * 100 / u64::from(s.plays);
            (percent >= 2).then(|| crate::tr!("replay-song-share", title = x.title.as_str(), percent = percent))
        });
        let mut facts = Vec::new();
        if let Some(d) = ins.taste.discovery.as_ref().filter(|d| d.new_artists > 0) {
            facts.push(Fact { label: crate::tr!("replay-fact-new"), big: crate::tr!("replay-fact-new-artists", count = d.new_artists), sub: crate::tr!("replay-fact-new-sub").to_owned() });
        }
        if let Some(b) = ins.binge.as_ref().filter(|b| b.secs >= 600) {
            facts.push(Fact { label: crate::tr!("replay-fact-binge"), big: duration_text(b.secs), sub: charts::date_text(b.day) });
        }
        if let Some((t, song)) = ins.top_song.as_ref().and_then(|t| s.songs.iter().find(|x| x.id == t.id).map(|x| (t, x))) {
            let sub = match t.clicked_day.filter(|c| *c != t.first_day) {
                Some(c) => crate::tr!("replay-fact-song-click", first = charts::date_text(t.first_day), clicked = charts::date_text(c)),
                None => crate::tr!("replay-fact-song-first", date = charts::date_text(t.first_day)),
            };
            facts.push(Fact { label: crate::tr!("replay-fact-song"), big: song.title.clone(), sub });
        }
        let when = taste::part_when(taste::busiest_part(&ins.taste.parts));
        let summary = match s.artists.first() {
            Some(a) => crate::tr!("replay-closing-line", time = duration_text(s.total_secs), artist = a.name.as_str(), when = when),
            None => taste::arch_line(ins.taste.archetype).to_owned(),
        };
        let empty = s.plays == 0 && s.total_secs == 0;
        Self {
            period,
            empty,
            light: !empty && s.plays < LIGHT_PLAYS,
            total: duration_parts(s.total_secs),
            context: context_line(s.total_secs),
            versus: versus_line(period, s.total_secs, ins.prev_secs),
            chips: [(s.plays.to_string(), crate::tr!("replay-plays")), (s.distinct[0].to_string(), crate::tr!("replay-songs")), (s.distinct[1].to_string(), crate::tr!("replay-artists"))],
            share,
            artists,
            songs,
            albums,
            songs_note,
            bars: BarsView::build(&ins.bars, ins.weekly),
            donut: DonutView::build(ins),
            clock: ClockView::build(ins),
            heat: HeatView::build(ins),
            streaks: StreakView::build(ins),
            facts,
            taste: TasteView::build(ins),
            archetype: ins.taste.archetype,
            summary,
        }
    }
}

type Slot = Arc<Mutex<Option<View>>>;

#[derive(Default)]
pub struct ReplayState {
    period: Period,
    tab: Tab,
    view: Option<View>,
    /// When the page last drew; `None` asks for a fresh read.
    seen: Option<Instant>,
    slot: Slot,
    loading: bool,
    paused: Option<bool>,
    /// Settings' Clear history is waiting for its second click.
    pub confirm_clear: bool,
    /// Picture lookups handed out so far.
    asked: usize,
    /// Which view and tab the entrance is for, and when it began.
    shown: (Tab, u64),
    serial: u64,
    t0: f64,
}

impl ReplayState {
    /// Whether logging is switched off (read from disk once).
    pub fn paused(&mut self, data_dir: &std::path::Path) -> bool {
        *self.paused.get_or_insert_with(|| listen_log::is_paused(data_dir))
    }

    /// The log changed (cleared): read it again when the page is next shown.
    pub fn invalidate(&mut self) {
        self.seen = None;
        self.view = None;
    }

    fn reload(&mut self, ctx: &egui::Context, data_dir: &std::path::Path) {
        if self.loading {
            return;
        }
        self.loading = true;
        let (dir, slot, period, ctx) = (data_dir.to_owned(), self.slot.clone(), self.period, ctx.clone());
        let spawned = std::thread::Builder::new().name("replay-load".into()).spawn(move || {
            let now = crate::unix_secs();
            let all = listen_log::load(&dir);
            let stats = listen_log::aggregate(&all, period.since(now));
            let ins = insights::compute(&all, period, now, &insights::local_offset);
            *slot.lock().unwrap() = Some(View::build(period, &stats, &ins));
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
            self.serial += 1;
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
    fn preview(period: Period, tab: Tab, view: View) -> Self {
        Self { period, tab, view: Some(view), seen: Some(Instant::now()), serial: 1, ..Self::default() }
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

/// Draws `f` faded in as the `i`-th block of the entrance.
fn reveal<R>(ui: &mut Ui, t: f64, i: usize, f: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let p = enter(t, i);
    ui.scope(|ui| {
        ui.set_opacity(p);
        f(ui, p)
    })
    .inner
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
    let time = ui.input(|i| i.time);
    if st.shown != (st.tab, st.serial) {
        st.shown = (st.tab, st.serial);
        st.t0 = time;
    }
    let t = time - st.t0;
    // Frames are asked for only while something is fading in.
    if st.view.is_some() && t < ENTRANCE {
        ctx.request_repaint();
    }
    let avail = ui.available_width();
    let w = avail.min(WIDTH);
    ui.horizontal(|ui| {
        ui.add_space(((avail - w) / 2.0).max(0.0));
        ui.vertical(|ui| {
            ui.set_width(w);
            crate::ui::fork_kit::page_title(ui, crate::tr!("replay-title"));
            // What was drawn last stays up while another period loads.
            total(ui, w, st.view.as_ref(), accent, time);
            periods(st, ui);
            ui.add_space(4.0);
            tabs(st, ui);
            ui.add_space(22.0);
            match &st.view {
                None => skeleton(ui, w, time, st.tab),
                Some(v) if v.empty => empty(ui, w, accent),
                Some(v) => match st.tab {
                    Tab::Overview => overview(ui, w, v, accent, t, actions),
                    Tab::Artists => {
                        section_label(ui, crate::tr!("replay-top-artists"), None);
                        reveal(ui, t, 0, |ui, _| artist_grid(ui, w, &v.artists, accent, actions));
                    }
                    Tab::Songs => {
                        section_label(ui, crate::tr!("replay-top-songs"), v.songs_note.as_deref());
                        reveal(ui, t, 0, |ui, _| {
                            for (i, song) in v.songs.iter().enumerate() {
                                song_row(ui, i, song, accent, actions);
                            }
                        });
                    }
                    Tab::Albums => {
                        section_label(ui, crate::tr!("replay-top-albums"), None);
                        if v.albums.is_empty() {
                            note(ui, w, crate::tr!("replay-albums-none"));
                        } else {
                            reveal(ui, t, 0, |ui, _| album_grid(ui, w, &v.albums, if w >= 640.0 { 4 } else { 3 }, accent, actions));
                        }
                    }
                    Tab::Taste => taste::tab(ui, w, &v.taste, accent, t),
                },
            }
            ui.add_space(40.0);
        });
    });
}

fn periods(st: &mut ReplayState, ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        for p in Period::ALL {
            if pill(ui, period_label(p), None, st.period == p).clicked() && st.period != p {
                st.period = p;
            }
        }
    });
}

fn tabs(st: &mut ReplayState, ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        for tab in Tab::ALL {
            if pill(ui, tab.label(), None, st.tab == tab).clicked() {
                st.tab = tab;
            }
        }
    });
}

fn pulse(time: f64) -> f32 {
    0.05 + 0.035 * (time * 2.6).sin() as f32
}

/// The headline: the listening time, big, with what it amounts to and how it compares,
/// and the three counts beside it.
fn total(ui: &mut Ui, w: f32, v: Option<&View>, accent: Color32, time: f64) {
    let narrow = w < 640.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, if narrow { 150.0 } else { 178.0 }), Sense::hover());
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
            if !v.empty {
                let y = rect.bottom() - 16.0;
                let ctx_g = p.layout_no_wrap(v.context.clone(), theme::semibold(16.0), theme::text());
                let cw = ctx_g.size().x;
                p.galley(pos2(rect.left() + 2.0, y - ctx_g.size().y / 2.0), ctx_g, theme::text());
                if let Some(vs) = &v.versus {
                    p.text(pos2(rect.left() + 2.0 + cw + 18.0, y), Align2::LEFT_CENTER, vs, theme::semibold(14.5), accent);
                }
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
pub fn circle_pic(ui: &Ui, center: egui::Pos2, d: f32, a: &ArtistCard, url: Option<&str>) {
    let rect = Rect::from_center_size(center, vec2(d, d));
    ui.painter().circle_filled(center, d / 2.0, theme::glass_panel(0.09));
    ui.painter().text(center, Align2::CENTER_CENTER, &a.initial, theme::bold(d * 0.4), theme::text_faint());
    if let Some(url) = url {
        paint_remote(ui, url, rect, d / 2.0, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
}

fn overview(ui: &mut Ui, w: f32, v: &View, accent: Color32, t: f64, actions: &mut Vec<Action>) {
    if v.light {
        note(ui, w, crate::tr!("replay-light"));
    }
    reveal(ui, t, 0, |ui, _| hero(ui, w, v, accent, actions));
    section_label(ui, crate::tr!("replay-top-songs"), v.songs_note.as_deref());
    reveal(ui, t, 1, |ui, _| {
        for (i, song) in v.songs.iter().take(5).enumerate() {
            song_row(ui, i, song, accent, actions);
        }
    });
    if !v.albums.is_empty() {
        section_label(ui, crate::tr!("replay-top-albums"), None);
        let cols = if w >= 640.0 { 5 } else { 3 };
        reveal(ui, t, 2, |ui, _| album_grid(ui, w, &v.albums[..cols.min(v.albums.len())], cols, accent, actions));
    }
    section_label(ui, crate::tr!("replay-sec-rhythm"), None);
    reveal(ui, t, 3, |ui, p| charts::bars(ui, w, &v.bars, accent, p));
    ui.add_space(12.0);
    pair(ui, w, 12.0, |ui, cw, i| {
        if i == 0 {
            reveal(ui, t, 4, |ui, p| charts::donut(ui, cw, &v.donut, accent, p));
        } else {
            reveal(ui, t, 5, |ui, p| charts::clock(ui, cw, &v.clock, accent, p));
        }
    });
    ui.add_space(12.0);
    reveal(ui, t, 6, |ui, p| charts::heat(ui, w, &v.heat, accent, p));
    section_label(ui, crate::tr!("replay-sec-highlights"), None);
    reveal(ui, t, 7, |ui, p| charts::streaks(ui, w, &v.streaks, accent, p));
    ui.add_space(12.0);
    reveal(ui, t, 8, |ui, p| charts::facts(ui, w, &v.facts, accent, p));
    ui.add_space(30.0);
    reveal(ui, t, 9, |ui, p| taste::closing(ui, w, v.archetype, &v.summary, &v.artists, accent, p));
}

/// Your #1 artist, big, with their picture enlarged, on a card in their colour.
fn hero(ui: &mut Ui, w: f32, v: &View, accent: Color32, actions: &mut Vec<Action>) {
    let Some(a) = v.artists.first() else { return };
    let tint = tinted(accent, a.hue);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HERO_H), if a.id.is_some() { Sense::click() } else { Sense::hover() });
    let r = theme::corner(22.0);
    let p = ui.painter();
    p.rect_filled(rect, r, theme::glass(0.06));
    p.rect_filled(rect, r, theme::with_alpha(tint, if resp.hovered() { 0.26 } else { 0.2 }));
    let d = 188.0;
    let c = pos2(rect.left() + 34.0 + d / 2.0, rect.center().y);
    p.circle_filled(c, d / 2.0 + 30.0, theme::with_alpha(tint, 0.10));
    p.circle_filled(c, d / 2.0 + 14.0, theme::with_alpha(tint, 0.16));
    circle_pic(ui, c, d, a, a.pic_url_big());
    ui.painter().circle_stroke(c, d / 2.0 + 1.5, egui::Stroke::new(3.0, tint));
    let x = rect.left() + 34.0 + d + 38.0;
    let room = rect.right() - 28.0 - x;
    let p = ui.painter();
    p.text(pos2(x, rect.top() + 62.0), Align2::LEFT_CENTER, crate::tr!("replay-top-artist").to_uppercase(), theme::bold(13.0), tint);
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

/// The artists, in round pictures, four to a row, ranked from 1.
fn artist_grid(ui: &mut Ui, w: f32, cards: &[ArtistCard], accent: Color32, actions: &mut Vec<Action>) {
    let cols = if w >= 640.0 { 4 } else { 3 };
    let gap = 12.0;
    let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
    let d = (cw * 0.72).min(138.0);
    for (r, row) in cards.chunks(cols).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            for (j, a) in row.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(cw, CELL_H), if a.id.is_some() { Sense::click() } else { Sense::hover() });
                artist_cell(ui, rect, &resp, a, (1 + r * cols + j, d), accent);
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
    let tint = tinted(accent, a.hue);
    if resp.hovered() {
        ui.painter().rect_filled(rect, theme::corner(16.0), theme::glass(0.07));
    }
    let c = pos2(rect.center().x, rect.top() + 16.0 + d / 2.0);
    ui.painter().circle_filled(c, d / 2.0 + 5.0, theme::with_alpha(tint, 0.18));
    circle_pic(ui, c, d, a, a.pic.as_ref().map(|p| p.small.as_str()));
    let badge = c + vec2(d, d) * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    ui.painter().circle_filled(badge, 13.0, theme::bg());
    ui.painter().circle_filled(badge, 11.0, theme::with_alpha(tint, 0.95));
    ui.painter().text(badge, Align2::CENTER_CENTER, rank, theme::bold(12.5), theme::on_fill(tint));
    let clip = ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 0.0)));
    clip.text(pos2(rect.center().x, rect.top() + d + 34.0), Align2::CENTER_CENTER, &a.name, theme::semibold(15.0), theme::text());
    clip.text(pos2(rect.center().x, rect.top() + d + 54.0), Align2::CENTER_CENTER, &a.sub, theme::regular(12.5), theme::text_dim());
}

/// Albums: square covers, ranked, `cols` to a row. A click opens the album when its id
/// is known (listens from before it was recorded have none).
fn album_grid(ui: &mut Ui, w: f32, cards: &[AlbumCard], cols: usize, accent: Color32, actions: &mut Vec<Action>) {
    let gap = 12.0;
    let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
    let d = cw - 12.0;
    let h = d + 74.0;
    for (r, row) in cards.chunks(cols).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            for (j, a) in row.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(cw, h), if a.id.is_some() { Sense::click() } else { Sense::hover() });
                if resp.hovered() {
                    ui.painter().rect_filled(rect, theme::corner(16.0), theme::glass(0.07));
                }
                let art = Rect::from_min_size(pos2(rect.left() + 6.0, rect.top() + 6.0), vec2(d, d));
                paint_cover(ui, art, &a.thumbs, theme::thumb_radius().max(8.0), 1.0);
                let rank = 1 + r * cols + j;
                let badge = art.left_top() + vec2(15.0, 15.0);
                ui.painter().circle_filled(badge, 12.0, theme::bg());
                ui.painter().circle_filled(badge, 10.0, theme::with_alpha(accent, 0.95));
                ui.painter().text(badge, Align2::CENTER_CENTER, rank, theme::bold(11.5), theme::on_fill(accent));
                let clip = ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 0.0)));
                clip.text(pos2(rect.left() + 8.0, art.bottom() + 15.0), Align2::LEFT_CENTER, &a.title, theme::semibold(14.0), theme::text());
                clip.text(pos2(rect.left() + 8.0, art.bottom() + 34.0), Align2::LEFT_CENTER, &a.artist, theme::regular(12.5), theme::text_dim());
                clip.text(pos2(rect.left() + 8.0, art.bottom() + 52.0), Align2::LEFT_CENTER, &a.right, theme::regular(12.0), theme::text_faint());
                if resp.clicked()
                    && let Some(id) = &a.id
                {
                    actions.push(Action::Go(Page::Album(id.clone())));
                }
                if a.id.is_some() {
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
            }
        });
        ui.add_space(8.0);
    }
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

/// A short line of encouragement or explanation, on a quiet card.
fn note(ui: &mut Ui, w: f32, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, 52.0), Sense::hover());
    ui.painter().rect_filled(rect, theme::corner(14.0), theme::glass_panel(0.06));
    let clip = ui.painter().with_clip_rect(rect.shrink2(vec2(12.0, 0.0)));
    clip.text(pos2(rect.left() + 20.0, rect.center().y), Align2::LEFT_CENTER, text, theme::regular(14.5), theme::text_dim());
    ui.add_space(14.0);
}

fn skel(ui: &mut Ui, size: egui::Vec2, a: f32, radius: f32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, radius, theme::glass(a));
    rect
}

/// What the page looks like before the numbers are in: the same blocks, empty.
fn skeleton(ui: &mut Ui, w: f32, time: f64, tab: Tab) {
    let a = pulse(time);
    let cols = if w >= 640.0 { 4 } else { 3 };
    let gap = 12.0;
    let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
    let rows = |ui: &mut Ui, n: usize| {
        for _ in 0..n {
            let (row, _) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::hover());
            ui.painter().rect_filled(Rect::from_min_size(pos2(row.left() + 52.0, row.center().y - 24.0), vec2(48.0, 48.0)), 8.0, theme::glass(a));
            ui.painter().rect_filled(Rect::from_min_size(pos2(row.left() + 116.0, row.center().y - 14.0), vec2(w * 0.4, 12.0)), 6.0, theme::glass(a));
            ui.painter().rect_filled(Rect::from_min_size(pos2(row.left() + 116.0, row.center().y + 6.0), vec2(w * 0.22, 10.0)), 5.0, theme::glass(a));
        }
    };
    let grid = |ui: &mut Ui, n: usize, round: bool| {
        let d = if round { (cw * 0.72).min(138.0) } else { cw - 12.0 };
        for _ in 0..n {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap, 0.0);
                for _ in 0..cols {
                    let (cell, _) = ui.allocate_exact_size(vec2(cw, if round { CELL_H } else { d + 74.0 }), Sense::hover());
                    let top = cell.top() + if round { 16.0 } else { 6.0 };
                    if round {
                        ui.painter().circle_filled(pos2(cell.center().x, top + d / 2.0), d / 2.0, theme::glass(a));
                    } else {
                        ui.painter().rect_filled(Rect::from_min_size(pos2(cell.left() + 6.0, top), vec2(d, d)), 12.0, theme::glass(a));
                    }
                    ui.painter().rect_filled(Rect::from_center_size(pos2(cell.center().x, top + d + 18.0), vec2(d * 0.8, 12.0)), 6.0, theme::glass(a));
                    ui.painter().rect_filled(Rect::from_center_size(pos2(cell.center().x, top + d + 38.0), vec2(d * 0.55, 10.0)), 5.0, theme::glass(a));
                }
            });
        }
    };
    match tab {
        Tab::Overview => {
            let hero = skel(ui, vec2(w, HERO_H), a, theme::corner(22.0));
            let d = 188.0;
            ui.painter().circle_filled(pos2(hero.left() + 34.0 + d / 2.0, hero.center().y), d / 2.0, theme::glass(a + 0.03));
            let x = hero.left() + 34.0 + d + 38.0;
            for (dy, bw, bh) in [(62.0_f32, 120.0_f32, 12.0_f32), (96.0, 300.0, 44.0), (160.0, 190.0, 14.0)] {
                ui.painter().rect_filled(Rect::from_min_size(pos2(x, hero.top() + dy), vec2(bw.min(w - d - 100.0), bh)), 8.0, theme::glass(a + 0.02));
            }
            section_label(ui, crate::tr!("replay-top-songs"), None);
            rows(ui, 5);
        }
        Tab::Artists => {
            section_label(ui, crate::tr!("replay-top-artists"), None);
            grid(ui, 2, true);
        }
        Tab::Songs => {
            section_label(ui, crate::tr!("replay-top-songs"), None);
            rows(ui, 8);
        }
        Tab::Albums => {
            section_label(ui, crate::tr!("replay-top-albums"), None);
            grid(ui, 2, false);
        }
        Tab::Taste => {
            skel(ui, vec2(w, 178.0), a, theme::corner(20.0));
            for _ in 0..2 {
                ui.add_space(12.0);
                pair(ui, w, 12.0, |ui, cw, _| {
                    skel(ui, vec2(cw, 212.0), a, theme::corner(20.0));
                });
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fork::listen_log::{Artist, Record};

    const NOW: u64 = 1_797_249_600;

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

    #[test]
    fn what_the_time_amounts_to() {
        assert_eq!(context_line(3600), crate::tr!("replay-ctx-start"));
        assert_eq!(context_line(6 * 3600), "About 3 movies back to back");
        assert_eq!(context_line(47 * 3600), "About 23 movies back to back");
        assert_eq!(context_line(72 * 3600), "About 3 days nonstop");
    }

    #[test]
    fn comparison_with_the_stretch_before() {
        assert_eq!(versus_line(Period::Month, 130, Some(100)).as_deref(), Some("Up 30% on the 30 days before"));
        assert_eq!(versus_line(Period::Week, 50, Some(100)).as_deref(), Some("Down 50% on the week before"));
        assert_eq!(versus_line(Period::Year, 105, Some(100)), None, "under 10% is not worth saying");
        assert_eq!(versus_line(Period::Month, 130, Some(0)), None);
        assert_eq!(versus_line(Period::All, 130, Some(100)), None);
        assert_eq!(versus_line(Period::Month, 100_000, Some(100)).as_deref(), Some("Up 999% on the 30 days before"));
    }

    #[test]
    fn an_artists_colour_is_stable() {
        assert_eq!(hue_of("UCabc"), hue_of("UCabc"));
        assert!((0.0..1.0).contains(&hue_of("name:x")));
        assert_ne!(hue_of("UCabc"), hue_of("UCabd"));
    }

    fn rec(ts: u64, id: &str, artist: &str, album: Option<(&str, Option<&str>)>, secs: u32) -> Record {
        Record {
            ts,
            id: id.into(),
            title: id.into(),
            artists: vec![Artist { name: artist.into(), id: (artist != "B").then(|| format!("UC{artist}")) }],
            album: album.map(|a| a.0.into()),
            album_id: album.and_then(|a| a.1.map(Into::into)),
            secs,
            dur: 200,
            thumb: None,
        }
    }

    fn build(recs: &[Record], period: Period) -> View {
        let stats = listen_log::aggregate(recs, period.since(NOW));
        let ins = insights::compute(recs, period, NOW, &|_| 0);
        View::build(period, &stats, &ins)
    }

    fn view() -> View {
        let day = NOW - 12 * 3600;
        let recs = vec![
            rec(day - 86_400, "s1", "A", Some(("Alb", Some("MPREb_1"))), 200),
            rec(day - 86_000, "s2", "B", Some(("Other", None)), 100),
            rec(day - 85_000, "s3", "C", None, 60),
        ];
        build(&recs, Period::All)
    }

    #[test]
    fn pictures_are_asked_for_once_and_kept_across_reloads() {
        let mut st = ReplayState::preview(Period::All, Tab::Overview, view());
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
        let mut st = ReplayState::preview(Period::All, Tab::Overview, view());
        st.asked = MAX_ASKS;
        assert!(st.pictures(|_| Look::Ask).is_empty());
    }

    #[test]
    fn empty_view_is_flagged_and_light_data_is_encouraged() {
        assert!(build(&[], Period::Week).empty);
        let v = view();
        assert!(!v.empty);
        assert!(v.light, "three plays is a start, not a Wrapped");
    }

    #[test]
    fn albums_join_old_listens_to_the_one_with_an_id() {
        let day = NOW - 12 * 3600;
        let recs = vec![
            rec(day - 300, "s1", "A", Some(("Alb", None)), 200),
            rec(day - 200, "s2", "A", Some(("Alb", Some("MPREb_1"))), 200),
            rec(day - 100, "s3", "A", Some(("alb", None)), 100),
        ];
        let v = build(&recs, Period::All);
        assert_eq!(v.albums.len(), 1);
        assert_eq!(v.albums[0].id.as_deref(), Some("MPREb_1"));
        assert!(v.albums[0].right.contains('3'), "{}", v.albums[0].right);
    }

    #[test]
    fn a_new_listen_records_its_album_and_an_old_one_still_reads() {
        let new = rec(1, "a", "A", Some(("Alb", Some("MPREb_1"))), 60);
        let line = serde_json::to_string(&new).unwrap();
        assert!(line.contains("MPREb_1"));
        let back: Record = serde_json::from_str(&line).unwrap();
        assert_eq!(back.album_id.as_deref(), Some("MPREb_1"));
        // Written before album ids were kept.
        let old: Record = serde_json::from_str(r#"{"ts":1,"id":"a","title":"t","album":"Alb","secs":60}"#).unwrap();
        assert_eq!((old.album.as_deref(), old.album_id), (Some("Alb"), None));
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

    /// Ninety days of made-up listening: a few favourites at night, a weekday rhythm,
    /// a streak, a burst on one song, and some new artists late on.
    fn mock_log(ctx: &egui::Context) -> Vec<Record> {
        let pic = |i: usize| {
            let uri = format!("bytes://replay-pic-{i}.png");
            ctx.include_bytes(uri.clone(), art(i as f32 * 0.071));
            uri
        };
        let artists = ["Kendrick Lamar", "J. Cole", "Joey Bad$$", "Mac Miller", "Logic", "Nas", "Bas", "Common", "Isaiah Rashad", "Denzel Curry", "Tyler, The Creator", "JID"];
        let songs = ["Money Trees", "No Role Modelz", "Devastated", "Self Care", "Under Pressure", "N.Y. State of Mind", "Tribe", "The Light", "Heaven's EP", "Ultimate", "See You Again", "Surround Sound", "Alright", "Love Yourz", "Waves", "Blue World", "Perfect", "Summer Friends"];
        let albums = ["good kid, m.A.A.d city", "2014 Forest Hills Drive", "ALL-AMERIKKKAN BADASS", "Swimming", "Everybody", "Illmatic", "Gemini", "Be", "The Sun's Tirade", "TA13OO", "Flower Boy", "DiCaprio 2"];
        let mut seed = 0x2545_f491_u64;
        let mut next = move |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let mut recs = Vec::new();
        let midnight = NOW - 12 * 3600;
        for day in 0..90u64 {
            // Lighter on some days; none on a few, so the streak has an end.
            if day % 13 == 5 {
                continue;
            }
            let n = 8 + next(18);
            for k in 0..n {
                let hour = if next(10) < 6 { 21 + next(4) } else { 8 + next(12) };
                // New artists appear only in the last three weeks.
                let pool = if day < 21 { 12 } else { 8 };
                let who = (next(100) * next(100) / 100 * pool / 100) as usize % pool as usize;
                let song = if day % 17 == 3 && k < 5 { 0 } else { (who * 3 + next(3) as usize) % songs.len() };
                let a = if song == 0 { 0 } else { who };
                let ts = midnight - day * 86_400 + hour * 3600 + k * 700 + next(500);
                let mut r = rec(ts.min(NOW - 60), &format!("s{song}"), artists[a], Some((albums[a], Some(&format!("MPREb_{a}")))), 90 + next(150) as u32);
                r.title = songs[song].into();
                r.thumb = Some(Thumb { url: pic(20 + a), width: 240, height: 240 });
                recs.push(r);
            }
        }
        recs
    }

    /// Writes target/replay-preview-*.png (drawn on the CPU, no window):
    /// `cargo test preview -- --ignored`.
    #[test]
    #[ignore = "writes the preview pictures"]
    fn preview() {
        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        theme::install_fonts(&ctx, "inter", &[]);
        egui_extras::install_image_loaders(&ctx);
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let _ = std::fs::create_dir_all(&out);
        let recs = mock_log(&ctx);
        let accent = Color32::from_rgb(0xff, 0x4e, 0x45);
        let tmp = std::env::temp_dir().join("ytm-replay-preview");
        std::fs::create_dir_all(&tmp).unwrap();
        let mut shots: Vec<(String, Option<View>, Period, Tab, f32)> = Vec::new();
        for (tab, h) in [(Tab::Overview, 3150.0), (Tab::Artists, 1250.0), (Tab::Songs, 1900.0), (Tab::Albums, 1600.0), (Tab::Taste, 1500.0)] {
            let mut v = build(&recs, Period::Month);
            for (i, a) in v.artists.iter_mut().enumerate() {
                // The fifth has none yet: its initial shows.
                if i != 4 {
                    let uri = format!("bytes://replay-pic-{}.png", 20 + i);
                    a.pic = Some(Pic { small: uri.clone(), big: uri });
                }
            }
            shots.push((format!("{tab:?}").to_lowercase(), Some(v), Period::Month, tab, h));
        }
        shots.push(("empty".into(), Some(build(&[], Period::Week)), Period::Week, Tab::Overview, 900.0));
        shots.push(("loading".into(), None, Period::All, Tab::Overview, 1300.0));
        for (name, view, period, tab, h) in shots {
            let no_view = view.is_none();
            let mut st = ReplayState { period, tab, view, seen: Some(Instant::now()), loading: no_view, serial: 1, ..ReplayState::default() };
            let mut actions = Vec::new();
            crate::fork::raster::snapshot(&ctx, vec2(1000.0, h), 24, theme::bg(), &out.join(format!("replay-preview-{name}.png")), |ui| {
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
