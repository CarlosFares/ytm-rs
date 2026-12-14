//! Replay's "Your taste, deeper" tab and the personality banners: what the log says about
//! how you listen (see `insights`), phrased to you. Same split as the charts: texts are
//! built once on the worker thread, drawing only paints.

use egui::{Align2, Color32, Rect, Ui, pos2, vec2};

use super::insights::{Archetype, Insights, Part};
use super::replay_charts::{card, card_title, date_text, enter, pair};
use super::replay_ui::{ArtistCard, circle_pic, duration_text};
use crate::theme;

const PAD: f32 = 22.0;
const CARD_H: f32 = 212.0;

pub const ARCHETYPES: [Archetype; 6] = [Archetype::Loyalist, Archetype::DeepDiver, Archetype::Explorer, Archetype::NightOwl, Archetype::EarlyBird, Archetype::Regular];

pub fn arch_name(a: Archetype) -> &'static str {
    match a {
        Archetype::Loyalist => crate::tr!("replay-arch-loyalist"),
        Archetype::DeepDiver => crate::tr!("replay-arch-diver"),
        Archetype::Explorer => crate::tr!("replay-arch-explorer"),
        Archetype::NightOwl => crate::tr!("replay-arch-owl"),
        Archetype::EarlyBird => crate::tr!("replay-arch-bird"),
        Archetype::Regular => crate::tr!("replay-arch-regular"),
    }
}

pub fn arch_line(a: Archetype) -> &'static str {
    match a {
        Archetype::Loyalist => crate::tr!("replay-arch-loyalist-line"),
        Archetype::DeepDiver => crate::tr!("replay-arch-diver-line"),
        Archetype::Explorer => crate::tr!("replay-arch-explorer-line"),
        Archetype::NightOwl => crate::tr!("replay-arch-owl-line"),
        Archetype::EarlyBird => crate::tr!("replay-arch-bird-line"),
        Archetype::Regular => crate::tr!("replay-arch-regular-line"),
    }
}

fn part_name(p: Part) -> &'static str {
    match p {
        Part::Morning => crate::tr!("replay-part-morning"),
        Part::Afternoon => crate::tr!("replay-part-afternoon"),
        Part::Evening => crate::tr!("replay-part-evening"),
        Part::Night => crate::tr!("replay-part-night"),
    }
}

/// "after dark", for the one-line summary.
pub fn part_when(p: Part) -> &'static str {
    match p {
        Part::Morning => crate::tr!("replay-when-morning"),
        Part::Afternoon => crate::tr!("replay-when-afternoon"),
        Part::Evening => crate::tr!("replay-when-evening"),
        Part::Night => crate::tr!("replay-when-night"),
    }
}

/// The part of the day with the most listening (the first on a tie).
pub fn busiest_part(parts: &[u64; 4]) -> Part {
    let mut best = Part::Morning;
    for p in Part::ALL {
        if parts[p as usize] > parts[best as usize] {
            best = p;
        }
    }
    best
}

pub struct Row {
    pub title: String,
    pub sub: String,
    pub frac: f32,
}

