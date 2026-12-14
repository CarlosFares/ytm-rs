//! "Recommended songs" at the bottom of your own playlists, from YouTube Music's own
//! suggestions. What it sends (read from a signed-in account's responses):
//!
//! 1. The playlist page (`browse VL<id>`) of an editable playlist has, besides its songs
//!    shelf, `secondaryContents.sectionListRenderer.continuations[0].nextContinuationData`:
//!    the token of its extra sections.
//! 2. That token answers with a `sectionListContinuation` whose first section is a
//!    `musicShelfRenderer` titled "Suggestions": empty, with `autoReloadWhenEmpty`, and a
//!    `reloadContinuationData` token in its own `continuations`. (Its second section is
//!    "Related playlists", not used here.)
//! 3. The reload token answers with a `musicShelfContinuation`: about 7 song rows (the
//!    same `musicResponsiveListItemRenderer`s as a playlist's, without `setVideoId`), a
//!    "Refresh" `bottomButton` (`musicShelfReloadCommand`), and the next
//!    `reloadContinuationData` token: sending that gets the next batch.
//!
//! Playlists that aren't the account's own have no such token.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::backend::{Req, Resp};
use crate::model::Track;
use crate::ytmapi::Api;

/// One batch of suggested songs and the token that fetches the next one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batch {
    pub tracks: Vec<Track>,
    pub next: Option<String>,
}

fn is_editable(page: &Value) -> bool {
    let two = &page["contents"]["twoColumnBrowseResultsRenderer"];
    !two["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"]["contents"][0]["musicEditablePlaylistDetailHeaderRenderer"].is_null()
}

/// The token of an own playlist's extra sections; `None` for any other page.
pub fn section_token(page: &Value) -> Option<String> {
    if !is_editable(page) {
        return None;
    }
    let sections = &page["contents"]["twoColumnBrowseResultsRenderer"]["secondaryContents"]["sectionListRenderer"];
    sections["continuations"][0]["nextContinuationData"]["continuation"].as_str().map(str::to_owned)
}

fn reload_token(shelf: &Value) -> Option<String> {
    let c = &shelf["continuations"][0];
    c["reloadContinuationData"]["continuation"].as_str().or_else(|| c["nextContinuationData"]["continuation"].as_str()).map(str::to_owned)
}

fn rows(shelf: &Value) -> Vec<Track> {
    let items = shelf["contents"].as_array().map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .map(|i| &i["musicResponsiveListItemRenderer"])
        .filter(|r| r["musicItemRendererDisplayPolicy"].as_str() != Some("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT"))
        .filter_map(crate::ytm::list_item)
        .collect()
}

/// Step 2's answer: the Suggestions shelf (any songs it already holds, and its token).
pub fn section(v: &Value) -> Option<Batch> {
    let sections = v["continuationContents"]["sectionListContinuation"]["contents"].as_array()?;
    let shelf = sections.iter().map(|s| &s["musicShelfRenderer"]).find(|s| !s.is_null())?;
    Some(Batch { tracks: rows(shelf), next: reload_token(shelf) })
}

/// Step 3's answer: a batch of songs and the token for the next one.
pub fn batch(v: &Value) -> Option<Batch> {
    let shelf = &v["continuationContents"]["musicShelfContinuation"];
    (!shelf.is_null()).then(|| Batch { tracks: rows(shelf), next: reload_token(shelf) })
}

/// The first batch of playlist `id`'s suggestions (`refresh` `None`), or the one after
/// `refresh`'s token. Read-only. No batch and no token: the playlist has none.
pub async fn fetch(api: &Api, id: &str, refresh: Option<&str>) -> anyhow::Result<Batch> {
    if let Some(token) = refresh {
        return next_batch(api, token).await;
    }
    let page = api.call_signed_in("browse", json!({ "browseId": format!("VL{id}") })).await?;
    let Some(token) = section_token(&page) else { return Ok(Batch::default()) };
    let v = api.call_signed_in("browse", json!({ "continuation": token })).await?;
    let first = section(&v).unwrap_or_default();
    match first.next.as_deref() {
        Some(next) if first.tracks.is_empty() => next_batch(api, next).await,
        _ => Ok(first),
    }
}

