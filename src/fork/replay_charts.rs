//! Replay's infographics, drawn with egui's painter: the timeline bars, the top-artist
//! donut, the hour-of-day clock, the weekday x hour heatmap, the streak strip and the three
//! "fact" cards. Each has a plain data half (built once, on the worker thread, with its
//! texts) and a drawing half that only paints, so a frame allocates next to nothing.
//! `prog` is the entrance (0 to 1); the charts grow with it.

use egui::{Align2, Color32, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use super::insights::{self, Bar, Insights};
use super::replay_ui::duration_text;
use crate::theme;

const PAD: f32 = 22.0;

pub fn weekday_short(i: usize) -> &'static str {
    match i {
        0 => crate::tr!("replay-wd-mon"),
        1 => crate::tr!("replay-wd-tue"),
        2 => crate::tr!("replay-wd-wed"),
        3 => crate::tr!("replay-wd-thu"),
        4 => crate::tr!("replay-wd-fri"),
        5 => crate::tr!("replay-wd-sat"),
        _ => crate::tr!("replay-wd-sun"),
    }
}

pub fn month_short(m: u32) -> &'static str {
    match m {
        1 => crate::tr!("replay-mo-1"),
        2 => crate::tr!("replay-mo-2"),
        3 => crate::tr!("replay-mo-3"),
        4 => crate::tr!("replay-mo-4"),
        5 => crate::tr!("replay-mo-5"),
        6 => crate::tr!("replay-mo-6"),
        7 => crate::tr!("replay-mo-7"),
        8 => crate::tr!("replay-mo-8"),
        9 => crate::tr!("replay-mo-9"),
        10 => crate::tr!("replay-mo-10"),
        11 => crate::tr!("replay-mo-11"),
        _ => crate::tr!("replay-mo-12"),
    }
}

/// "Mar 2".
pub fn date_text(day: i64) -> String {
    let (m, d) = insights::month_day(day);
    crate::tr!("replay-date", month = month_short(m), day = d)
}

/// An entrance: how far along (0 to 1, eased) the `i`-th block of the page is, `t` being
/// seconds since the page was shown. Blocks follow one another 70 ms apart.
pub fn enter(t: f64, i: usize) -> f32 {
    theme::ease_out(((t - 0.07 * i as f64) / 0.5) as f32)
}

/// A rounded surface the size of `size`; the caller paints its contents on top.
pub fn card(ui: &mut Ui, size: egui::Vec2, tint: Option<Color32>) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let r = theme::corner(20.0);
    ui.painter().rect_filled(rect, r, theme::glass_panel(0.06));
    if let Some(t) = tint {
        ui.painter().rect_filled(rect, r, theme::with_alpha(t, 0.13));
    }
    rect
}

/// The small caps heading of a card.
pub fn card_title(ui: &Ui, rect: Rect, text: &str, accent: Color32) {
    ui.painter().text(pos2(rect.left() + PAD, rect.top() + 26.0), Align2::LEFT_CENTER, text.to_uppercase(), theme::bold(12.0), accent);
}

/// Two cards side by side when the page is wide, one on top of the other when it isn't.
pub fn pair(ui: &mut Ui, w: f32, gap: f32, mut draw: impl FnMut(&mut Ui, f32, usize)) {
    if w >= 700.0 {
        let cw = (w - gap) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            draw(ui, cw, 0);
            draw(ui, cw, 1);
        });
    } else {
        draw(ui, w, 0);
        ui.add_space(gap);
        draw(ui, w, 1);
    }
}

// ------------------------------------------------------------------ timeline bars

pub struct BarsView {
    pub fracs: Vec<f32>,
    pub axis: Vec<(usize, String)>,
    /// The tallest bar and what it holds, as "3 h 5 min".
    pub peak: Option<(usize, String)>,
    pub weekly: bool,
}