pub struct TasteView {
    pub archetype: Archetype,
    /// Percent new, the sentence under it and the counts.
    pub discovery: Option<(u32, String, String)>,
    /// Score, as a fraction, and "like N artists equally".
    pub variety: Option<(u32, f32, String)>,
    pub parts: [(&'static str, String, f32); 4],
    pub busiest: usize,
    pub peak: String,
    pub session: Option<(String, String)>,
    pub loyal: Vec<Row>,
    pub bursts: Vec<Row>,
    pub change: Vec<(&'static str, String)>,
    pub firsts: Vec<(&'static str, String, String)>,
}

impl TasteView {
    pub fn build(ins: &Insights) -> Self {
        let t = &ins.taste;
        let discovery = t.discovery.as_ref().map(|d| {
            let line = if d.recent { crate::tr!("replay-disc-line-recent") } else { crate::tr!("replay-disc-line") };
            (d.pct(), line.to_owned(), crate::tr!("replay-disc-detail", artists = d.new_artists, songs = d.new_songs))
        });
        let variety = t.variety.as_ref().map(|v| (v.score, v.score as f32 / 100.0, crate::tr!("replay-variety-like", count = v.effective)));
        let total: u64 = t.parts.iter().sum();
        let share = |p: Part| if total == 0 { 0.0 } else { t.parts[p as usize] as f32 / total as f32 };
        let parts = Part::ALL.map(|p| (part_name(p), format!("{}%", (share(p) * 100.0).round() as u32), share(p)));
        let session = t.session.as_ref().map(|s| {
            let (h, m) = {
                let local = (s.start as i64 + super::insights::local_offset(s.start)).rem_euclid(86_400);
                (local / 3600, local % 3600 / 60)
            };
            (duration_text(s.secs), crate::tr!("replay-session-sub", songs = s.songs, date = date_text(s.day), time = format!("{h:02}:{m:02}")))
        });
        let loyal = t
            .loyal
            .iter()
            .map(|l| Row { title: l.name.clone(), sub: crate::tr!("replay-weeks-of", weeks = l.weeks, total = t.weeks), frac: if t.weeks == 0 { 0.0 } else { (l.weeks as f32 / t.weeks as f32).min(1.0) } })
            .collect();
        let bursts = t.bursts.iter().map(|b| Row { title: b.title.clone(), sub: crate::tr!("replay-burst-sub", plays = b.plays, artist = b.artist.as_str(), date = date_text(b.day)), frac: 0.0 }).collect();
        let mut change = Vec::new();
        if let Some(a) = &t.change.month_ago {
            change.push((crate::tr!("replay-change-ago"), crate::tr!("replay-change-ago-text", artist = a.as_str())));
        }
        if let Some(a) = &t.change.rising {
            change.push((crate::tr!("replay-change-rising"), a.clone()));
        }
        if let Some(a) = &t.change.fading {
            change.push((crate::tr!("replay-change-fading"), a.clone()));
        }
        let mut firsts = Vec::new();
        for (label, f) in [(crate::tr!("replay-first-ever"), &t.first_ever), (crate::tr!("replay-first-period"), &t.first_period)] {
            if let Some(f) = f {
                firsts.push((label, f.title.clone(), crate::tr!("replay-first-sub", artist = f.artist.as_str(), date = date_text(f.day))));
            }
        }
        Self {
            archetype: t.archetype,
            discovery,
            variety,
            parts,
            busiest: busiest_part(&t.parts) as usize,
            peak: format!("{:02}:00", t.peak_hour),
            session,
            loyal,
            bursts,
            change,
            firsts,
        }
    }
}

/// Wrapped text, top left at `pos`.
fn wrapped(ui: &Ui, pos: egui::Pos2, text: &str, font: egui::FontId, color: Color32, width: f32) {
    let g = ui.painter().layout(text.to_owned(), font, color, width);
    ui.painter().galley(pos, g, color);
}

fn meter(ui: &Ui, at: egui::Pos2, w: f32, frac: f32, accent: Color32) {
    let track = Rect::from_min_size(at, vec2(w, 7.0));
    ui.painter().rect_filled(track, 3.5, theme::glass_panel(0.10));
    ui.painter().rect_filled(Rect::from_min_size(at, vec2((w * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { 7.0 } else { 0.0 }), 7.0)), 3.5, accent);
}

fn none(ui: &Ui, rect: Rect, text: &str) {
    wrapped(ui, pos2(rect.left() + PAD, rect.top() + 62.0), text, theme::regular(14.5), theme::text_dim(), rect.width() - 2.0 * PAD);
}

fn discovery(ui: &mut Ui, cw: f32, v: &TasteView, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(cw, CARD_H), None);
    card_title(ui, rect, crate::tr!("replay-card-discovery"), accent);
    let Some((pct, line, detail)) = &v.discovery else { return none(ui, rect, crate::tr!("replay-disc-none")) };
    let x = rect.left() + PAD;
    ui.painter().text(pos2(x, rect.top() + 82.0), Align2::LEFT_CENTER, format!("{pct}%"), theme::bold(54.0), theme::text());
    meter(ui, pos2(x, rect.top() + 122.0), cw - 2.0 * PAD, *pct as f32 / 100.0 * prog, accent);
    wrapped(ui, pos2(x, rect.top() + 140.0), line, theme::regular(14.0), theme::text(), cw - 2.0 * PAD);
    ui.painter().text(pos2(x, rect.bottom() - 20.0), Align2::LEFT_CENTER, detail, theme::regular(12.5), theme::text_dim());
}

fn variety(ui: &mut Ui, cw: f32, v: &TasteView, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(cw, CARD_H), None);
    card_title(ui, rect, crate::tr!("replay-card-variety"), accent);
    let Some((score, frac, like)) = &v.variety else { return none(ui, rect, crate::tr!("replay-variety-none")) };
    let x = rect.left() + PAD;
    let big = ui.painter().layout_no_wrap(score.to_string(), theme::bold(54.0), theme::text());
    let bw = big.size().x;
    ui.painter().galley(pos2(x, rect.top() + 52.0), big, theme::text());
    ui.painter().text(pos2(x + bw + 8.0, rect.top() + 94.0), Align2::LEFT_CENTER, crate::tr!("replay-variety-of"), theme::semibold(14.0), theme::text_dim());
    meter(ui, pos2(x, rect.top() + 122.0), cw - 2.0 * PAD, frac * prog, accent);
    wrapped(ui, pos2(x, rect.top() + 138.0), crate::tr!("replay-variety-explain"), theme::regular(12.5), theme::text_dim(), cw - 2.0 * PAD);
    ui.painter().text(pos2(x, rect.bottom() - 20.0), Align2::LEFT_CENTER, like, theme::semibold(13.0), theme::text());
}

fn time_of_day(ui: &mut Ui, cw: f32, v: &TasteView, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(cw, CARD_H), None);
    card_title(ui, rect, crate::tr!("replay-card-time"), accent);
    let x = rect.left() + PAD;
    ui.painter().text(pos2(x, rect.top() + 80.0), Align2::LEFT_CENTER, &v.peak, theme::bold(48.0), theme::text());
    ui.painter().text(pos2(x, rect.top() + 114.0), Align2::LEFT_CENTER, crate::tr!("replay-clock-peak"), theme::regular(13.0), theme::text_dim());
    // One bar split in four, each part as long as its share of the listening.
    let bw = cw - 2.0 * PAD;
    let y = rect.top() + 134.0;
    let mut at = x;
    for (i, (_, _, f)) in v.parts.iter().enumerate() {
        let seg = bw * f * prog;
        if seg > 1.0 {
            let col = if i == v.busiest { accent } else { theme::with_alpha(accent, 0.35) };
            ui.painter().rect_filled(Rect::from_min_size(pos2(at, y), vec2((seg - 2.0).max(1.0), 10.0)), 4.0, col);
        }
        at += seg;
    }
    let col_w = bw / 4.0;
    for (i, (name, pct, _)) in v.parts.iter().enumerate() {
        let cx = x + col_w * i as f32;
        let ink = if i == v.busiest { theme::text() } else { theme::text_dim() };
        ui.painter().text(pos2(cx, rect.top() + 164.0), Align2::LEFT_CENTER, *name, theme::regular(12.0), theme::text_dim());
        ui.painter().text(pos2(cx, rect.top() + 184.0), Align2::LEFT_CENTER, pct, theme::semibold(14.0), ink);
    }
}

fn session(ui: &mut Ui, cw: f32, v: &TasteView, accent: Color32) {
    let rect = card(ui, vec2(cw, CARD_H), None);
    card_title(ui, rect, crate::tr!("replay-card-session"), accent);
    let Some((len, sub)) = &v.session else { return none(ui, rect, crate::tr!("replay-session-none")) };
    let x = rect.left() + PAD;
    ui.painter().text(pos2(x, rect.top() + 84.0), Align2::LEFT_CENTER, len, theme::bold(42.0), theme::text());
    wrapped(ui, pos2(x, rect.top() + 122.0), sub, theme::regular(14.0), theme::text_dim(), cw - 2.0 * PAD);
}

fn loyalty(ui: &mut Ui, cw: f32, v: &TasteView, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(cw, CARD_H), None);
    card_title(ui, rect, crate::tr!("replay-card-loyalty"), accent);
    if v.loyal.is_empty() {
        return none(ui, rect, crate::tr!("replay-loyalty-none"));
    }
    let x = rect.left() + PAD;
    for (i, r) in v.loyal.iter().enumerate() {
        let y = rect.top() + 56.0 + i as f32 * 50.0;
        let p = ui.painter().with_clip_rect(Rect::from_min_max(pos2(x, y), pos2(rect.right() - PAD - 100.0, y + 24.0)));
        p.text(pos2(x, y + 11.0), Align2::LEFT_CENTER, &r.title, theme::semibold(14.5), theme::text());
        ui.painter().text(pos2(rect.right() - PAD, y + 11.0), Align2::RIGHT_CENTER, &r.sub, theme::regular(12.5), theme::text_dim());
        meter(ui, pos2(x, y + 28.0), cw - 2.0 * PAD, r.frac * prog, theme::with_alpha(accent, if i == 0 { 1.0 } else { 0.6 }));
    }
}

