//! Domain models. Mirrors the useful parts of `Cirrus.Models` (Business/*),
//! but flattened: the UI only ever needs display-ready values, so each type
//! also exposes a JSON view helper for callers that need one.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

fn s(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn u(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or_default()
}

fn i(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(Value::as_i64).unwrap_or_default()
}

fn b(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or_default()
}

fn joined(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default()
}

/// Returns the first non-empty string of `candidates`.
fn first_non_empty(candidates: &[String]) -> String {
    candidates
        .iter()
        .find(|s| !s.trim().is_empty())
        .cloned()
        .unwrap_or_default()
}

/// Strips the `?param=`/`?imageView` suffix so we can re-request any size.
pub fn normalize_image_url(url: &str) -> String {
    let base = url.split('?').next().unwrap_or(url);
    if let Some(rest) = base.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        base.to_string()
    }
}

/// Adds a NetEase image-resize suffix (`?param=WxH`) — the Rust equivalent of
/// Cirrus' `NeteaseImageResizeConverter`.
pub fn resized(url: &str, size: u32) -> String {
    let base = normalize_image_url(url);
    if base.is_empty() {
        base
    } else {
        format!("{base}?param={size}y{size}")
    }
}

// ---------------------------------------------------------------------------
// Track
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Track {
    pub id: u64,
    pub name: String,
    pub artists: String,
    #[serde(default)]
    pub artist_ids: Vec<u64>,
    pub album: String,
    #[serde(default)]
    pub album_id: u64,
    #[serde(default)]
    pub cover: String,
    /// Milliseconds.
    #[serde(default)]
    pub duration: u64,
    #[serde(default)]
    pub explicit: bool,
    #[serde(default)]
    pub fee: i32,
    #[serde(default)]
    pub alias: String,
}

impl Track {
    /// Accepts both the "song" shape (`ar`/`al`/`dt`) and the "newsong" wrapper
    /// (`{ id, name, picUrl, song: { ... } }`).
    pub fn from_json(v: &Value) -> Option<Track> {
        let inner = v.get("song").filter(|x| x.is_object()).unwrap_or(v);
        let id = u(v, "id").max(u(inner, "id"));
        if id == 0 {
            return None;
        }

        let mut names = Vec::new();
        let mut ids = Vec::new();
        if let Some(list) = inner
            .get("ar")
            .or_else(|| inner.get("artists"))
            .and_then(Value::as_array)
        {
            for artist in list {
                names.push(s(artist, "name"));
                ids.push(u(artist, "id"));
            }
        }

        let album = inner.get("al").or_else(|| inner.get("album"));
        let cover = s(v, "picUrl");
        let cover = if cover.is_empty() {
            album.map(|a| s(a, "picUrl")).unwrap_or_default()
        } else {
            cover
        };

        let mut alias = joined(inner, "alia");
        if alias.is_empty() {
            alias = joined(inner, "tns");
        }

        Some(Track {
            id,
            name: {
                let n = s(v, "name");
                if n.is_empty() {
                    s(inner, "name")
                } else {
                    n
                }
            },
            artists: names
                .into_iter()
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
                .join(" / "),
            artist_ids: ids,
            album: album.map(|a| s(a, "name")).unwrap_or_default(),
            album_id: album.map(|a| u(a, "id")).unwrap_or_default(),
            cover,
            duration: u(inner, "dt").max(u(inner, "duration")),
            explicit: b(inner, "explicit"),
            fee: i(inner, "fee") as i32,
            alias,
        })
    }

    pub fn duration_seconds(&self) -> u64 {
        self.duration / 1000
    }

    /// Display object for list rows. `cover_asset` is the cache key of the
    /// downloaded cover (empty string when nothing was downloaded).
    pub fn to_view(&self, cover_asset: &str, liked: bool) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "artists": self.artists,
            "album": self.album,
            "albumId": self.album_id,
            "cover": cover_asset,
            "duration": self.duration_seconds(),
            "durationText": fmt_duration(self.duration),
            "explicit": self.explicit,
            "liked": liked,
            "alias": self.alias,
        })
    }
}

pub fn fmt_duration(ms: u64) -> String {
    let total = ms / 1000;
    format!("{:02}:{:02}", total / 60, total % 60)
}

// ---------------------------------------------------------------------------
// Playlist
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u64,
    pub name: String,
    pub cover: String,
    pub track_count: u64,
    pub play_count: u64,
    pub creator: String,
    pub creator_id: u64,
    pub description: String,
    pub subscribed: bool,
}