impl BarsView {
    pub fn build(bars: &[Bar], weekly: bool) -> Self {
        let max = bars.iter().map(|b| b.secs).max().unwrap_or(0);
        let fracs = bars.iter().map(|b| if max == 0 { 0.0 } else { b.secs as f32 / max as f32 }).collect();
        let n = bars.len();
        let step = if n <= 8 { 1 } else { (n / 6).max(1) };
        let axis = (0..n)
            .step_by(step)
            .map(|i| (i, if n <= 8 { weekday_short(insights::weekday_of(bars[i].day)).to_owned() } else { date_text(bars[i].day) }))
            .collect();
        let peak = bars.iter().enumerate().filter(|(_, b)| b.secs > 0 && b.secs == max).next_back().map(|(i, b)| (i, duration_text(b.secs)));
        Self { fracs, axis, peak, weekly }
    }
}

pub fn bars(ui: &mut Ui, w: f32, v: &BarsView, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(w, 232.0), None);
    card_title(ui, rect, if v.weekly { crate::tr!("replay-chart-weeks") } else { crate::tr!("replay-chart-days") }, accent);
    let n = v.fracs.len();
    if n == 0 {
        return;
    }
    let plot = Rect::from_min_max(pos2(rect.left() + PAD, rect.top() + 70.0), pos2(rect.right() - PAD, rect.bottom() - 34.0));
    let slot = plot.width() / n as f32;
    let bw = (slot * 0.68).clamp(2.0, 38.0);
    let p = ui.painter();
    let peak_i = v.peak.as_ref().map(|x| x.0);
    for (i, f) in v.fracs.iter().enumerate() {
        let cx = plot.left() + slot * (i as f32 + 0.5);
        let grow = theme::ease_out(prog * 1.5 - 0.5 * i as f32 / n as f32);
        let h = if *f > 0.0 { (plot.height() * f * grow).max(4.0) } else { 2.0 };
        let r = Rect::from_min_max(pos2(cx - bw / 2.0, plot.bottom() - h), pos2(cx + bw / 2.0, plot.bottom()));
        let col = if *f == 0.0 {
            theme::glass_panel(0.10)
        } else if Some(i) == peak_i {
            accent
        } else {
            theme::with_alpha(accent, 0.5)
        };
        p.rect_filled(r, (bw * 0.3).min(7.0), col);
    }
    for (i, text) in &v.axis {
        let cx = plot.left() + slot * (*i as f32 + 0.5);
        p.text(pos2(cx, plot.bottom() + 17.0), Align2::CENTER_CENTER, text, theme::regular(11.5), theme::text_dim());
    }
    if let Some((i, text)) = &v.peak {
        let cx = (plot.left() + slot * (*i as f32 + 0.5)).clamp(plot.left() + 36.0, plot.right() - 36.0);
        let top = plot.bottom() - plot.height() * v.fracs[*i] * theme::ease_out(prog * 1.5 - 0.5 * *i as f32 / n as f32);
        p.text(pos2(cx, top - 11.0), Align2::CENTER_CENTER, text, theme::semibold(12.5), theme::text());
    }
}

// ------------------------------------------------------------------ donut

pub struct SliceView {
    pub name: String,
    pub frac: f32,
    pub pct: String,
    pub other: bool,
}

pub struct DonutView {
    pub slices: Vec<SliceView>,
}

impl DonutView {
    pub fn build(ins: &Insights) -> Self {
        let total: u64 = ins.donut.iter().map(|s| s.secs).sum();
        let slices = ins
            .donut
            .iter()
            .map(|s| {
                let frac = if total == 0 { 0.0 } else { s.secs as f32 / total as f32 };
                SliceView { name: s.name.clone(), frac, pct: format!("{}%", (frac * 100.0).round() as u32), other: s.other }
            })
            .collect();
        Self { slices }
    }
}

/// The colour of the `i`-th donut slice: the accent first, then its hue turned a step each.
pub fn slice_color(accent: Color32, i: usize) -> Color32 {
    if i == 0 {
        return accent;
    }
    let h = egui::ecolor::Hsva::from(accent);
    let c = egui::ecolor::Hsva::new((h.h + 0.085 * i as f32).fract(), h.s.clamp(0.4, 0.8), h.v.clamp(0.75, 0.95), 1.0).to_srgb();
    Color32::from_rgb(c[0], c[1], c[2])
}

/// The point at radius `r` and `a` radians clockwise from straight up.
fn polar(c: egui::Pos2, r: f32, a: f32) -> egui::Pos2 {
    c + vec2(r * a.sin(), -r * a.cos())
}

