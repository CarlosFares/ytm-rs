//! Replay's deeper numbers, all from the local listening log: when you listen (clock,
//! heatmap), how it runs over time, streaks, the share each artist has, and "your taste"
//! (discovery, variety, loyalty, bursts, time-of-day personality, firsts, sessions, change).
//! Pure: times are shifted by a `tz` closure (seconds east of UTC at that moment), so the
//! tests don't depend on the machine's zone.

use std::collections::{HashMap, HashSet};

use super::listen_log::{MIN_SECS, Period, Record, civil_from_days};

pub const DAY: u64 = 86_400;
/// Silence longer than this ends a listening session.
const SESSION_GAP: u64 = 20 * 60;
/// Most weekly bars drawn.
const MAX_WEEKS: i64 = 78;
/// A burst: this many plays of one song within [`BURST_DAYS`] days.
pub const BURST_MIN: u32 = 4;
const BURST_DAYS: i64 = 3;
/// Archetype thresholds (see docs in `Archetype::pick`).
const LOYAL_SHARE: u64 = 35;
const LOYAL_VARIETY: u32 = 35;
const DIVER_PLAYS: u32 = 8;
const EXPLORER_NEW: u32 = 50;
const EXPLORER_VARIETY: u32 = 80;
const PART_SHARE: u64 = 40;

/// Seconds east of UTC at a unix time.
pub type Tz<'a> = &'a dyn Fn(u64) -> i64;

/// The machine's zone at `ts` (UTC where it can't be known).
#[cfg(unix)]
pub fn local_offset(ts: u64) -> i64 {
    // SAFETY: localtime_r fills the out-parameter from a valid time_t.
    unsafe {
        let t = ts as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() { 0 } else { tm.tm_gmtoff as i64 }
    }
}

#[cfg(not(unix))]
pub fn local_offset(_ts: u64) -> i64 {
    0
}

/// The local day (days since 1970-01-01) of a unix time.
pub fn day_of(ts: u64, tz: Tz) -> i64 {
    (ts as i64 + tz(ts)).div_euclid(DAY as i64)
}

fn hour_of(ts: u64, tz: Tz) -> usize {
    ((ts as i64 + tz(ts)).rem_euclid(DAY as i64) / 3600) as usize
}