/// The batch a reload token answers with.
async fn next_batch(api: &Api, token: &str) -> anyhow::Result<Batch> {
    let v = api.call_signed_in("browse", json!({ "continuation": token })).await?;
    batch(&v).ok_or_else(|| anyhow::anyhow!("no suggestions page"))
}

/// The backend's answer to `Req::Suggestions`; a failure is logged, not shown.
pub async fn answer(api: &Api, id: String, refresh: Option<String>) -> Resp {
    let batch = fetch(api, &id, refresh.as_deref()).await.inspect_err(|e| log::warn!("suggestions for {id}: {e:#}")).ok();
    Resp::Suggestions { id, batch }
}

/// Playlists whose suggestions are kept; past this the finished ones are dropped.
const MAX_LISTS: usize = 32;

/// How long a failed fetch waits before the next try (seconds).
const RETRY_AFTER: f64 = 60.0;

enum Entry {
    Loading(f64),
    Failed(f64),
    Ready(Ready),
}

pub struct Ready {
    tracks: Vec<Track>,
    next: Option<String>,
    refreshing: bool,
    /// When the pending refresh was sent; one that never answers is given up on.
    refresh_at: f64,
    /// Added to the playlist from here: they leave the list.
    added: HashSet<String>,
}

impl Ready {
    /// The songs still on offer.
    pub fn open(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(|t| !self.added.contains(&t.id))
    }

    pub fn refreshing(&self) -> bool {
        self.refreshing
    }

    pub fn can_refresh(&self) -> bool {
        self.next.is_some() && !self.refreshing
    }
}

/// The suggestions of each own playlist opened this run, by playlist id.
#[derive(Default)]
pub struct State {
    lists: HashMap<String, Entry>,
}

impl State {
    /// Called while the section is on screen: the request for its first batch, once.
    pub fn want(&mut self, id: &str, now: f64) -> Option<Req> {
        match self.lists.get(id) {
            // A request that never answered is as good as a failed one.
            Some(Entry::Failed(at) | Entry::Loading(at)) if now - at > RETRY_AFTER => {}
            Some(_) => return None,
            None => {}
        }
        if self.lists.len() >= MAX_LISTS {
            self.lists.retain(|k, e| k == id || matches!(e, Entry::Loading(_)));
        }
        self.lists.insert(id.to_owned(), Entry::Loading(now));
        Some(Req::Suggestions { playlist_id: id.to_owned(), refresh: None })
    }

    pub fn ready(&mut self, id: &str, now: f64) -> Option<&Ready> {
        match self.lists.get_mut(id) {
            Some(Entry::Ready(r)) => {
                if r.refreshing && now - r.refresh_at > RETRY_AFTER {
                    r.refreshing = false;
                }
                Some(r)
            }
            _ => None,
        }
    }

    #[cfg(test)]
    fn peek(&self, id: &str) -> Option<&Ready> {
        match self.lists.get(id) {
            Some(Entry::Ready(r)) => Some(r),
            _ => None,
        }
    }

    /// Waiting for the first batch (not for longer than a retry).
    pub fn loading(&self, id: &str, now: f64) -> bool {
        matches!(self.lists.get(id), Some(Entry::Loading(at)) if now - at <= RETRY_AFTER)
    }

    /// The Refresh button: the request for the next batch.
    pub fn refresh(&mut self, id: &str, now: f64) -> Option<Req> {
        let Some(Entry::Ready(r)) = self.lists.get_mut(id) else { return None };
        let token = r.next.clone().filter(|_| !r.refreshing)?;
        r.refreshing = true;
        r.refresh_at = now;
        Some(Req::Suggestions { playlist_id: id.to_owned(), refresh: Some(token) })
    }

    /// The account changed: these were the last one's.
    pub fn clear(&mut self) {
        self.lists.clear();
    }

    /// `song` was added to playlist `id` from the list.
    pub fn added(&mut self, id: &str, song: &str) {
        if let Some(Entry::Ready(r)) = self.lists.get_mut(id) {
            r.added.insert(song.to_owned());
        }
    }