fn arc(c: egui::Pos2, r: f32, a0: f32, a1: f32) -> Vec<egui::Pos2> {
    let n = (((a1 - a0).abs() / 0.045).ceil() as usize).max(2);
    (0..=n).map(|i| polar(c, r, a0 + (a1 - a0) * i as f32 / n as f32)).collect()
}

pub fn donut(ui: &mut Ui, w: f32, v: &DonutView, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(w, 292.0), None);
    card_title(ui, rect, crate::tr!("replay-chart-donut"), accent);
    let c = pos2(rect.left() + PAD + 96.0, rect.center().y + 14.0);
    let (r, thick) = (82.0, 24.0);
    let p = ui.painter();
    p.circle_stroke(c, r, Stroke::new(thick, theme::glass_panel(0.07)));
    let sweep = std::f32::consts::TAU * prog;
    let mut a = 0.0_f32;
    for (i, s) in v.slices.iter().enumerate() {
        let span = s.frac * std::f32::consts::TAU;
        let (from, to) = (a + 0.012, (a + span - 0.012).min(sweep));
        if to > from {
            let col = if s.other { theme::glass(0.28) } else { slice_color(accent, i) };
            p.add(Shape::line(arc(c, r, from, to), Stroke::new(thick, col)));
        }
        a += span;
    }
    if let Some(top) = v.slices.first().filter(|s| !s.other) {
        p.text(c + vec2(0.0, -8.0), Align2::CENTER_CENTER, &top.pct, theme::bold(30.0), theme::text());
        let clip = p.with_clip_rect(Rect::from_center_size(c + vec2(0.0, 18.0), vec2(96.0, 20.0)));
        clip.text(c + vec2(0.0, 18.0), Align2::CENTER_CENTER, &top.name, theme::regular(12.5), theme::text_dim());
    }
    let x0 = c.x + r + thick / 2.0 + 26.0;
    let row_h = 30.0;
    let y0 = c.y - row_h * v.slices.len() as f32 / 2.0 + row_h / 2.0;
    for (i, s) in v.slices.iter().enumerate() {
        let y = y0 + row_h * i as f32;
        let col = if s.other { theme::glass(0.28) } else { slice_color(accent, i) };
        p.circle_filled(pos2(x0 + 5.0, y), 5.0, col);
        let name = if s.other { crate::tr!("replay-others") } else { s.name.as_str() };
        let clip = p.with_clip_rect(Rect::from_min_max(pos2(x0 + 18.0, y - 12.0), pos2(rect.right() - PAD - 40.0, y + 12.0)));
        clip.text(pos2(x0 + 18.0, y), Align2::LEFT_CENTER, name, theme::semibold(13.5), theme::text());
        p.text(pos2(rect.right() - PAD, y), Align2::RIGHT_CENTER, &s.pct, theme::regular(13.0), theme::text_dim());
    }
}

// ------------------------------------------------------------------ clock

pub struct ClockView {
    pub fracs: [f32; 24],
    pub peak: usize,
    pub peak_text: String,
}

impl ClockView {
    pub fn build(ins: &Insights) -> Self {
        let max = ins.clock.iter().copied().max().unwrap_or(0);
        let mut fracs = [0.0; 24];
        for (f, s) in fracs.iter_mut().zip(ins.clock) {
            *f = if max == 0 { 0.0 } else { s as f32 / max as f32 };
        }
        Self { fracs, peak: ins.taste.peak_hour, peak_text: format!("{:02}:00", ins.taste.peak_hour) }
    }
}