impl Playlist {
    pub fn from_json(v: &Value) -> Option<Playlist> {
        let id = u(v, "id");
        if id == 0 {
            return None;
        }
        let creator = v.get("creator").cloned().unwrap_or(Value::Null);
        Some(Playlist {
            id,
            name: s(v, "name"),
            // Playlist briefs from /weapi/personalized/playlist (and search)
            // use `picUrl`, while playlist detail uses `coverImgUrl`.
            cover: first_non_empty(&[s(v, "picUrl"), s(v, "coverImgUrl")]),
            track_count: u(v, "trackCount").max(u(v, "songCount")),
            play_count: u(v, "playCount").max(u(v, "playcount")),
            creator: s(&creator, "nickname"),
            creator_id: u(&creator, "userId"),
            description: s(v, "description"),
            subscribed: b(v, "subscribed"),
        })
    }

    pub fn to_view(&self, cover_asset: &str) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "cover": cover_asset,
            "trackCount": self.track_count,
            "playCount": self.play_count,
            "creator": self.creator,
            "creatorId": self.creator_id,
            "subscribed": self.subscribed,
        })
    }
}

// ---------------------------------------------------------------------------
// Album
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Album {
    pub id: u64,
    pub name: String,
    pub cover: String,
    pub artist: String,
    pub artist_id: u64,
    pub publish_time: i64,
    pub description: String,
    pub track_count: u64,
}

impl Album {
    pub fn from_json(v: &Value) -> Option<Album> {
        let id = u(v, "id");
        if id == 0 {
            return None;
        }
        let artist = v.get("artist").cloned().unwrap_or(Value::Null);
        Some(Album {
            id,
            name: s(v, "name"),
            cover: s(v, "picUrl"),
            artist: s(&artist, "name"),
            artist_id: u(&artist, "id"),
            publish_time: i(v, "publishTime"),
            description: s(v, "description"),
            track_count: u(v, "size").max(u(v, "trackCount")),
        })
    }

    pub fn publish_date(&self) -> String {
        if self.publish_time <= 0 {
            return String::new();
        }
        // NetEase returns epoch millis; we only need yyyy-mm-dd, so a tiny civil
        // date conversion keeps us free of a chrono dependency.
        let days = self.publish_time / 1000 / 86_400;
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}")
    }

    pub fn to_view(&self, cover_asset: &str) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "cover": cover_asset,
            "artist": self.artist,
            "artistId": self.artist_id,
            "publishDate": self.publish_date(),
            "description": self.description,
            "trackCount": self.track_count,
        })
    }
}

/// Howard Hinnant's `civil_from_days` (proleptic Gregorian, no dependencies).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// ---------------------------------------------------------------------------
// Artist / User
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Artist {
    pub id: u64,
    pub name: String,
    pub cover: String,
    pub album_count: u64,
    pub fan_count: u64,
    pub brief: String,
}

impl Artist {
    pub fn from_json(v: &Value) -> Option<Artist> {
        let id = u(v, "id");
        if id == 0 {
            return None;
        }
        Some(Artist {
            id,
            name: s(v, "name"),
            cover: first_non_empty(&[s(v, "picUrl"), s(v, "img1v1Url"), s(v, "cover")]),
            album_count: u(v, "albumSize"),
            fan_count: u(v, "fansCount").max(u(v, "followedCount")),
            brief: s(v, "briefDesc"),
        })
    }

    pub fn to_view(&self, cover_asset: &str) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "cover": cover_asset,
            "albumCount": self.album_count,
            "fanCount": self.fan_count,
            "brief": self.brief,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct User {
    pub id: u64,
    pub name: String,
    pub avatar: String,
    pub signature: String,
    pub followers: u64,
    pub follows: u64,
    pub playlist_count: u64,
    pub vip: bool,
}

impl User {
    pub fn from_json(v: &Value) -> Option<User> {
        let id = u(v, "userId").max(u(v, "id"));
        if id == 0 {
            return None;
        }
        let vip = v
            .get("vipType")
            .and_then(Value::as_i64)
            .map(|t| t > 0)
            .unwrap_or(false);
        Some(User {
            id,
            name: s(v, "nickname"),
            avatar: s(v, "avatarUrl"),
            signature: s(v, "signature"),
            followers: u(v, "followeds").max(u(v, "followers")),
            follows: u(v, "follows"),
            playlist_count: u(v, "playlistCount"),
            vip,
        })
    }

    pub fn to_view(&self, avatar_asset: &str) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "avatar": avatar_asset,
            "signature": self.signature,
            "followers": self.followers,
            "follows": self.follows,
            "playlistCount": self.playlist_count,
            "vip": self.vip,
        })
    }
}

