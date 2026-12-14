//! Home's song shelves, as YouTube Music sends them. Signed in, its feed has several
//! shelves of song rows ("Quick picks"/"Song mixes", "Covers and remixes", "Trending
//! songs for you"): `musicCarouselShelfRenderer`s whose items are
//! `musicResponsiveListItemRenderer`s. Upstream draws them all as Songs shelves, but its
//! feed filter (`is_video`) drops the rows that are videos: a channel's upload of a cover
//! or remix (`MUSIC_VIDEO_TYPE_UGC`) or a music video (`..._OMV`), which is most of what
//! "Covers and remixes" holds. Here such a row stays, as it does in a playlist: it plays
//! as audio like any other track.

use serde_json::Value;

/// Whether a shelf item that `is_video` flags is kept anyway: a song *row* is (those are
/// what the Songs shelves show); a card (album, playlist, video card) stays out. With
/// Settings' "Recommended shelves" off nothing is kept, as upstream does.
pub fn keep_video(item: &Value) -> bool {
    super::settings::home_shelves() && !item["musicResponsiveListItemRenderer"].is_null()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ShelfKind;
    use serde_json::json;

    /// A trimmed copy of a signed-in "Covers and remixes" shelf: two rows (a song, a
    /// channel's upload of a remix) and a video card, with names made up.
    fn page() -> Value {
        serde_json::from_str(include_str!("../testdata/fork_home_songs.json")).unwrap()
    }

    #[test]
    fn video_rows_are_kept_and_cards_are_not() {
        let row = json!({"musicResponsiveListItemRenderer": {}});
        let card = json!({"musicTwoRowItemRenderer": {}});
        assert!(keep_video(&row));
        assert!(!keep_video(&card));
    }

    #[test]
    fn song_shelf_keeps_uploads_in_order() {
        let sections = &page()["continuationContents"]["sectionListContinuation"]["contents"];
        let shelves = crate::ytm::shelves(sections, false);
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].title, "Covers and remixes");
        let ShelfKind::Songs { tracks, rows, .. } = &shelves[0].kind else { panic!("not a songs shelf") };
        assert_eq!(*rows, 4);
        let ids: Vec<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["AAAAAAAAAAA", "BBBBBBBBBBB", "CCCCCCCCCCC"]);
        assert!(!tracks[0].video, "a song row isn't a video");
        assert!(tracks[1].video, "the upload is flagged as a video, so Now playing can switch");
        assert_eq!(tracks[1].title, "Fake Artist - Some Song (Remix)");
        assert_eq!(tracks[1].artists[0].name, "Some Channel");
    }
}