pub fn clock(ui: &mut Ui, w: f32, v: &ClockView, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(w, 292.0), None);
    card_title(ui, rect, crate::tr!("replay-chart-clock"), accent);
    let c = pos2(rect.center().x, rect.center().y + 16.0);
    let (r0, rmax) = (42.0, 100.0);
    let p = ui.painter();
    p.circle_stroke(c, r0 - 2.0, Stroke::new(1.0, theme::glass_panel(0.08)));
    let step = std::f32::consts::TAU / 24.0;
    for (h, f) in v.fracs.iter().enumerate() {
        let mid = (h as f32 + 0.5) * step;
        let half = step * 0.4;
        let grow = theme::ease_out(prog * 1.5 - 0.5 * h as f32 / 24.0);
        let r1 = r0 + 5.0 + f * grow * (rmax - r0 - 5.0);
        let (a, b) = (mid - half, mid + half);
        let col = if *f == 0.0 {
            theme::glass_panel(0.10)
        } else if h == v.peak {
            accent
        } else {
            theme::with_alpha(accent, 0.30 + 0.5 * f)
        };
        p.add(Shape::convex_polygon(vec![polar(c, r0, a), polar(c, r1, a), polar(c, r1, b), polar(c, r0, b)], col, Stroke::NONE));
    }
    for (h, label) in [(0, "00"), (6, "06"), (12, "12"), (18, "18")] {
        let mid = (h as f32 + 0.5) * step;
        p.text(polar(c, rmax + 17.0, mid), Align2::CENTER_CENTER, label, theme::regular(11.5), theme::text_dim());
    }
    p.text(c + vec2(0.0, -6.0), Align2::CENTER_CENTER, &v.peak_text, theme::bold(19.0), theme::text());
    p.text(c + vec2(0.0, 13.0), Align2::CENTER_CENTER, crate::tr!("replay-clock-peak"), theme::regular(11.5), theme::text_dim());
}

// ------------------------------------------------------------------ heatmap

pub struct HeatView {
    pub fracs: [[f32; 24]; 7],
}

impl HeatView {
    pub fn build(ins: &Insights) -> Self {
        let max = ins.heat.iter().flatten().copied().max().unwrap_or(0);
        let mut fracs = [[0.0; 24]; 7];
        for (row, src) in fracs.iter_mut().zip(&ins.heat) {
            for (f, s) in row.iter_mut().zip(src) {
                // Square-rooted, so a quiet hour is still visible beside a busy one.
                *f = if max == 0 { 0.0 } else { (*s as f32 / max as f32).sqrt() };
            }
        }
        Self { fracs }
    }
}

pub fn heat(ui: &mut Ui, w: f32, v: &HeatView, accent: Color32, prog: f32) {
    let rect = card(ui, vec2(w, 280.0), None);
    card_title(ui, rect, crate::tr!("replay-chart-heat"), accent);
    let x0 = rect.left() + PAD + 38.0;
    let cw = (rect.right() - PAD - x0) / 24.0;
    let (ch, gap) = (23.0, 3.0);
    let y0 = rect.top() + 56.0;
    let p = ui.painter();
    for (d, row) in v.fracs.iter().enumerate() {
        let y = y0 + d as f32 * (ch + gap);
        p.text(pos2(rect.left() + PAD, y + ch / 2.0), Align2::LEFT_CENTER, weekday_short(d), theme::regular(12.0), theme::text_dim());
        for (h, f) in row.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(x0 + h as f32 * cw, y), vec2((cw - gap).max(1.0), ch));
            let a = theme::ease_out(prog * 1.6 - 0.6 * h as f32 / 24.0);
            let col = if *f == 0.0 { theme::glass_panel(0.05) } else { theme::with_alpha(accent, (0.16 + 0.84 * f) * a) };
            p.rect_filled(cell, 6.0, col);
        }
    }
    let ay = y0 + 7.0 * (ch + gap) + 8.0;
    for (h, label) in [(0, "0"), (3, "3"), (6, "6"), (9, "9"), (12, "12"), (15, "15"), (18, "18"), (21, "21")] {
        p.text(pos2(x0 + h as f32 * cw + (cw - gap) / 2.0, ay), Align2::CENTER_CENTER, label, theme::regular(11.0), theme::text_dim());
    }
}

// ------------------------------------------------------------------ streaks and facts

pub struct StreakCell {
    pub big: String,
    pub unit: String,
    pub label: &'static str,
    pub sub: String,
}

pub struct StreakView {
    pub cells: [StreakCell; 3],
    /// Days listened over days in the period.
    pub active: f32,
}