/// Monday = 0. 1970-01-01 was a Thursday.
pub fn weekday_of(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// Weeks run Monday to Sunday: the number of the week a day is in.
fn week_of(day: i64) -> i64 {
    (day + 3).div_euclid(7)
}

/// (month 1..=12, day of month) of a local day.
pub fn month_day(day: i64) -> (u32, u32) {
    let (_, m, d) = civil_from_days(day);
    (m, d)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Morning,
    Afternoon,
    Evening,
    Night,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Morning, Part::Afternoon, Part::Evening, Part::Night];

    /// 05-12, 12-17, 17-22, 22-05.
    pub fn of_hour(h: usize) -> Part {
        match h {
            5..=11 => Part::Morning,
            12..=16 => Part::Afternoon,
            17..=21 => Part::Evening,
            _ => Part::Night,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Archetype {
    Loyalist,
    DeepDiver,
    Explorer,
    NightOwl,
    EarlyBird,
    Regular,
}

impl Archetype {
    /// By the first that holds, from real numbers only: a top artist with >= 35% of the
    /// time (or variety under 35) is a Loyalist; a song played 8+ times within 3 days a
    /// Deep Diver; half the artists new (or variety 80+) an Explorer; 40% of the time
    /// after 22:00 and before 05:00 a Night Owl, 40% before noon an Early Bird.
    pub fn pick(top_share: u64, variety: Option<u32>, burst: u32, new_pct: Option<u32>, parts: &[u64; 4]) -> Archetype {
        let total: u64 = parts.iter().sum();
        let share = |p: Part| if total == 0 { 0 } else { parts[p as usize] * 100 / total };
        if top_share >= LOYAL_SHARE || variety.is_some_and(|v| v < LOYAL_VARIETY) {
            Archetype::Loyalist
        } else if burst >= DIVER_PLAYS {
            Archetype::DeepDiver
        } else if new_pct.is_some_and(|n| n >= EXPLORER_NEW) || variety.is_some_and(|v| v >= EXPLORER_VARIETY) {
            Archetype::Explorer
        } else if share(Part::Night) >= PART_SHARE {
            Archetype::NightOwl
        } else if share(Part::Morning) >= PART_SHARE {
            Archetype::EarlyBird
        } else {
            Archetype::Regular
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    /// The first local day the bar covers (a Monday for weekly bars).
    pub day: i64,
    pub secs: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Streaks {
    /// Days in a row up to today (or yesterday: today may not have started yet).
    pub current: u32,
    pub best: u32,
    /// The last day of the best run.
    pub best_end: i64,
    /// Days of the period with any listening, and the period's length in days.
    pub active_days: u32,
    pub span_days: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub key: String,
    pub name: String,
    pub secs: u64,
    /// The rest of the artists, folded into one slice.
    pub other: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Discovery {
    pub new_artists: u32,
    pub artists: u32,
    pub new_songs: u32,
    pub songs: u32,
    /// The window began at the last 30 days (All time) rather than the period.
    pub recent: bool,
}

impl Discovery {
    pub fn pct(&self) -> u32 {
        (self.new_artists * 100).checked_div(self.artists).unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variety {
    /// 0 (one artist on repeat) to 100 (every artist equally).
    pub score: u32,
    /// The number of artists, equally loved, that would sound as varied.
    pub effective: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loyal {
    pub name: String,
    pub weeks: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Burst {
    pub title: String,
    pub artist: String,
    pub plays: u32,
    /// The first local day of the burst.
    pub day: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct First {
    pub title: String,
    pub artist: String,
    pub day: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub secs: u64,
    pub songs: u32,
    pub start: u64,
    pub day: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// The top artist of the 30 days that ended 30 days ago.
    pub month_ago: Option<String>,
    /// The artist that gained the most on the 30 days before, with at least 3 plays.
    pub rising: Option<String>,
    /// The artist that lost the most.
    pub fading: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Taste {
    pub discovery: Option<Discovery>,
    pub variety: Option<Variety>,
    pub loyal: Vec<Loyal>,
    /// Weeks the period touches, for "x of y weeks".
    pub weeks: u32,
    pub bursts: Vec<Burst>,
    /// Seconds in each [`Part`] of the day.
    pub parts: [u64; 4],
    pub peak_hour: usize,
    pub first_ever: Option<First>,
    pub first_period: Option<First>,
    pub session: Option<Session>,
    pub change: Change,
    pub archetype: Archetype,
}

impl Default for Taste {
    fn default() -> Self {
        Self {
            discovery: None,
            variety: None,
            loyal: Vec::new(),
            weeks: 0,
            bursts: Vec::new(),
            parts: [0; 4],
            peak_hour: 0,
            first_ever: None,
            first_period: None,
            session: None,
            change: Change::default(),
            archetype: Archetype::Regular,
        }
    }
}

/// The #1 song's story: when it was first heard and when it clicked (second play).
#[derive(Clone, Debug, PartialEq)]
pub struct TopSong {
    pub id: String,
    pub first_day: i64,
    pub clicked_day: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Insights {
    pub clock: [u64; 24],
    /// Monday first.
    pub heat: [[u64; 24]; 7],
    pub bars: Vec<Bar>,
    pub weekly: bool,
    pub streaks: Streaks,
    pub donut: Vec<Slice>,
    /// The listening of the stretch of the same length just before the period.
    pub prev_secs: Option<u64>,
    /// The day with the most listening, in the period.
    pub binge: Option<Bar>,
    pub top_song: Option<TopSong>,
    pub taste: Taste,
}

fn artist_key(a: &super::listen_log::Artist) -> String {
    a.id.clone().unwrap_or_else(|| a.name.to_lowercase())
}

/// Everything above for the log's records in `period` (as of `now`). `all` is the whole
/// log, in any order. Records under [`MIN_SECS`] are ignored.
pub fn compute(all: &[Record], period: Period, now: u64, tz: Tz) -> Insights {
    let since = period.since(now);
    let mut log: Vec<&Record> = all.iter().filter(|r| r.secs >= MIN_SECS).collect();
    log.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.id.cmp(&b.id)).then(a.secs.cmp(&b.secs)));
    let inp: Vec<&Record> = log.iter().copied().filter(|r| r.ts >= since).collect();
    let today = day_of(now, tz);
    let mut out = Insights::default();

    // The period's first day and length.
    let first_day = match period {
        Period::Week => today - 6,
        Period::Month => today - 29,
        Period::Year => day_of(since, &|_| 0),
        Period::All => inp.first().map_or(today, |r| day_of(r.ts, tz)),
    };
    let span = (today - first_day + 1).max(1);

    for r in &inp {
        let (h, wd) = (hour_of(r.ts, tz), weekday_of(day_of(r.ts, tz)));
        out.clock[h] += u64::from(r.secs);
        out.heat[wd][h] += u64::from(r.secs);
    }

    bars(&mut out, &inp, period, first_day, today, tz);
    streaks(&mut out, &log, &inp, today, span, tz);
    donut(&mut out, &inp);

    // The same stretch just before: the period's own length for a week or month, the
    // year before for a year, nothing for All time.
    let prev = match period {
        Period::Week | Period::Month => {
            let len = span as u64 * DAY;
            Some((since.saturating_sub(len), since))
        }
        Period::Year => Some((since.saturating_sub(366 * DAY), since)),
        Period::All => None,
    };
    out.prev_secs = prev.map(|(a, b)| log.iter().filter(|r| r.ts >= a && r.ts < b).map(|r| u64::from(r.secs)).sum());

    // Biggest day.
    let mut per_day: HashMap<i64, u64> = HashMap::new();
    for r in &inp {
        *per_day.entry(day_of(r.ts, tz)).or_default() += u64::from(r.secs);
    }
    out.binge = per_day.iter().map(|(&day, &secs)| Bar { day, secs }).max_by(|a, b| a.secs.cmp(&b.secs).then(b.day.cmp(&a.day)));

    out.taste = taste(&out, &log, &inp, period, now, first_day, today, tz);
    out.top_song = top_song(&log, &inp, tz);
    out
}

fn bars(out: &mut Insights, inp: &[&Record], period: Period, first_day: i64, today: i64, tz: Tz) {
    out.weekly = matches!(period, Period::Year | Period::All);
    if out.weekly {
        let last = week_of(today);
        let first = week_of(first_day).max(last - (MAX_WEEKS - 1));
        out.bars = (first..=last).map(|w| Bar { day: w * 7 - 3, secs: 0 }).collect();
        for r in inp {
            let i = week_of(day_of(r.ts, tz)) - first;
            if i >= 0
                && let Some(b) = out.bars.get_mut(i as usize)
            {
                b.secs += u64::from(r.secs);
            }
        }
    } else {
        out.bars = (first_day..=today).map(|day| Bar { day, secs: 0 }).collect();
        for r in inp {
            let i = day_of(r.ts, tz) - first_day;
            if i >= 0
                && let Some(b) = out.bars.get_mut(i as usize)
            {
                b.secs += u64::from(r.secs);
            }
        }
    }
}

fn streaks(out: &mut Insights, log: &[&Record], inp: &[&Record], today: i64, span: i64, tz: Tz) {
    let mut days: Vec<i64> = log.iter().map(|r| day_of(r.ts, tz)).collect();
    days.dedup();
    let (mut run, mut best, mut best_end) = (0u32, 0u32, 0i64);
    let mut prev = i64::MIN;
    for &d in &days {
        run = if d == prev + 1 { run + 1 } else { 1 };
        if run > best {
            (best, best_end) = (run, d);
        }
        prev = d;
    }
    // The run that ends at the last day, if that is today or yesterday.
    let current = if days.last().is_some_and(|&last| last >= today - 1) { run } else { 0 };
    let active: HashSet<i64> = inp.iter().map(|r| day_of(r.ts, tz)).collect();
    out.streaks = Streaks { current, best, best_end, active_days: active.len() as u32, span_days: span as u32 };
}

fn donut(out: &mut Insights, inp: &[&Record]) {
    // A song with two artists counts for both; the slices are shares of their sum.
    let mut by: HashMap<String, (String, u64)> = HashMap::new();
    for r in inp {
        for a in r.artists.iter().filter(|a| !a.name.is_empty()) {
            let e = by.entry(artist_key(a)).or_insert_with(|| (a.name.clone(), 0));
            e.1 += u64::from(r.secs);
        }
    }
    let mut v: Vec<(String, String, u64)> = by.into_iter().map(|(k, (n, s))| (k, n, s)).collect();
    v.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)).then_with(|| a.0.cmp(&b.0)));
    let rest: u64 = v.iter().skip(5).map(|x| x.2).sum();
    out.donut = v.into_iter().take(5).map(|(key, name, secs)| Slice { key, name, secs, other: false }).collect();
    if rest > 0 {
        out.donut.push(Slice { key: String::new(), name: String::new(), secs: rest, other: true });
    }
}

/// Artist -> seconds, over some records.
fn artist_secs(rs: impl Iterator<Item = (String, String, u64)>) -> HashMap<String, (String, u64)> {
    let mut m: HashMap<String, (String, u64)> = HashMap::new();
    for (k, n, s) in rs {
        m.entry(k).or_insert_with(|| (n, 0)).1 += s;
    }
    m
}

fn artist_rows<'a>(rs: impl Iterator<Item = &'a &'a Record>) -> impl Iterator<Item = (String, String, u64)> {
    rs.flat_map(|r| r.artists.iter().filter(|a| !a.name.is_empty()).map(move |a| (artist_key(a), a.name.clone(), u64::from(r.secs))))
}

fn top_of(m: &HashMap<String, (String, u64)>) -> Option<(String, String, u64)> {
    m.iter().map(|(k, (n, s))| (k.clone(), n.clone(), *s)).max_by(|a, b| a.2.cmp(&b.2).then_with(|| b.1.cmp(&a.1)).then_with(|| b.0.cmp(&a.0)))
}

#[allow(clippy::too_many_arguments)]
fn taste(out: &Insights, log: &[&Record], inp: &[&Record], period: Period, now: u64, first_day: i64, today: i64, tz: Tz) -> Taste {
    let mut t = Taste::default();
    let first_of = |r: &Record| First { title: r.title.clone(), artist: r.artists.first().map(|a| a.name.clone()).unwrap_or_default(), day: day_of(r.ts, tz) };
    t.first_ever = log.first().map(|r| first_of(r));
    t.first_period = inp.first().map(|r| first_of(r)).filter(|f| period != Period::All && Some(f) != t.first_ever.as_ref());

    // Discovery: what the window played that the log had never heard before it.
    let recent = period == Period::All;
    let win = if recent { now.saturating_sub(30 * DAY) } else { period.since(now) };
    if log.iter().any(|r| r.ts < win) {
        let (mut seen_a, mut seen_s) = (HashSet::new(), HashSet::new());
        for r in log.iter().filter(|r| r.ts < win) {
            seen_s.insert(r.id.as_str());
            seen_a.extend(r.artists.iter().map(artist_key));
        }
        let (mut a, mut s) = (HashSet::new(), HashSet::new());
        for r in log.iter().filter(|r| r.ts >= win) {
            s.insert(r.id.as_str());
            a.extend(r.artists.iter().filter(|x| !x.name.is_empty()).map(artist_key));
        }
        if !a.is_empty() {
            t.discovery = Some(Discovery {
                new_artists: a.iter().filter(|k| !seen_a.contains(*k)).count() as u32,
                artists: a.len() as u32,
                new_songs: s.iter().filter(|k| !seen_s.contains(*k)).count() as u32,
                songs: s.len() as u32,
                recent,
            });
        }
    }

    // Variety: how evenly the time spreads over artists (Pielou's evenness).
    let secs = artist_secs(artist_rows(inp.iter()));
    let total: f64 = secs.values().map(|v| v.1 as f64).sum();
    if secs.len() >= 2 && total > 0.0 {
        let h: f64 = secs.values().map(|v| v.1 as f64 / total).filter(|p| *p > 0.0).map(|p| -p * p.ln()).sum();
        t.variety = Some(Variety { score: ((100.0 * h / (secs.len() as f64).ln()).round() as u32).min(100), effective: h.exp().round() as u32 });
    }

    // Loyalty: the artists you came back to in the most different weeks.
    let mut weeks: HashMap<String, (String, HashSet<i64>, u64)> = HashMap::new();
    for r in inp {
        for a in r.artists.iter().filter(|a| !a.name.is_empty()) {
            let e = weeks.entry(artist_key(a)).or_insert_with(|| (a.name.clone(), HashSet::new(), 0));
            e.1.insert(week_of(day_of(r.ts, tz)));
            e.2 += u64::from(r.secs);
        }
    }
    let mut l: Vec<(String, u32, u64)> = weeks.into_values().map(|(n, w, s)| (n, w.len() as u32, s)).collect();
    l.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then_with(|| a.0.cmp(&b.0)));
    t.loyal = l.into_iter().take(3).map(|(name, weeks, _)| Loyal { name, weeks }).collect();
    t.weeks = (week_of(today) - week_of(first_day) + 1).max(1) as u32;

    // Obsessions: the most plays of one song inside three days.
    let mut plays: HashMap<&str, Vec<i64>> = HashMap::new();
    let mut names: HashMap<&str, (&str, String)> = HashMap::new();
    for r in inp.iter().filter(|r| r.is_play()) {
        plays.entry(r.id.as_str()).or_default().push(day_of(r.ts, tz));
        names.entry(r.id.as_str()).or_insert_with(|| (r.title.as_str(), r.artists.first().map(|a| a.name.clone()).unwrap_or_default()));
    }
    let mut bursts: Vec<Burst> = Vec::new();
    for (id, days) in plays.iter_mut() {
        days.sort_unstable();
        let (mut best, mut at, mut lo) = (0u32, 0i64, 0usize);
        for hi in 0..days.len() {
            while days[hi] - days[lo] >= BURST_DAYS {
                lo += 1;
            }
            let n = (hi - lo + 1) as u32;
            if n > best {
                (best, at) = (n, days[lo]);
            }
        }
        if best >= BURST_MIN {
            let (title, artist) = &names[id];
            bursts.push(Burst { title: (*title).to_owned(), artist: artist.clone(), plays: best, day: at });
        }
    }
    bursts.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.day.cmp(&a.day)).then_with(|| a.title.cmp(&b.title)));
    bursts.truncate(3);
    t.bursts = bursts;

    // Time of day.
    for (h, s) in out.clock.iter().enumerate() {
        t.parts[Part::of_hour(h) as usize] += s;
    }
    t.peak_hour = out.clock.iter().enumerate().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0))).map_or(0, |x| x.0);

    // The longest session: plays with no gap over 20 minutes between them.
    let (mut start, mut end, mut secs_sum, mut n) = (0u64, 0u64, 0u64, 0u32);
    let mut best: Option<Session> = None;
    let close = |start: u64, secs_sum: u64, n: u32, best: &mut Option<Session>| {
        if n > 0 && best.as_ref().is_none_or(|b| secs_sum > b.secs) {
            *best = Some(Session { secs: secs_sum, songs: n, start, day: day_of(start, tz) });
        }
    };
    for r in inp {
        if n > 0 && r.ts > end + SESSION_GAP {
            close(start, secs_sum, n, &mut best);
            (secs_sum, n) = (0, 0);
        }
        if n == 0 {
            start = r.ts;
            end = r.ts;
        }
        end = end.max(r.ts + u64::from(r.secs));
        secs_sum += u64::from(r.secs);
        n += 1;
    }
    close(start, secs_sum, n, &mut best);
    t.session = best;

    // Change: the last 30 days against the 30 before.
    let (d30, d60) = (now.saturating_sub(30 * DAY), now.saturating_sub(60 * DAY));
    let recent_rs: Vec<&&Record> = log.iter().filter(|r| r.ts >= d30).collect();
    let before_rs: Vec<&&Record> = log.iter().filter(|r| r.ts >= d60 && r.ts < d30).collect();
    let ago = artist_secs(artist_rows(before_rs.iter().copied()));
    let nowm = artist_secs(artist_rows(recent_rs.iter().copied()));
    t.change.month_ago = top_of(&ago).map(|x| x.1);
    let mut plays_now: HashMap<String, u32> = HashMap::new();
    for r in recent_rs.iter().filter(|r| r.is_play()) {
        for a in r.artists.iter().filter(|a| !a.name.is_empty()) {
            *plays_now.entry(artist_key(a)).or_default() += 1;
        }
    }
    let delta = |k: &String, n: &str| (nowm.get(k).map_or(0, |v| v.1) as i64 - ago.get(k).map_or(0, |v| v.1) as i64, n.to_owned());
    let keys: HashSet<&String> = nowm.keys().chain(ago.keys()).collect();
    let mut ds: Vec<(i64, String, String)> = keys
        .into_iter()
        .map(|k| {
            let name = nowm.get(k).or(ago.get(k)).map(|v| v.0.clone()).unwrap_or_default();
            let (d, n) = delta(k, &name);
            (d, n, k.clone())
        })
        .collect();
    ds.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    t.change.rising = ds.iter().find(|d| d.0 > 0 && plays_now.get(&d.2).copied().unwrap_or(0) >= 3).map(|d| d.1.clone());
    t.change.fading = ds.iter().rev().find(|d| d.0 < 0 && ago.get(&d.2).is_some_and(|v| v.1 >= 600)).map(|d| d.1.clone());

    let top_share = out.donut.first().filter(|s| !s.other).map_or(0, |s| {
        let sum: u64 = out.donut.iter().map(|d| d.secs).sum();
        (s.secs * 100).checked_div(sum).unwrap_or(0)
    });
    let new_pct = t.discovery.as_ref().map(Discovery::pct);
    t.archetype = Archetype::pick(top_share, t.variety.as_ref().map(|v| v.score), t.bursts.first().map_or(0, |b| b.plays), new_pct, &t.parts);
    t
}

/// When the period's most played song was first heard (ever) and when it clicked.
fn top_song(log: &[&Record], inp: &[&Record], tz: Tz) -> Option<TopSong> {
    let mut plays: HashMap<&str, (u32, u64)> = HashMap::new();
    for r in inp {
        let e = plays.entry(r.id.as_str()).or_default();
        e.0 += u32::from(r.is_play());
        e.1 += u64::from(r.secs);
    }
    let (id, _) = plays.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))?;
    let mine: Vec<&&Record> = log.iter().filter(|r| r.id == id).collect();
    let first_day = day_of(mine.first()?.ts, tz);
    let clicked_day = mine.iter().filter(|r| r.is_play()).nth(1).map(|r| day_of(r.ts, tz));
    Some(TopSong { id: id.to_owned(), first_day, clicked_day })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fork::listen_log::Artist;

    /// 2026-12-14 12:00 UTC, a Monday.
    const NOW: u64 = 1_797_249_600;
    const UTC: &dyn Fn(u64) -> i64 = &|_| 0;

    fn rec(ts: u64, id: &str, artist: &str, secs: u32) -> Record {
        Record { ts, id: id.into(), title: format!("T-{id}"), artists: vec![Artist { name: artist.into(), id: None }], album: None, album_id: None, secs, dur: 200, thumb: None }
    }

    fn at(days_ago: u64, hour: u64) -> u64 {
        NOW - 12 * 3600 - days_ago * DAY + hour * 3600
    }

    #[test]
    fn weekdays_and_weeks() {
        let today = day_of(NOW, UTC);
        assert_eq!(weekday_of(today), 0, "2026-12-14 is a Monday");
        assert_eq!(weekday_of(0), 3, "1970-01-01 was a Thursday");
        assert_eq!(week_of(today), week_of(today + 6));
        assert_ne!(week_of(today), week_of(today + 7));
        assert_eq!(month_day(today), (12, 14));
    }

    #[test]
    fn clock_and_heatmap_use_local_time() {
        let rs = vec![rec(at(0, 9), "a", "X", 100), rec(at(0, 9) + 60, "b", "X", 50), rec(at(1, 23), "c", "X", 30)];
        let i = compute(&rs, Period::Week, NOW, UTC);
        assert_eq!(i.clock[9], 150);
        assert_eq!(i.clock[23], 30);
        assert_eq!(i.heat[0][9], 150, "Monday");
        assert_eq!(i.heat[6][23], 30, "Sunday night");
        // Five hours west: 09:00 UTC is 04:00, and 23:00 Sunday is 18:00 Sunday.
        let west: &dyn Fn(u64) -> i64 = &|_| -5 * 3600;
        let i = compute(&rs, Period::Week, NOW, west);
        assert_eq!((i.clock[4], i.clock[18]), (150, 30));
        // 23:00 UTC plus 3 h is 02:00 the next day.
        let east: &dyn Fn(u64) -> i64 = &|_| 3 * 3600;
        let i = compute(&rs, Period::Week, NOW, east);
        assert_eq!(i.heat[0][2], 30, "Sunday 23:00 UTC is Monday 02:00");
    }

    #[test]
    fn week_and_month_have_a_bar_per_day_and_sums_match() {
        let rs = vec![rec(at(0, 9), "a", "X", 100), rec(at(3, 9), "b", "X", 50), rec(at(20, 9), "c", "X", 70)];
        let w = compute(&rs, Period::Week, NOW, UTC);
        assert_eq!(w.bars.len(), 7);
        assert!(!w.weekly);
        assert_eq!(w.bars[6].secs, 100);
        assert_eq!(w.bars[3].secs, 50);
        assert_eq!(w.bars.iter().map(|b| b.secs).sum::<u64>(), 150);
        let m = compute(&rs, Period::Month, NOW, UTC);
        assert_eq!(m.bars.len(), 30);
        assert_eq!(m.bars.iter().map(|b| b.secs).sum::<u64>(), 220);
    }

    #[test]
    fn year_and_all_time_bars_are_weekly_and_capped() {
        let rs = vec![rec(at(0, 9), "a", "X", 100), rec(at(400, 9), "b", "X", 50), rec(at(1500, 9), "c", "X", 70)];
        let y = compute(&rs, Period::Year, NOW, UTC);
        assert!(y.weekly);
        assert!(y.bars.len() >= 50 && y.bars.len() <= 54);
        assert_eq!(y.bars.iter().map(|b| b.secs).sum::<u64>(), 100);
        assert!(y.bars.iter().all(|b| weekday_of(b.day) == 0), "weeks start on Monday");
        let a = compute(&rs, Period::All, NOW, UTC);
        assert_eq!(a.bars.len(), MAX_WEEKS as usize);
        assert_eq!(a.bars.last().unwrap().secs, 100);
    }

    #[test]
    fn streaks_count_days_in_a_row() {
        // Days ago 0,1,2 then a gap, then 5,6,7,8.
        let rs: Vec<Record> = [0, 1, 2, 5, 6, 7, 8].iter().map(|d| rec(at(*d, 9), &format!("s{d}"), "X", 60)).collect();
        let i = compute(&rs, Period::All, NOW, UTC);
        assert_eq!(i.streaks.current, 3);
        assert_eq!(i.streaks.best, 4);
        assert_eq!(i.streaks.best_end, day_of(NOW, UTC) - 5);
        assert_eq!(i.streaks.active_days, 7);
        assert_eq!(i.streaks.span_days, 9);
        // Nothing today or yesterday: no current streak.
        let old: Vec<Record> = [3, 4].iter().map(|d| rec(at(*d, 9), "o", "X", 60)).collect();
        assert_eq!(compute(&old, Period::All, NOW, UTC).streaks.current, 0);
        // Yesterday counts: today may not have started.
        let y: Vec<Record> = [1, 2].iter().map(|d| rec(at(*d, 9), "o", "X", 60)).collect();
        assert_eq!(compute(&y, Period::All, NOW, UTC).streaks.current, 2);
    }

    #[test]
    fn donut_has_top_five_and_the_rest() {
        let mut rs = Vec::new();
        for (i, secs) in [700, 600, 500, 400, 300, 200, 100].iter().enumerate() {
            rs.push(rec(at(1, 9) + i as u64, &format!("s{i}"), &format!("A{i}"), *secs));
        }
        let d = compute(&rs, Period::Week, NOW, UTC).donut;
        assert_eq!(d.len(), 6);
        assert_eq!(d[0].name, "A0");
        assert!(d[5].other);
        assert_eq!(d[5].secs, 300);
        assert_eq!(d.iter().map(|s| s.secs).sum::<u64>(), 2800);
    }

    #[test]
    fn discovery_needs_history_before_the_window() {
        let rs = vec![rec(at(2, 9), "a", "X", 60), rec(at(3, 9), "b", "Y", 60)];
        assert!(compute(&rs, Period::Week, NOW, UTC).taste.discovery.is_none(), "the log starts inside the window");
        let mut rs = vec![rec(at(40, 9), "old", "Old", 60)];
        rs.extend([rec(at(2, 9), "a", "Old", 60), rec(at(2, 10), "b", "New1", 60), rec(at(2, 11), "c", "New2", 60), rec(at(2, 12), "d", "New2", 60)]);
        let d = compute(&rs, Period::Week, NOW, UTC).taste.discovery.unwrap();
        assert_eq!((d.new_artists, d.artists, d.new_songs, d.songs), (2, 3, 4, 4));
        assert_eq!(d.pct(), 66);
        assert!(!d.recent);
        // All time looks at the last 30 days.
        let d = compute(&rs, Period::All, NOW, UTC).taste.discovery.unwrap();
        assert!(d.recent);
        assert_eq!(d.artists, 3);
    }

    #[test]
    fn variety_is_evenness_over_artists() {
        let even: Vec<Record> = (0..4).map(|i| rec(at(1, 9) + i, &format!("s{i}"), &format!("A{i}"), 100)).collect();
        let v = compute(&even, Period::Week, NOW, UTC).taste.variety.unwrap();
        assert_eq!((v.score, v.effective), (100, 4));
        let lopsided = vec![rec(at(1, 9), "a", "A", 10_000), rec(at(1, 10), "b", "B", 10)];
        let v = compute(&lopsided, Period::Week, NOW, UTC).taste.variety.unwrap();
        assert!(v.score < 15, "{}", v.score);
        assert_eq!(v.effective, 1);
        let one = vec![rec(at(1, 9), "a", "A", 100)];
        assert!(compute(&one, Period::Week, NOW, UTC).taste.variety.is_none(), "one artist has no spread");
    }

    #[test]
    fn loyalty_counts_distinct_weeks() {
        let mut rs = Vec::new();
        for w in 0..4 {
            rs.push(rec(at(w * 7, 9), &format!("l{w}"), "Loyal", 60));
        }
        rs.push(rec(at(1, 10), "b1", "Binge", 5000));
        rs.push(rec(at(1, 11), "b2", "Binge", 5000));
        let t = compute(&rs, Period::Month, NOW, UTC).taste;
        assert_eq!(t.loyal[0], Loyal { name: "Loyal".into(), weeks: 4 });
        assert_eq!(t.loyal[1].weeks, 1);
        assert_eq!(t.weeks, 6);
    }

    #[test]
    fn bursts_need_four_plays_in_three_days() {
        let mut rs: Vec<Record> = (0..5).map(|i| rec(at(2, 9) + i * 600, "hot", "X", 120)).collect();
        // Spread over ten days: no burst.
        rs.extend((0..5).map(|i| rec(at(2 + i * 2, 20), "slow", "X", 120)));
        let b = compute(&rs, Period::Month, NOW, UTC).taste.bursts;
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].title.as_str(), b[0].plays), ("T-hot", 5));
        assert_eq!(b[0].day, day_of(at(2, 9), UTC));
    }

    #[test]
    fn personality_follows_the_clock() {
        assert_eq!(Part::of_hour(4), Part::Night);
        assert_eq!(Part::of_hour(5), Part::Morning);
        assert_eq!(Part::of_hour(12), Part::Afternoon);
        assert_eq!(Part::of_hour(17), Part::Evening);
        assert_eq!(Part::of_hour(22), Part::Night);
        let rs: Vec<Record> = (0..6).map(|i| rec(at(i, 23), &format!("s{i}"), &format!("A{i}"), 100)).collect();
        let t = compute(&rs, Period::Week, NOW, UTC).taste;
        assert_eq!(t.peak_hour, 23);
        assert_eq!(t.parts[Part::Night as usize], 600);
    }

    #[test]
    fn archetype_thresholds() {
        let day = [0, 0, 100, 0];
        assert_eq!(Archetype::pick(40, Some(60), 0, None, &day), Archetype::Loyalist);
        assert_eq!(Archetype::pick(10, Some(20), 0, None, &day), Archetype::Loyalist);
        assert_eq!(Archetype::pick(10, Some(60), 8, Some(90), &day), Archetype::DeepDiver);
        assert_eq!(Archetype::pick(10, Some(60), 3, Some(50), &day), Archetype::Explorer);
        assert_eq!(Archetype::pick(10, Some(85), 3, None, &day), Archetype::Explorer);
        assert_eq!(Archetype::pick(10, Some(60), 3, Some(10), &[0, 0, 0, 50]), Archetype::NightOwl);
        assert_eq!(Archetype::pick(10, Some(60), 3, Some(10), &[50, 0, 0, 0]), Archetype::EarlyBird);
        assert_eq!(Archetype::pick(10, Some(60), 3, Some(10), &day), Archetype::Regular);
        assert_eq!(Archetype::pick(0, None, 0, None, &[0; 4]), Archetype::Regular);
    }

    #[test]
    fn firsts_and_sessions() {
        let rs = vec![
            rec(at(30, 9), "first", "X", 60),
            rec(at(2, 9), "a", "X", 600),
            rec(at(2, 9) + 700, "b", "X", 600),
            // 10 minutes of silence: still the same session.
            rec(at(2, 9) + 1900, "c", "X", 600),
            // More than 20 minutes: a new one.
            rec(at(2, 12), "d", "X", 900),
        ];
        let t = compute(&rs, Period::Week, NOW, UTC).taste;
        assert_eq!(t.first_ever.as_ref().unwrap().title, "T-first");
        assert_eq!(t.first_period.as_ref().unwrap().title, "T-a");
        let s = t.session.unwrap();
        assert_eq!((s.secs, s.songs, s.start), (1800, 3, at(2, 9)));
        assert!(compute(&rs, Period::All, NOW, UTC).taste.first_period.is_none(), "All time has one first");
    }

    #[test]
    fn change_compares_the_last_month_with_the_one_before() {
        let mut rs = Vec::new();
        // Old favourite: heard 31..50 days ago, not since.
        rs.extend((0..6).map(|i| rec(at(35 + i, 9), &format!("o{i}"), "Old", 300)));
        // New one: this month.
        rs.extend((0..4).map(|i| rec(at(1 + i, 9), &format!("n{i}"), "Fresh", 300)));
        let c = compute(&rs, Period::Month, NOW, UTC).taste.change;
        assert_eq!(c.month_ago.as_deref(), Some("Old"));
        assert_eq!(c.rising.as_deref(), Some("Fresh"));
        assert_eq!(c.fading.as_deref(), Some("Old"));
    }

    #[test]
    fn comparison_binge_and_top_song_story() {
        let mut rs = vec![rec(at(40, 9), "hit", "X", 200)];
        rs.extend([rec(at(10, 9), "hit", "X", 200), rec(at(9, 9), "hit", "X", 200), rec(at(9, 10), "other", "X", 4000), rec(at(35, 9), "z", "X", 100)]);
        let m = compute(&rs, Period::Month, NOW, UTC);
        assert_eq!(m.prev_secs, Some(300), "the 30 days before the last 30");
        let b = m.binge.unwrap();
        assert_eq!((b.day, b.secs), (day_of(at(9, 9), UTC), 4200));
        let t = m.top_song.unwrap();
        assert_eq!(t.id, "hit", "two plays beat one long one");
        let rs2 = vec![rec(at(40, 9), "hit", "X", 200), rec(at(10, 9), "hit", "X", 200), rec(at(9, 9), "hit", "X", 200)];
        let t = compute(&rs2, Period::Month, NOW, UTC).top_song.unwrap();
        assert_eq!(t.first_day, day_of(at(40, 9), UTC));
        assert_eq!(t.clicked_day, Some(day_of(at(10, 9), UTC)));
        assert!(compute(&rs, Period::All, NOW, UTC).prev_secs.is_none());
    }

    #[test]
    fn empty_log_is_fine() {
        let i = compute(&[], Period::All, NOW, UTC);
        assert!(i.donut.is_empty() && i.taste.session.is_none() && i.binge.is_none() && i.top_song.is_none());
        assert_eq!(i.streaks.best, 0);
    }
}