// ---------------------------------------------------------------------------
// Lyrics
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
    #[serde(default)]
    pub translation: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrackLyrics {
    pub lines: Vec<LyricLine>,
    pub has_translation: bool,
}

impl TrackLyrics {
    pub fn to_view(&self) -> Value {
        let lines: Vec<Value> = self
            .lines
            .iter()
            .map(|l| {
                json!({
                    "t": l.time_ms,
                    "text": l.text,
                    "tr": l.translation,
                })
            })
            .collect();
        json!({ "lines": lines, "hasTranslation": self.has_translation })
    }

    /// Index of the line that should be highlighted at `position_ms`.
    pub fn active_index(&self, position_ms: u64) -> i64 {
        if self.lines.is_empty() {
            return -1;
        }
        let mut idx: i64 = -1;
        for (i, line) in self.lines.iter().enumerate() {
            if line.time_ms <= position_ms {
                idx = i as i64;
            } else {
                break;
            }
        }
        idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_song_shape() {
        let v = json!({
            "id": 42,
            "name": "晴天",
            "ar": [{"id": 1, "name": "周杰伦"}],
            "al": {"id": 7, "name": "叶惠美", "picUrl": "http://p1.music.126.net/x.jpg"},
            "dt": 269000,
            "alia": ["Sunny Day"]
        });
        let t = Track::from_json(&v).unwrap();
        assert_eq!(t.id, 42);
        assert_eq!(t.artists, "周杰伦");
        assert_eq!(t.album, "叶惠美");
        assert_eq!(t.album_id, 7);
        assert!(t.cover.starts_with("http://"));
        assert_eq!(t.duration_seconds(), 269);
        assert_eq!(t.alias, "Sunny Day");
    }

    #[test]
    fn parses_newsong_wrapper() {
        let v = json!({
            "id": 9,
            "name": "夜曲",
            "picUrl": "https://p2.music.126.net/y.jpg",
            "song": {"id": 9, "name": "夜曲", "ar": [{"id": 2, "name": "周杰伦"}],
                     "al": {"id": 8, "name": "十一月的萧邦"}, "dt": 200000}
        });
        let t = Track::from_json(&v).unwrap();
        assert_eq!(t.album, "十一月的萧邦");
        assert!(!t.cover.is_empty());
    }

    #[test]
    fn playlist_brief_reads_pic_url_cover() {
        let v = json!({
            "id": 42,
            "name": "Daily Mix",
            "picUrl": "https://p1.music.126.net/a.jpg?param=140y140",
            "playCount": 12345,
            "trackCount": 30
        });
        let p = Playlist::from_json(&v).unwrap();
        assert_eq!(p.cover, "https://p1.music.126.net/a.jpg?param=140y140");
        assert_eq!(p.play_count, 12345);

        let detail = json!({
            "id": 43,
            "name": "Detail",
            "coverImgUrl": "https://p2.music.126.net/b.jpg"
        });
        assert_eq!(
            Playlist::from_json(&detail).unwrap().cover,
            "https://p2.music.126.net/b.jpg"
        );
    }

    #[test]
    fn image_urls_get_normalized_and_resized() {
        assert_eq!(
            normalize_image_url("http://p1.music.126.net/a.jpg?param=100y100"),
            "https://p1.music.126.net/a.jpg"
        );
        assert_eq!(
            resized("https://p1.music.126.net/a.jpg", 192),
            "https://p1.music.126.net/a.jpg?param=192y192"
        );
    }

    #[test]
    fn civil_date_conversion() {
        // 2024-02-29 == day 19782 since epoch
        let (y, m, d) = civil_from_days(19782);
        assert_eq!((y, m, d), (2024, 2, 29));
    }

    #[test]
    fn active_lyric_line_tracks_position() {
        let lyrics = TrackLyrics {
            lines: vec![
                LyricLine {
                    time_ms: 0,
                    text: "a".into(),
                    translation: String::new(),
                },
                LyricLine {
                    time_ms: 1000,
                    text: "b".into(),
                    translation: String::new(),
                },
                LyricLine {
                    time_ms: 5000,
                    text: "c".into(),
                    translation: String::new(),
                },
            ],
            has_translation: false,
        };
        assert_eq!(lyrics.active_index(0), 0);
        assert_eq!(lyrics.active_index(999), 0);
        assert_eq!(lyrics.active_index(1000), 1);
        assert_eq!(lyrics.active_index(9999), 2);
    }
}