fn obsessions(ui: &mut Ui, cw: f32, v: &TasteView, accent: Color32) {
    let rect = card(ui, vec2(cw, CARD_H), None);
    card_title(ui, rect, crate::tr!("replay-card-obsessions"), accent);
    if v.bursts.is_empty() {
        return none(ui, rect, crate::tr!("replay-obsessions-none"));
    }
    let x = rect.left() + PAD;
    for (i, r) in v.bursts.iter().enumerate() {
        let y = rect.top() + 56.0 + i as f32 * 50.0;
        let p = ui.painter().with_clip_rect(Rect::from_min_max(pos2(x, y), pos2(rect.right() - PAD, y + 46.0)));
        p.text(pos2(x, y + 11.0), Align2::LEFT_CENTER, &r.title, theme::semibold(14.5), theme::text());
        p.text(pos2(x, y + 31.0), Align2::LEFT_CENTER, &r.sub, theme::regular(12.5), theme::text_dim());
    }
}

fn change(ui: &mut Ui, cw: f32, v: &TasteView, accent: Color32) {
    let rect = card(ui, vec2(cw, CARD_H), None);
    card_title(ui, rect, crate::tr!("replay-card-change"), accent);
    if v.change.is_empty() {
        return none(ui, rect, crate::tr!("replay-change-none"));
    }
    let x = rect.left() + PAD;
    for (i, (label, text)) in v.change.iter().enumerate() {
        let y = rect.top() + 54.0 + i as f32 * 52.0;
        ui.painter().text(pos2(x, y + 7.0), Align2::LEFT_CENTER, label.to_uppercase(), theme::bold(11.0), theme::text_dim());
        let p = ui.painter().with_clip_rect(Rect::from_min_max(pos2(x, y + 14.0), pos2(rect.right() - PAD, y + 44.0)));
        p.text(pos2(x, y + 31.0), Align2::LEFT_CENTER, text, theme::semibold(16.0), theme::text());
    }
}

