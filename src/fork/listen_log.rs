//! Local listening history: what was heard is appended to `listens.jsonl` (one JSON
//! object per line) and summed up for the Replay page. Pure, apart from `append`/`load`.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::model::Thumb;

pub const FILE: &str = "listens.jsonl";
/// Listening shorter than this isn't logged at all.
pub const MIN_SECS: u32 = 10;
/// A listen this long is a play.
pub const PLAY_SECS: u32 = 30;
/// One frame never adds more than this (the app asleep, a stalled loop).
const MAX_STEP: f64 = 3.0;
/// How many songs and artists the page keeps.
const TOP: usize = 100;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Artist {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Record {
    /// Unix seconds when the listen started.
    pub ts: u64,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub artists: Vec<Artist>,
    #[serde(default)]
    pub album: Option<String>,
    /// The album's browse id, when the song listed one (older records have none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_id: Option<String>,
    /// Seconds actually listened.
    pub secs: u32,
    /// The song's length in seconds, 0 when unknown.
    #[serde(default)]
    pub dur: u32,
    /// The song's cover as listed when it was heard (older records have none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<Thumb>,
}

impl Record {
    /// Heard long enough to count as a play: 30 s, or half of a shorter song.
    pub fn is_play(&self) -> bool {
        self.secs >= PLAY_SECS || (self.dur > 0 && self.secs * 2 >= self.dur)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub id: String,
    pub title: String,
    pub artists: Vec<Artist>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub thumb: Option<Thumb>,
}

struct Cur {
    generation: u64,
    meta: Meta,
    start: u64,
    secs: f64,
    dur: u32,
}

impl Cur {
    fn finish(self) -> Option<Record> {
        let secs = self.secs.round() as u32;
        if secs < MIN_SECS {
            return None;
        }
        Some(Record { ts: self.start, id: self.meta.id, title: self.meta.title, artists: self.meta.artists, album: self.meta.album, album_id: self.meta.album_id, secs, dur: self.dur, thumb: self.meta.thumb })
    }
}

/// Counts the seconds a song is really heard (seeks and pauses add nothing) and hands
/// back a record when the song ends, is replaced or playback stops.
#[derive(Default)]
pub struct Tracker {
    cur: Option<Cur>,
    last: Option<Instant>,
}

impl Tracker {
    /// One frame. `song` is the (play generation, song id) now loaded, if any. `meta` is
    /// only called when a new song starts, so a steady frame allocates nothing.
    pub fn tick(&mut self, now: u64, song: Option<(u64, &str)>, listening: bool, dt: f64, dur: u32, meta: impl FnOnce() -> Meta) -> Option<Record> {
        let mut out = None;
        let same = matches!((&self.cur, song), (Some(c), Some((g, id))) if c.generation == g && c.meta.id == id);
        if !same {
            out = self.cur.take().and_then(Cur::finish);
            if let Some((generation, _)) = song {
                self.cur = Some(Cur { generation, meta: meta(), start: now, secs: 0.0, dur: 0 });
            }
        }
        if let Some(c) = &mut self.cur {
            if dur > 0 {
                c.dur = dur;
            }
            if listening {
                c.secs += dt.clamp(0.0, MAX_STEP);
            }
        }
        out
    }

    /// `tick` timed by the clock.
    pub fn tick_now(&mut self, now: u64, song: Option<(u64, &str)>, listening: bool, dur: u32, meta: impl FnOnce() -> Meta) -> Option<Record> {
        let t = Instant::now();
        let dt = self.last.replace(t).map_or(0.0, |l| t.duration_since(l).as_secs_f64());
        self.tick(now, song, listening, dt, dur, meta)
    }

    /// Nothing is being counted.
    pub fn is_idle(&self) -> bool {
        self.cur.is_none()
    }

    /// The song in progress, when the app closes.
    pub fn finish(&mut self) -> Option<Record> {
        self.last = None;
        self.cur.take().and_then(Cur::finish)
    }
}

/// The per-frame hook: feed what's playing to the tracker and log a finished listen.
/// Paused logging forgets the song, so resuming it starts a fresh count.
pub fn feed(tr: &mut Tracker, data_dir: &Path, paused: bool, generation: u64, song: Option<&crate::model::Track>, listening: bool, dur: u32) {
    let song = song.filter(|_| !paused);
    let rec = tr.tick_now(crate::unix_secs(), song.map(|t| (generation, t.id.as_str())), listening, dur, || {
        let t = song.expect("a new song only starts with one");
        Meta {
            id: t.id.clone(),
            title: t.title.clone(),
            artists: t.artists.iter().map(|a| Artist { name: a.name.clone(), id: a.id.clone() }).collect(),
            album: t.album.as_ref().map(|a| a.name.clone()),
            album_id: t.album.as_ref().and_then(|a| a.id.clone()),
            thumb: crate::model::pick_thumb(&t.thumbs, 226).cloned(),
        }
    });
    if let Some(r) = rec {
        append_async(data_dir, r);
    }
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

fn paused_path(data_dir: &Path) -> PathBuf {
    data_dir.join("listens.paused")
}

pub fn is_paused(data_dir: &Path) -> bool {
    paused_path(data_dir).exists()
}

/// Used by the Settings switch for Replay tracking.
#[allow(dead_code)]
pub fn set_paused(data_dir: &Path, paused: bool) {
    let p = paused_path(data_dir);
    if paused {
        let _ = std::fs::write(p, b"");
    } else {
        let _ = std::fs::remove_file(p);
    }
}

/// Append one record. A single `write_all` of one line, so a crash leaves at worst one
/// partial line, which `parse` skips.
pub fn append(data_dir: &Path, rec: &Record) {
    let Ok(mut line) = serde_json::to_string(rec) else { return };
    line.push('\n');
    let _ = std::fs::create_dir_all(data_dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path(data_dir)) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Append on a short-lived thread, so a slow disk never stalls a frame.
pub fn append_async(data_dir: &Path, rec: Record) {
    let dir = data_dir.to_owned();
    let _ = std::thread::Builder::new().name("listen-log".into()).spawn(move || append(&dir, &rec));
}

pub fn clear(data_dir: &Path) {
    let _ = std::fs::remove_file(path(data_dir));
}

/// Every readable line; blank, corrupt and partial ones are skipped.
pub fn parse(text: &str) -> Vec<Record> {
    text.lines().filter_map(|l| serde_json::from_str::<Record>(l.trim()).ok()).filter(|r| !r.id.is_empty()).collect()
}

pub fn load(data_dir: &Path) -> Vec<Record> {
    std::fs::read(path(data_dir)).map(|b| parse(&String::from_utf8_lossy(&b))).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Period {
    Week,
    Month,
    Year,
    #[default]
    All,
}

impl Period {
    pub const ALL: [Period; 4] = [Period::Week, Period::Month, Period::Year, Period::All];

    /// The first second that counts, in unix time. "This year" starts January 1st (UTC).
    pub fn since(self, now: u64) -> u64 {
        const DAY: u64 = 86_400;
        match self {
            Period::Week => now.saturating_sub(7 * DAY),
            Period::Month => now.saturating_sub(30 * DAY),
            Period::Year => {
                let year = civil_from_days((now / DAY) as i64).0;
                days_from_civil(year, 1, 1) as u64 * DAY
            }
            Period::All => 0,
        }
    }
}

/// (year, month, day) of a day count since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 } as i64) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongStat {
    pub id: String,
    pub title: String,
    pub artists: Vec<Artist>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    /// Zero or one cover: the newest one recorded, else the video's own thumbnail.
    pub thumbs: Vec<Thumb>,
    pub plays: u32,
    pub secs: u64,
}

/// What a song without a recorded cover shows: its video thumbnail (a 4:3 frame, which
/// the cover crop trims).
fn video_thumb(id: &str) -> Thumb {
    Thumb { url: format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"), width: 480, height: 360 }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArtistStat {
    pub name: String,
    pub id: Option<String>,
    pub plays: u32,
    pub secs: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AlbumStat {
    pub name: String,
    /// The browse id, when any listen of the album recorded it.
    pub id: Option<String>,
    /// The first credited artist of its songs.
    pub artist: String,
    /// Zero or one cover: the newest one recorded, else the first song's video thumbnail.
    pub thumbs: Vec<Thumb>,
    pub plays: u32,
    pub secs: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub total_secs: u64,
    pub plays: u32,
    pub songs: Vec<SongStat>,
    pub artists: Vec<ArtistStat>,
    pub albums: Vec<AlbumStat>,
    /// Distinct songs, artists and albums heard (the lists above are cut to [`TOP`]).
    pub distinct: [u32; 3],
}

fn album_name_key(name: &str, artist: &str) -> String {
    format!("{}\u{1}{}", name.to_lowercase(), artist.to_lowercase())
}

/// Sum up the records at or after `since`: top songs and artists by plays, then time.
pub fn aggregate(records: &[Record], since: u64) -> Stats {
    let mut out = Stats::default();
    let mut songs: HashMap<&str, SongStat> = HashMap::new();
    let mut artists: HashMap<String, ArtistStat> = HashMap::new();
    // When each song's cover was recorded, so the newest wins whatever the order.
    let mut cover_ts: HashMap<&str, u64> = HashMap::new();
    // Albums are told apart by id; a listen from before the id was recorded joins the
    // album of the same name and artist that has one.
    let mut album_ids: HashMap<String, &str> = HashMap::new();
    for r in records {
        if let (Some(n), Some(id)) = (&r.album, &r.album_id) {
            album_ids.entry(album_name_key(n, r.artists.first().map_or("", |a| a.name.as_str()))).or_insert(id);
        }
    }
    let mut albums: HashMap<String, AlbumStat> = HashMap::new();
    let mut album_cover_ts: HashMap<String, u64> = HashMap::new();
    for r in records.iter().filter(|r| r.ts >= since && r.secs >= MIN_SECS) {
        let play = u32::from(r.is_play());
        out.total_secs += u64::from(r.secs);
        out.plays += play;
        let s = songs.entry(&r.id).or_insert_with(|| SongStat { id: r.id.clone(), title: r.title.clone(), artists: r.artists.clone(), album: r.album.clone(), album_id: r.album_id.clone(), thumbs: Vec::new(), plays: 0, secs: 0 });
        if let Some(t) = &r.thumb
            && cover_ts.get(r.id.as_str()).is_none_or(|&ts| r.ts > ts)
        {
            cover_ts.insert(&r.id, r.ts);
            s.thumbs = vec![t.clone()];
        }
        s.plays += play;
        s.secs += u64::from(r.secs);
        if let Some(name) = r.album.as_deref().filter(|n| !n.is_empty()) {
            let artist = r.artists.first().map_or("", |a| a.name.as_str());
            let nk = album_name_key(name, artist);
            let id = r.album_id.as_deref().or_else(|| album_ids.get(&nk).copied());
            let key = id.map_or_else(|| nk.clone(), str::to_owned);
            let e = albums.entry(key.clone()).or_insert_with(|| AlbumStat { name: name.to_owned(), id: None, artist: artist.to_owned(), thumbs: Vec::new(), plays: 0, secs: 0 });
            e.id = e.id.take().or_else(|| id.map(str::to_owned));
            e.plays += play;
            e.secs += u64::from(r.secs);
            if let Some(t) = &r.thumb
                && album_cover_ts.get(&key).is_none_or(|&ts| r.ts > ts)
            {
                album_cover_ts.insert(key, r.ts);
                e.thumbs = vec![t.clone()];
            } else if e.thumbs.is_empty() && !album_cover_ts.contains_key(&key) {
                e.thumbs = vec![video_thumb(&r.id)];
            }
        }
        for a in r.artists.iter().filter(|a| !a.name.is_empty()) {
            let key = a.id.clone().unwrap_or_else(|| a.name.to_lowercase());
            let e = artists.entry(key).or_insert_with(|| ArtistStat { name: a.name.clone(), id: None, plays: 0, secs: 0 });
            e.id = e.id.take().or_else(|| a.id.clone());
            e.plays += play;
            e.secs += u64::from(r.secs);
        }
    }
    out.distinct = [songs.len() as u32, artists.len() as u32, albums.len() as u32];
    out.songs = songs.into_values().collect();
    out.songs.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.secs.cmp(&a.secs)).then_with(|| a.title.cmp(&b.title)).then_with(|| a.id.cmp(&b.id)));
    out.songs.truncate(TOP);
    for s in out.songs.iter_mut().filter(|s| s.thumbs.is_empty()) {
        s.thumbs = vec![video_thumb(&s.id)];
    }
    out.artists = artists.into_values().collect();
    out.artists.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.secs.cmp(&a.secs)).then_with(|| a.name.cmp(&b.name)));
    out.artists.truncate(TOP);
    out.albums = albums.into_values().collect();
    out.albums.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.secs.cmp(&a.secs)).then_with(|| a.name.cmp(&b.name)).then_with(|| a.artist.cmp(&b.artist)));
    out.albums.truncate(TOP);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn art(n: &str, id: Option<&str>) -> Artist {
        Artist { name: n.into(), id: id.map(Into::into) }
    }

    fn rec(ts: u64, id: &str, artists: &[Artist], secs: u32, dur: u32) -> Record {
        Record { ts, id: id.into(), title: format!("T-{id}"), artists: artists.to_vec(), album: None, album_id: None, secs, dur, thumb: None }
    }

    fn meta(id: &str) -> Meta {
        Meta { id: id.into(), title: id.into(), artists: vec![art("A", None)], album: None, album_id: None, thumb: None }
    }

    #[test]
    fn play_thresholds() {
        assert!(rec(0, "a", &[], 30, 300).is_play());
        assert!(!rec(0, "a", &[], 29, 300).is_play());
        assert!(rec(0, "a", &[], 12, 24).is_play(), "half of a short song");
        assert!(!rec(0, "a", &[], 12, 0).is_play());
    }

    #[test]
    fn aggregates_songs_and_artists() {
        let a = art("Adele", Some("UC1"));
        let b = art("Bob", None);
        let rs = vec![
            rec(100, "s1", std::slice::from_ref(&a), 200, 200),
            rec(200, "s1", std::slice::from_ref(&a), 200, 200),
            rec(300, "s2", &[a.clone(), b.clone()], 100, 200),
            rec(400, "s3", std::slice::from_ref(&b), 20, 200),
            rec(500, "s4", std::slice::from_ref(&b), 5, 200),
        ];
        let s = aggregate(&rs, 0);
        assert_eq!(s.total_secs, 520);
        assert_eq!(s.plays, 3);
        assert_eq!((s.songs[0].id.as_str(), s.songs[0].plays, s.songs[0].secs), ("s1", 2, 400));
        assert_eq!(s.songs.len(), 3, "the 5 s listen is dropped");
        assert_eq!((s.artists[0].name.as_str(), s.artists[0].plays, s.artists[0].id.as_deref()), ("Adele", 3, Some("UC1")));
        assert_eq!((s.artists[1].name.as_str(), s.artists[1].plays, s.artists[1].secs), ("Bob", 1, 120));
        // Same results whatever the order.
        let mut rev = rs.clone();
        rev.reverse();
        assert_eq!(aggregate(&rev, 0), s);
    }

    #[test]
    fn song_cover_is_the_newest_recorded_else_the_video_thumbnail() {
        let t = |u: &str| Some(Thumb { url: u.into(), width: 226, height: 226 });
        let mut a = rec(1, "s1", &[], 60, 60);
        a.thumb = t("old");
        let mut b = rec(2, "s1", &[], 60, 60);
        b.thumb = t("new");
        let c = rec(3, "s2", &[], 60, 60);
        let rs = vec![a, b, c];
        let s = aggregate(&rs, 0);
        let cover = |id: &str| s.songs.iter().find(|x| x.id == id).unwrap().thumbs.clone();
        assert_eq!(cover("s1")[0].url, "new");
        assert!(cover("s2")[0].url.contains("i.ytimg.com/vi/s2/"));
        let mut rev = rs;
        rev.reverse();
        assert_eq!(aggregate(&rev, 0), s);
    }

    #[test]
    fn artist_without_id_merges_by_name_and_learns_id() {
        let rs = vec![rec(1, "a", &[art("Foo", None)], 60, 60), rec(2, "b", &[art("foo", Some("UCx"))], 60, 60)];
        let s = aggregate(&rs, 0);
        assert_eq!(s.artists.len(), 2, "id and name keys stay apart");
        let rs = vec![rec(1, "a", &[art("Foo", Some("UCx"))], 60, 60), rec(2, "b", &[art("Foo", Some("UCx"))], 60, 60)];
        assert_eq!(aggregate(&rs, 0).artists.len(), 1);
    }

    #[test]
    fn periods() {
        // 2026-12-13 12:00 UTC
        let now = 1_797_163_200;
        assert_eq!(Period::Week.since(now), now - 7 * 86_400);
        assert_eq!(Period::Month.since(now), now - 30 * 86_400);
        assert_eq!(Period::All.since(now), 0);
        assert_eq!(Period::Year.since(now), 1_767_225_600, "2026-01-01");
        assert_eq!(Period::Year.since(1_767_225_600), 1_767_225_600);
        assert_eq!(Period::Year.since(1_767_225_599), 1_735_689_600, "2025-01-01");
        let rs = vec![rec(now - 8 * 86_400, "old", &[], 60, 60), rec(now - 86_400, "new", &[], 60, 60)];
        let s = aggregate(&rs, Period::Week.since(now));
        assert_eq!(s.songs.len(), 1);
        assert_eq!(s.songs[0].id, "new");
    }

    #[test]
    fn corrupt_lines_are_skipped() {
        let good = serde_json::to_string(&rec(1, "a", &[], 60, 60)).unwrap();
        let text = format!("{good}\nnot json\n\n{{\"ts\":1,\"id\":\"b\",\"ti\n{good}\n{{\"ts\":1,\"id\":\"\",\"title\":\"x\",\"secs\":50}}\n{{\"ts\":2,\"id\":\"c\",\"title\":\"old format\",\"secs\":50}}");
        let rs = parse(&text);
        assert_eq!(rs.len(), 3);
        assert_eq!(rs[2].id, "c");
    }

    #[test]
    fn tracker_counts_listened_time_only() {
        let mut t = Tracker::default();
        let s = Some((1, "a"));
        for _ in 0..20 {
            assert!(t.tick(10, s, true, 1.0, 200, || meta("a")).is_none());
        }
        // Paused or buffering: nothing added.
        for _ in 0..50 {
            t.tick(10, s, false, 1.0, 200, || meta("a"));
        }
        // A frame stall counts as at most a few seconds.
        t.tick(10, s, true, 600.0, 200, || meta("a"));
        let r = t.tick(99, None, false, 0.0, 0, || meta("x")).unwrap();
        assert_eq!((r.id.as_str(), r.secs, r.dur, r.ts), ("a", 23, 200, 10));
        assert!(t.finish().is_none());
    }

    #[test]
    fn short_listens_are_dropped() {
        let mut t = Tracker::default();
        for _ in 0..9 {
            t.tick(1, Some((1, "a")), true, 1.0, 100, || meta("a"));
        }
        assert!(t.tick(1, Some((2, "b")), true, 1.0, 100, || meta("b")).is_none());
        assert!(t.finish().is_none(), "b has 1 s");
    }

    #[test]
    fn flush_on_track_change_gapless_repeat_and_exit() {
        let mut t = Tracker::default();
        let run = |t: &mut Tracker, g, id: &str, n| {
            let mut out = Vec::new();
            for _ in 0..n {
                out.extend(t.tick(5, Some((g, id)), true, 1.0, 100, || meta(id)));
            }
            out
        };
        assert!(run(&mut t, 1, "a", 40).is_empty());
        // Next song: the first is handed back at the first frame of the second.
        let r = run(&mut t, 2, "b", 1);
        assert_eq!((r[0].id.as_str(), r[0].secs), ("a", 40));
        run(&mut t, 2, "b", 19);
        // Same song again (repeat one): a new generation is a new listen.
        let r = run(&mut t, 3, "b", 1);
        assert_eq!((r[0].id.as_str(), r[0].secs), ("b", 20));
        run(&mut t, 3, "b", 29);
        // Exit.
        let r = t.finish().unwrap();
        assert_eq!((r.id.as_str(), r.secs), ("b", 30));
        assert!(r.is_play());
    }

    #[test]
    fn append_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("ytm-listen-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(load(&dir).is_empty());
        append(&dir, &rec(1, "a", &[art("X", None)], 60, 60));
        append(&dir, &rec(2, "b", &[], 60, 60));
        std::fs::OpenOptions::new().append(true).open(path(&dir)).unwrap().write_all(b"{\"ts\":3,\"id\"").unwrap();
        assert_eq!(load(&dir).len(), 2);
        assert!(!is_paused(&dir));
        set_paused(&dir, true);
        assert!(is_paused(&dir));
        set_paused(&dir, false);
        clear(&dir);
        assert!(load(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