impl StreakView {
    pub fn build(ins: &Insights) -> Self {
        let s = &ins.streaks;
        let best_sub = if s.best > 0 { crate::tr!("replay-streak-ended", date = date_text(s.best_end)) } else { String::new() };
        Self {
            cells: [
                StreakCell { big: s.current.to_string(), unit: crate::tr!("replay-unit-days").to_owned(), label: crate::tr!("replay-streak-now"), sub: if s.current > 1 { crate::tr!("replay-streak-now-hot") } else { crate::tr!("replay-streak-now-cold") }.to_owned() },
                StreakCell { big: s.best.to_string(), unit: crate::tr!("replay-unit-days").to_owned(), label: crate::tr!("replay-streak-best"), sub: best_sub },
                StreakCell { big: s.active_days.to_string(), unit: crate::tr!("replay-streak-of", days = s.span_days), label: crate::tr!("replay-streak-active"), sub: String::new() },
            ],
            active: if s.span_days == 0 { 0.0 } else { (s.active_days as f32 / s.span_days as f32).min(1.0) },
        }
    }
}

pub fn streaks(ui: &mut Ui, w: f32, v: &StreakView, accent: Color32, prog: f32) {
    let narrow = w < 640.0;
    let rect = card(ui, vec2(w, if narrow { 330.0 } else { 132.0 }), None);
    let n = v.cells.len() as f32;
    for (i, cell) in v.cells.iter().enumerate() {
        let (x, y, cw) = if narrow { (rect.left() + PAD, rect.top() + 14.0 + i as f32 * 104.0, w - 2.0 * PAD) } else { (rect.left() + PAD + i as f32 * (w - 2.0 * PAD) / n, rect.top() + 20.0, (w - 2.0 * PAD) / n - 14.0) };
        let p = ui.painter();
        p.text(pos2(x, y + 8.0), Align2::LEFT_CENTER, cell.label.to_uppercase(), theme::bold(11.5), accent);
        let big = p.layout_no_wrap(cell.big.clone(), theme::bold(44.0), theme::text());
        let bw = big.size().x;
        p.galley(pos2(x, y + 22.0), big, theme::text());
        p.text(pos2(x + bw + 8.0, y + 60.0), Align2::LEFT_CENTER, &cell.unit, theme::semibold(14.0), theme::text_dim());
        let clip = p.with_clip_rect(Rect::from_min_size(pos2(x, y + 74.0), vec2(cw, 20.0)));
        clip.text(pos2(x, y + 84.0), Align2::LEFT_CENTER, &cell.sub, theme::regular(12.5), theme::text_dim());
        if i == 2 {
            let bar = Rect::from_min_size(pos2(x, y + 98.0), vec2(cw.min(220.0), 6.0));
            p.rect_filled(bar, 3.0, theme::glass_panel(0.10));
            p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * v.active * prog, 6.0)), 3.0, accent);
        }
        if !narrow && i > 0 {
            let lx = x - 16.0;
            p.line_segment([pos2(lx, rect.top() + 24.0), pos2(lx, rect.bottom() - 24.0)], Stroke::new(1.0, theme::glass_panel(0.08)));
        }
    }
}

pub struct Fact {
    pub label: &'static str,
    pub big: String,
    pub sub: String,
}

pub fn facts(ui: &mut Ui, w: f32, facts: &[Fact], accent: Color32, prog: f32) {
    if facts.is_empty() {
        return;
    }
    let gap = 12.0;
    let narrow = w < 640.0;
    let n = facts.len() as f32;
    let cw = if narrow { w } else { (w - gap * (n - 1.0)) / n };
    let draw = |ui: &mut Ui, f: &Fact| {
        let rect = card(ui, vec2(cw, 118.0), Some(accent));
        let p = ui.painter().with_clip_rect(rect.shrink2(vec2(PAD - 4.0, 0.0)));
        p.text(pos2(rect.left() + PAD, rect.top() + 26.0), Align2::LEFT_CENTER, f.label.to_uppercase(), theme::bold(11.5), accent);
        let col = theme::with_alpha(theme::text(), prog);
        p.text(pos2(rect.left() + PAD, rect.top() + 62.0), Align2::LEFT_CENTER, &f.big, theme::bold(26.0), col);
        p.text(pos2(rect.left() + PAD, rect.top() + 92.0), Align2::LEFT_CENTER, &f.sub, theme::regular(12.5), theme::text_dim());
    };
    if narrow {
        for (i, f) in facts.iter().enumerate() {
            if i > 0 {
                ui.add_space(gap);
            }
            draw(ui, f);
        }
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            for f in facts {
                draw(ui, f);
            }
        });
    }
}