fn firsts(ui: &mut Ui, cw: f32, v: &TasteView, accent: Color32) {
    let rect = card(ui, vec2(cw, CARD_H), None);
    card_title(ui, rect, crate::tr!("replay-card-firsts"), accent);
    if v.firsts.is_empty() {
        return none(ui, rect, crate::tr!("replay-firsts-none"));
    }
    let x = rect.left() + PAD;
    for (i, (label, title, sub)) in v.firsts.iter().enumerate() {
        let y = rect.top() + 54.0 + i as f32 * 74.0;
        ui.painter().text(pos2(x, y + 7.0), Align2::LEFT_CENTER, label.to_uppercase(), theme::bold(11.0), theme::text_dim());
        let p = ui.painter().with_clip_rect(Rect::from_min_max(pos2(x, y + 14.0), pos2(rect.right() - PAD, y + 66.0)));
        p.text(pos2(x, y + 30.0), Align2::LEFT_CENTER, title, theme::semibold(16.0), theme::text());
        p.text(pos2(x, y + 52.0), Align2::LEFT_CENTER, sub, theme::regular(12.5), theme::text_dim());
    }
}

/// The identity banner: your archetype, big, with the other five beneath it.
pub fn banner(ui: &mut Ui, w: f32, a: Archetype, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(w, 214.0), Some(accent));
    let c = pos2(rect.right() - 120.0, rect.center().y);
    for (r, al) in [(120.0, 0.05), (84.0, 0.09), (50.0, 0.16)] {
        ui.painter().circle_filled(c, r * prog.max(0.01), theme::with_alpha(accent, al));
    }
    let x = rect.left() + 30.0;
    let p = ui.painter();
    p.text(pos2(x, rect.top() + 34.0), Align2::LEFT_CENTER, crate::tr!("replay-arch-label").to_uppercase(), theme::bold(12.0), accent);
    p.text(pos2(x, rect.top() + 80.0), Align2::LEFT_CENTER, arch_name(a), theme::bold(52.0), theme::text());
    wrapped(ui, pos2(x, rect.top() + 118.0), arch_line(a), theme::regular(15.0), theme::text(), (w - 60.0).min(520.0));
    if w >= 640.0 {
        let mut cx = x;
        for b in ARCHETYPES {
            let g = ui.painter().layout_no_wrap(arch_name(b).to_owned(), theme::semibold(12.0), theme::text_dim());
            let chip = Rect::from_min_size(pos2(cx, rect.bottom() - 40.0), vec2(g.size().x + 22.0, 24.0));
            let on = b == a;
            ui.painter().rect_filled(chip, 12.0, if on { accent } else { theme::glass(0.08) });
            let ink = if on { theme::on_fill(accent) } else { theme::text_dim() };
            ui.painter().galley(pos2(chip.left() + 11.0, chip.center().y - g.size().y / 2.0), g, ink);
            cx = chip.right() + 8.0;
        }
    }
}

