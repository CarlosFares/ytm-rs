//! Dev mode: `ytm-rs --fork-dump <dir>` loads the saved session (as the app does), writes
//! the raw JSON of Home (and a few continuation pages) and of two owned playlists (with
//! the continuations their pages name) to `<dir>`, then exits. Read-only calls. It runs
//! before any window exists. Used to build the parsers against real signed-in data.
//! `ytm-rs --fork-dump <dir> recs` instead builds Home's ListenBrainz and Last.fm
//! recommendation shelves (`fork::recs`) from the saved logins and prints them (names
//! only, never credentials); nothing is written to the cache.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::model::Target;
use crate::ytmapi::Api;

pub const FLAG: &str = "--fork-dump";

/// Every continuation token anywhere in `v`, in document order.
pub fn tokens(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                let hit = match k.as_str() {
                    "nextContinuationData" | "reloadContinuationData" => x["continuation"].as_str(),
                    "continuationCommand" => x["token"].as_str(),
                    _ => None,
                };
                match hit {
                    Some(t) => out.push(t.to_owned()),
                    None => tokens(x, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| tokens(x, out)),
        _ => {}
    }
}

fn write(dir: &Path, name: &str, v: &Value) {
    let path = dir.join(format!("{name}.json"));
    let _ = std::fs::write(&path, serde_json::to_vec_pretty(v).unwrap_or_default());
    eprintln!("wrote {}", path.display());
}

/// Handle the flag if it is the first argument. True: the process should exit.
pub fn run_if_asked(data_dir: &Path) -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != FLAG) {
        return false;
    }
    let dir = std::path::PathBuf::from(args.next().expect("--fork-dump <dir>"));
    std::fs::create_dir_all(&dir).expect("create dump dir");
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
    let recs = args.next().is_some_and(|a| a == "recs");
    rt.block_on(async {
        if recs {
            if let Err(e) = recs_dump(data_dir).await {
                eprintln!("recs dump failed: {e:#}");
            }
        } else if let Err(e) = dump(data_dir, &dir).await {
            eprintln!("dump failed: {e:#}");
        }
    });
    true
}

/// Builds and prints the recommendation shelves as the app would.
async fn recs_dump(data_dir: &Path) -> anyhow::Result<()> {
    crate::lastfm::init(data_dir);
    crate::listenbrainz::init(data_dir);
    let api = Api::new(data_dir);
    let me = api.account().is_some();
    eprintln!("signed in: ListenBrainz {}, Last.fm {} (build has a key: {})", crate::listenbrainz::user().is_some(), crate::lastfm::user().is_some(), crate::lastfm::available());
    if let Some(u) = crate::listenbrainz::user().filter(|_| crate::listenbrainz::server().is_none()) {
        let url = format!("https://api.listenbrainz.org/1/user/{u}/playlists/createdfor?count=25");
        let v: Value = crate::proxy::http().get(url).send().await?.json().await?;
        let list = v["playlists"].as_array().map(Vec::as_slice).unwrap_or_default();
        eprintln!("created-for playlists on the server: {}", list.len());
        for p in list.iter().take(8) {
            let p = &p["playlist"];
            let patch = &p["extension"]["https://musicbrainz.org/doc/jspf#playlist"]["additional_metadata"]["algorithm_metadata"]["source_patch"];
            eprintln!("    {:?} patch {patch} id {:?}", p["title"].as_str().unwrap_or_default().split(" for ").next(), p["identifier"].as_str().and_then(|i| i.rsplit('/').next()).map(|i| i.len()));
        }
        eprintln!("parsed kinds: {:?}", crate::fork::recs::created_for(&v).iter().map(|k| k.0).collect::<Vec<_>>());
    }
    let t0 = std::time::Instant::now();
    let r = crate::fork::recs::fetch(&api, &crate::proxy::http(), me, crate::unix_secs()).await?;
    eprintln!("built in {:.1}s", t0.elapsed().as_secs_f32());
    for s in &r.shelves {
        eprintln!("{}: {} songs", s.kind, s.tracks.len());
        for t in s.tracks.iter().take(5) {
            eprintln!("    {} - {} [{}]", t.artist_line(), t.title, t.id);
        }
    }
    Ok(())
}

async fn dump(data_dir: &Path, dir: &Path) -> anyhow::Result<()> {
    let api = Api::new(data_dir);
    anyhow::ensure!(api.account().is_some(), "no saved session");
    // Home and 3 continuation pages.
    let mut v = api.call("browse", json!({ "browseId": "FEmusic_home" }), true).await?;
    write(dir, "home0", &v);
    for i in 1..=3 {
        let mut t = Vec::new();
        tokens(&v["contents"], &mut t);
        tokens(&v["continuationContents"], &mut t);
        let Some(t) = t.pop() else { break };
        v = api.call("browse", json!({ "continuation": t }), true).await?;
        write(dir, &format!("home{i}"), &v);
    }
    report_home(dir);
    // Two owned playlists from the library.
    let mut found = 0;
    for card in crate::ytm::saved_playlists(&api).await?.into_iter().take(25) {
        let Target::Playlist(id) = card.target else { continue };
        let v = api.call("browse", json!({ "browseId": format!("VL{id}") }), true).await?;
        if !v.to_string().contains("musicEditablePlaylistDetailHeaderRenderer") {
            continue;
        }
        found += 1;
        let name = format!("playlist{found}");
        eprintln!("{name}: {id}");
        write(dir, &format!("{name}_0"), &v);
        match crate::fork::suggestions::fetch(&api, &id, None).await {
            Ok(b) => eprintln!("{name}: suggestions {} songs, refresh token {}", b.tracks.len(), b.next.is_some()),
            Err(e) => eprintln!("{name}: suggestions failed: {e:#}"),
        }
        let mut seen = BTreeSet::new();
        let mut queue = Vec::new();
        tokens(&v, &mut queue);
        let mut n = 0;
        while let Some(t) = (!queue.is_empty()).then(|| queue.remove(0)) {
            if n >= 12 || !seen.insert(t.clone()) {
                continue;
            }
            n += 1;
            let Ok(c) = api.call("browse", json!({ "continuation": t }), true).await else { continue };
            write(dir, &format!("{name}_{n}"), &c);
            tokens(&c, &mut queue);
        }
        if found == 2 {
            break;
        }
    }
    Ok(())
}

/// What the app's parser makes of the dumped Home pages: each shelf's songs and how many
/// song rows (any video type) the raw page holds.
fn report_home(dir: &Path) {
    for i in 0..=3 {
        let Ok(bytes) = std::fs::read(dir.join(format!("home{i}.json"))) else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
        let sec = if i == 0 {
            &v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"]
        } else {
            &v["continuationContents"]["sectionListContinuation"]
        };
        for s in crate::ytm::shelves(&sec["contents"]) {
            if let crate::model::ShelfKind::Songs { tracks, rows } = &s.kind {
                let videos = tracks.iter().filter(|t| t.video).count();
                eprintln!("home{i}: song shelf {:?}: {} songs ({videos} videos), {rows} rows", s.title, tracks.len());
            }
        }
    }
}