    pub fn on_resp(&mut self, id: &str, batch: Option<Batch>, now: f64) {
        match (batch, self.lists.get_mut(id)) {
            (Some(b), old) => {
                // What was added from here stays gone, even if a later batch offers it again.
                let added = match old {
                    Some(Entry::Ready(r)) => std::mem::take(&mut r.added),
                    _ => HashSet::new(),
                };
                self.lists.insert(id.to_owned(), Entry::Ready(Ready { tracks: b.tracks, next: b.next, refreshing: false, refresh_at: 0.0, added }));
            }
            // A refresh that failed keeps the songs on offer and may be tried again.
            (None, Some(Entry::Ready(r))) => r.refreshing = false,
            (None, _) => {
                self.lists.insert(id.to_owned(), Entry::Failed(now));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../testdata/fork_suggestions.json")).unwrap()
    }

    #[test]
    fn own_playlist_page_names_the_section_token() {
        let f = fixture();
        assert_eq!(section_token(&f["own_page"]).as_deref(), Some("FAKE_SECTION_TOKEN"));
    }

    #[test]
    fn a_playlist_that_is_not_yours_has_no_suggestions() {
        let f = fixture();
        assert_eq!(section_token(&f["other_page"]), None);
    }

    #[test]
    fn the_suggestions_shelf_gives_the_reload_token() {
        let f = fixture();
        let b = section(&f["section"]).unwrap();
        assert!(b.tracks.is_empty());
        assert_eq!(b.next.as_deref(), Some("FAKE_RELOAD_TOKEN_1"));
    }

    #[test]
    fn a_batch_has_its_songs_and_the_refresh_token() {
        let f = fixture();
        let b = batch(&f["batch"]).unwrap();
        let ids: Vec<&str> = b.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["AAAAAAAAAAA", "BBBBBBBBBBB"]);
        assert_eq!(b.tracks[0].title, "Fake Song");
        assert_eq!(b.tracks[0].artists[0].name, "Fake Artist");
        assert_eq!(b.tracks[0].duration, Some(256));
        assert_eq!(b.next.as_deref(), Some("FAKE_RELOAD_TOKEN_2"));
        // Not a suggestions page.
        assert!(batch(&f["section"]).is_none());
    }

    #[test]
    fn state_loads_once_refreshes_and_drops_added_songs() {
        let f = fixture();
        let mut s = State::default();
        assert!(s.want("PL1", 0.0).is_some());
        assert!(s.want("PL1", 1.0).is_none(), "asked once");
        assert!(s.loading("PL1", 1.0));
        s.on_resp("PL1", batch(&f["batch"]), 2.0);
        assert_eq!(s.peek("PL1").unwrap().open().count(), 2);
        s.added("PL1", "AAAAAAAAAAA");
        let open: Vec<&str> = s.peek("PL1").unwrap().open().map(|t| t.id.as_str()).collect();
        assert_eq!(open, ["BBBBBBBBBBB"]);
        let Some(Req::Suggestions { refresh: Some(t), .. }) = s.refresh("PL1", 0.0) else { panic!("no refresh") };
        assert_eq!(t, "FAKE_RELOAD_TOKEN_2");
        assert!(s.refresh("PL1", 0.0).is_none(), "one refresh at a time");
        s.on_resp("PL1", batch(&f["batch2"]), 3.0);
        assert_eq!(s.peek("PL1").unwrap().open().count(), 1);
        assert!(s.peek("PL1").unwrap().can_refresh());
    }

    #[test]
    fn a_refresh_that_never_answers_is_given_up() {
        let f = fixture();
        let mut s = State::default();
        s.want("PL1", 0.0);
        s.on_resp("PL1", batch(&f["batch"]), 1.0);
        assert!(s.refresh("PL1", 2.0).is_some());
        assert!(s.ready("PL1", 30.0).unwrap().refreshing());
        assert!(s.ready("PL1", 2.0 + RETRY_AFTER + 1.0).unwrap().can_refresh());
    }

    #[test]
    fn a_failed_fetch_is_tried_again_later() {
        let mut s = State::default();
        s.want("PL1", 0.0);
        s.on_resp("PL1", None, 1.0);
        assert!(s.want("PL1", 30.0).is_none());
        assert!(s.want("PL1", 100.0).is_some());
    }
}