/// The page's last word: the archetype again, a one-line summary, and your top three
/// artists' pictures overlapping at the side.
pub fn closing(ui: &mut Ui, w: f32, a: Archetype, summary: &str, artists: &[ArtistCard], accent: Color32, prog: f32) {
    let rect = card(ui, vec2(w, 214.0), Some(accent));
    ui.painter().rect_filled(rect, theme::corner(20.0), theme::with_alpha(accent, 0.07));
    let x = rect.left() + 32.0;
    let room = if w >= 640.0 { w - 64.0 - 250.0 } else { w - 64.0 };
    let p = ui.painter();
    p.text(pos2(x, rect.top() + 50.0), Align2::LEFT_CENTER, crate::tr!("replay-closing-label").to_uppercase(), theme::bold(12.0), accent);
    p.text(pos2(x, rect.top() + 96.0), Align2::LEFT_CENTER, crate::tr!("replay-closing-you", name = arch_name(a)), theme::bold(34.0), theme::text());
    wrapped(ui, pos2(x, rect.top() + 130.0), summary, theme::regular(15.5), theme::text(), room);
    if w >= 640.0 {
        let d = 118.0;
        let base = pos2(rect.right() - 36.0 - d / 2.0, rect.center().y);
        for (i, art) in artists.iter().take(3).enumerate().rev() {
            let c = base - vec2(i as f32 * 62.0, 0.0);
            let dd = d - i as f32 * 14.0;
            ui.painter().circle_filled(c, dd / 2.0 + 4.0, theme::bg());
            circle_pic(ui, c, dd * prog.max(0.01), art, art.pic_url_big());
        }
    }
}

/// The tab: banner first, then the cards, two to a row.
pub fn tab(ui: &mut Ui, w: f32, v: &TasteView, accent: Color32, t: f64) {
    let gap = 12.0;
    let fade = |ui: &mut Ui, i: usize, body: &mut dyn FnMut(&mut Ui, f32)| {
        let p = enter(t, i);
        ui.scope(|ui| {
            ui.set_opacity(p);
            body(ui, p);
        });
    };
    fade(ui, 0, &mut |ui, p| banner(ui, w, v.archetype, accent, p));
    ui.add_space(gap);
    pair(ui, w, gap, |ui, cw, i| fade(ui, 1 + i, &mut |ui, p| if i == 0 { discovery(ui, cw, v, accent, p) } else { variety(ui, cw, v, accent, p) }));
    ui.add_space(gap);
    pair(ui, w, gap, |ui, cw, i| fade(ui, 3 + i, &mut |ui, p| if i == 0 { time_of_day(ui, cw, v, accent, p) } else { session(ui, cw, v, accent) }));
    ui.add_space(gap);
    pair(ui, w, gap, |ui, cw, i| fade(ui, 5 + i, &mut |ui, p| if i == 0 { loyalty(ui, cw, v, accent, p) } else { obsessions(ui, cw, v, accent) }));
    ui.add_space(gap);
    pair(ui, w, gap, |ui, cw, i| fade(ui, 7 + i, &mut |ui, _| if i == 0 { change(ui, cw, v, accent) } else { firsts(ui, cw, v, accent) }));
}
