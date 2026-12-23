//! High level API surface — mirrors `Cirrus.Network/Api/**` one-to-one, but
//! flattened into a single `Api` type (Rust has no partial classes, and the
//! grouping in .NET only exists to organise `[MusicApi]` attributes).

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::crypto;
use crate::error::{Error, Result};
use crate::lyrics;
use crate::model::{Album, Artist, Playlist, Track, TrackLyrics, User};
use crate::session::Session;

const HOST_MAIN: &str = "https://music.163.com";
const HOST_INTERFACE: &str = "https://interface.music.163.com";
const HOST_INTERFACE3: &str = "https://interface3.music.163.com";

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                          (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36 Edg/122.0.0.0";

/// Codes NetEase uses for "fine" — same list as
/// `Cirrus.Network/Primitives/Constants.cs`.
const SUCCESS_CODES: [i64; 5] = [200, 201, 302, 400, 502];

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default()
}

fn urlencode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn truncate(text: &str) -> String {
    text.chars().take(240).collect()
}

fn as_array(v: &Value, key: &str) -> Vec<Value> {
    v.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// `/api/v6/playlist/detail` → `/weapi/v6/playlist/detail`
fn weapi_path(api_path: &str) -> String {
    if let Some(rest) = api_path.strip_prefix("/api") {
        format!("/weapi{rest}")
    } else if api_path.starts_with("/weapi") {
        api_path.to_string()
    } else {
        format!("/weapi{api_path}")
    }
}

/// `/api/song/lyric/v1` → `(/eapi/song/lyric/v1, interface3)`
fn eapi_target(api_path: &str) -> (String, &'static str) {
    let host = if api_path.contains("/song/lyric") {
        HOST_INTERFACE3
    } else {
        HOST_INTERFACE
    };
    let rest = api_path.strip_prefix("/api").unwrap_or(api_path);
    (format!("/eapi{rest}"), host)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrState {
    Expired,
    Waiting,
    Scanned,
    Confirmed,
}

#[derive(Debug, Default, Clone)]
pub struct SearchResult {
    pub songs: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub users: Vec<User>,
}

/// Which audio quality to ask for. Mirrors `Cirrus.Models.Shared.Track.AudioQuality`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioQuality {
    Standard,
    Higher,
    Lossless,
    HiRes,
    Spatial,
    Surround,
    Master,
}

impl AudioQuality {
    pub fn level(self) -> &'static str {
        match self {
            AudioQuality::Standard => "standard",
            AudioQuality::Higher => "exhigh",
            AudioQuality::Lossless => "lossless",
            AudioQuality::HiRes => "hires",
            AudioQuality::Spatial => "jyeffect",
            AudioQuality::Surround => "sky",
            AudioQuality::Master => "jymaster",
        }
    }

    /// i18n key resolved through the loaded language packs (`quality.*`).
    pub fn label(self) -> &'static str {
        match self {
            AudioQuality::Standard => "quality.standard",
            AudioQuality::Higher => "quality.higher",
            AudioQuality::Lossless => "quality.lossless",
            AudioQuality::HiRes => "quality.hires",
            AudioQuality::Spatial => "quality.spatial",
            AudioQuality::Surround => "quality.surround",
            AudioQuality::Master => "quality.master",
        }
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            0 => AudioQuality::Standard,
            1 => AudioQuality::Higher,
            2 => AudioQuality::Lossless,
            3 => AudioQuality::HiRes,
            4 => AudioQuality::Spatial,
            5 => AudioQuality::Surround,
            _ => AudioQuality::Master,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            AudioQuality::Standard => 0,
            AudioQuality::Higher => 1,
            AudioQuality::Lossless => 2,
            AudioQuality::HiRes => 3,
            AudioQuality::Spatial => 4,
            AudioQuality::Surround => 5,
            AudioQuality::Master => 6,
        }
    }
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

pub struct Api {
    agent: ureq::Agent,
    session: Mutex<Session>,
}

impl Default for Api {
    fn default() -> Self {
        Self::new()
    }
}

impl Api {
    pub fn new() -> Self {
        Self::with_session(Session::new())
    }

    pub fn with_session(session: Session) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(USER_AGENT)
            .build();
        Self {
            agent,
            session: Mutex::new(session),
        }
    }

    pub fn session(&self) -> Session {
        self.session.lock().unwrap().clone()
    }

    pub fn set_session(&self, session: Session) {
        *self.session.lock().unwrap() = session;
    }

    pub fn is_logged_in(&self) -> bool {
        self.session.lock().unwrap().is_logged_in()
    }

    pub fn user_id(&self) -> Option<u64> {
        self.session
            .lock()
            .unwrap()
            .get("__uid")
            .and_then(|v| v.parse().ok())
    }

    // -- transport ---------------------------------------------------------

    fn ensure_ok(v: &Value) -> Result<()> {
        if let Some(code) = v.get("code").and_then(Value::as_i64) {
            if !SUCCESS_CODES.contains(&code) {
                let message = v
                    .get("message")
                    .or_else(|| v.get("msg"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                return Err(Error::Api {
                    code: code as i32,
                    message,
                });
            }
        }
        Ok(())
    }

    fn post_form(&self, url: &str, form: &[(&str, String)], cookie_header: &str) -> Result<Value> {
        let body = form
            .iter()
            .map(|(k, v)| format!("{}={}", urlencode(k), urlencode(v)))
            .collect::<Vec<_>>()
            .join("&");

        let request = self
            .agent
            .post(url)
            .set("Content-Type", "application/x-www-form-urlencoded")
            .set("Cookie", cookie_header)
            .set("Referer", "https://music.163.com")
            .set("Accept", "*/*")
            .set("Accept-Language", "zh-CN,zh;q=0.9");

        // ureq treats 4xx/5xx as `Err(Status)`; NetEase still puts a JSON
        // `code` in those bodies, so unwrap and let `ensure_ok` decide.
        let response = match request.send_string(&body) {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(e.into()),
        };

        let set_cookies: Vec<String> = response
            .all("set-cookie")
            .into_iter()
            .map(str::to_string)
            .collect();
        if !set_cookies.is_empty() {
            self.session
                .lock()
                .unwrap()
                .apply_set_cookies(set_cookies.iter());
        }

        let text = response
            .into_string()
            .map_err(|e| Error::Network(e.to_string()))?;
        let raw = crypto::eapi_decrypt_if_needed(text.as_bytes());
        let decoded = String::from_utf8_lossy(&raw).into_owned();

        let value: Value = serde_json::from_str(&decoded)
            .map_err(|e| Error::Json(format!("{e} (body: {})", truncate(&decoded))))?;
        Self::ensure_ok(&value)?;
        Ok(value)
    }

    fn cookie_header(&self, extra: &[(&str, &str)]) -> String {
        self.session.lock().unwrap().header(extra)
    }

    /// WEAPI POST. `api_path` starts with `/api` (or `/weapi`).
    pub fn weapi(&self, api_path: &str, body: Value) -> Result<Value> {
        let csrf = self.session.lock().unwrap().csrf();
        let cookie = self.cookie_header(&[]);
        let map = match body {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        let payload = crypto::weapi_encrypt(&map, &csrf)?;
        let url = format!("{HOST_MAIN}{}", weapi_path(api_path));
        let form = [
            ("params", payload.params),
            ("encSecKey", payload.enc_sec_key),
        ];
        self.post_form(&url, &form, &cookie)
    }

    /// EAPI POST. `api_path` must be the `/api/...` form used for the digest.
    pub fn eapi(&self, api_path: &str, body: Value, extra: &[(&str, &str)]) -> Result<Value> {
        let (path, host) = eapi_target(api_path);
        let embedded = self.embedded_headers(extra);
        let cookie = embedded
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");

        let mut payload = match body {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        let header_obj: Map<String, Value> = embedded
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        payload.insert("header".into(), Value::Object(header_obj));

        let params = crypto::eapi_encrypt(api_path, &Value::Object(payload))?;
        let url = format!("{host}{path}");
        self.post_form(&url, &[("params", params)], &cookie)
    }

    /// The `header`/`Cookie` pairs EAPI expects (see `EapiHandler`). Values come
    /// from the cookie jar; `extra` wins, e.g. `os=android`.
    fn embedded_headers(&self, extra: &[(&str, &str)]) -> Vec<(String, String)> {
        let session = self.session.lock().unwrap();
        let pick = |key: &str, fallback: &str| -> String {
            if let Some((_, v)) = extra.iter().find(|(k, _)| *k == key) {
                return (*v).to_string();
            }
            session
                .get(key)
                .map(str::to_string)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };

        let mut pairs = vec![
            ("osver".to_string(), pick("osver", "")),
            ("deviceId".to_string(), pick("deviceId", "")),
            ("appver".to_string(), pick("appver", "8.10.10")),
            ("versioncode".to_string(), pick("versioncode", "140")),
            ("mobilename".to_string(), pick("mobilename", "")),
            (
                "buildver".to_string(),
                pick("buildver", &format!("{}", now_millis() / 1000)),
            ),
            ("resolution".to_string(), pick("resolution", "1920x1080")),
            ("__csrf".to_string(), session.csrf()),
            ("os".to_string(), pick("os", "android")),
            ("channel".to_string(), pick("channel", "")),
            (
                "requestId".to_string(),
                format!("{}_{:04}", now_millis(), (now_millis() % 1000) as u32),
            ),
        ];

        if let Some(token) = session.music_u() {
            pairs.push(("MUSIC_U".into(), token.to_string()));
        }
        if let Some(token) = session.get("MUSIC_A") {
            pairs.push(("MUSIC_A".into(), token.to_string()));
        }
        pairs
    }

    // -- authentication ----------------------------------------------------

    /// `/api/w/nuser/account/get` — `None` when not logged in.
    pub fn login_status(&self) -> Result<Option<User>> {
        let v = self.weapi("/api/w/nuser/account/get", json!({}))?;
        Ok(v.get("profile").and_then(User::from_json))
    }

    pub fn current_user(&self) -> Result<Option<User>> {
        let v = self.weapi("/api/nuser/account/get", json!({}))?;
        Ok(v.get("profile").and_then(User::from_json))
    }

    /// Step 1 of QR login: the unikey the QR code encodes.
    pub fn qr_key(&self) -> Result<String> {
        let v = self.weapi("/api/login/qrcode/unikey", json!({ "type": 1 }))?;
        v.get("unikey")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| Error::Api {
                code: -1,
                message: "未取得二维码 key".into(),
            })
    }

    /// Step 2: poll the scan state.
    pub fn qr_check(&self, key: &str) -> Result<QrState> {
        let v = self.weapi(
            "/api/login/qrcode/client/login",
            json!({ "key": key, "type": 1 }),
        )?;
        Ok(match v.get("code").and_then(Value::as_i64).unwrap_or(801) {
            800 => QrState::Expired,
            802 => QrState::Scanned,
            803 => QrState::Confirmed,
            _ => QrState::Waiting,
        })
    }

    pub fn logout(&self) -> Result<()> {
        let _ = self.weapi("/api/logout", json!({}))?;
        self.session.lock().unwrap().clear();
        Ok(())
    }

    // -- playback ----------------------------------------------------------

    /// Resolves a playable audio URL (`/api/song/enhance/player/url/v1`).
    pub fn song_url(&self, track_id: u64, quality: AudioQuality) -> Result<String> {
        let mut body = json!({
            "ids": format!("[{track_id}]"),
            "level": quality.level(),
            "encodeType": "flac",
        });
        if quality == AudioQuality::Surround {
            body["immerseType"] = json!("c51");
        }
        let v = self.eapi(
            "/api/song/enhance/player/url/v1",
            body,
            &[("os", "android"), ("appver", "8.10.05")],
        )?;
        v.get("data")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("url"))
            .and_then(Value::as_str)
            .filter(|u| !u.is_empty())
            .map(str::to_string)
            .ok_or_else(|| Error::Other("该歌曲当前音质不可播放（可能需要会员或已下架）".into()))
    }

    pub fn lyrics(&self, track_id: u64) -> Result<TrackLyrics> {
        let v = self.eapi(
            "/api/song/lyric/v1",
            json!({
                "id": track_id,
                "cp": false,
                "tv": 0, "lv": 0, "rv": 0, "kv": 0, "yv": 0, "ytv": 0, "yrv": 0
            }),
            &[],
        )?;
        Ok(lyrics::from_response(&v))
    }

    // -- catalogue ---------------------------------------------------------

    pub fn song_detail(&self, ids: &[u64]) -> Result<Vec<Track>> {
        let payload: Vec<Value> = ids.iter().map(|id| json!({ "id": id })).collect();
        let c = serde_json::to_string(&payload).unwrap_or_else(|_| "[]".into());
        let v = self.weapi("/api/v3/song/detail", json!({ "c": c }))?;
        Ok(as_array(&v, "songs")
            .iter()
            .filter_map(Track::from_json)
            .collect())
    }

    pub fn playlist_detail(&self, id: u64) -> Result<(Playlist, Vec<Track>)> {
        let v = self.weapi(
            "/api/v6/playlist/detail",
            json!({ "id": id, "n": 100_000, "s": 8 }),
        )?;
        let playlist_json = v.get("playlist").ok_or_else(|| Error::Api {
            code: -1,
            message: "歌单不存在".into(),
        })?;
        let playlist = Playlist::from_json(playlist_json).ok_or_else(|| Error::Api {
            code: -1,
            message: "歌单数据无效".into(),
        })?;
        let tracks = as_array(playlist_json, "tracks")
            .iter()
            .filter_map(Track::from_json)
            .collect();
        Ok((playlist, tracks))
    }

    pub fn personalized_playlists(&self, limit: i32) -> Result<Vec<Playlist>> {
        let v = self.weapi(
            "/weapi/personalized/playlist",
            json!({ "limit": limit, "total": true, "n": 1000 }),
        )?;
        Ok(as_array(&v, "result")
            .iter()
            .filter_map(Playlist::from_json)
            .collect())
    }

    pub fn personalized_newsongs(&self, limit: i32) -> Result<Vec<Track>> {
        let v = self.weapi(
            "/api/personalized/newsong",
            json!({ "type": "recommend", "limit": limit, "areaId": 0 }),
        )?;
        Ok(as_array(&v, "result")
            .iter()
            .filter_map(Track::from_json)
            .collect())
    }

    pub fn daily_songs(&self) -> Result<Vec<Track>> {
        let v = self.weapi("/api/v3/discovery/recommend/songs", json!({}))?;
        let items = v
            .get("data")
            .map(|d| as_array(d, "dailySongs"))
            .unwrap_or_default();
        Ok(items.iter().filter_map(Track::from_json).collect())
    }

    pub fn toplists(&self) -> Result<Vec<Playlist>> {
        let v = self.weapi("/api/toplist/detail", json!({}))?;
        Ok(as_array(&v, "list")
            .iter()
            .filter_map(Playlist::from_json)
            .collect())
    }

    pub fn album_detail(&self, id: u64) -> Result<(Album, Vec<Track>)> {
        let v = self.weapi(&format!("/weapi/v1/album/{id}"), json!({}))?;
        let album_json = v.get("album").ok_or_else(|| Error::Api {
            code: -1,
            message: "专辑不存在".into(),
        })?;
        let album = Album::from_json(album_json).ok_or_else(|| Error::Api {
            code: -1,
            message: "专辑数据无效".into(),
        })?;
        let tracks = as_array(&v, "songs")
            .iter()
            .filter_map(Track::from_json)
            .collect();
        Ok((album, tracks))
    }

    pub fn artist_detail(&self, id: u64) -> Result<(Artist, Vec<Track>)> {
        let v = self.weapi(&format!("/api/v1/artist/{id}"), json!({}))?;
        let artist_json = v.get("artist").ok_or_else(|| Error::Api {
            code: -1,
            message: "歌手不存在".into(),
        })?;
        let artist = Artist::from_json(artist_json).ok_or_else(|| Error::Api {
            code: -1,
            message: "歌手数据无效".into(),
        })?;
        let tracks = as_array(&v, "hotSongs")
            .iter()
            .filter_map(Track::from_json)
            .collect();
        Ok((artist, tracks))
    }

    pub fn user_detail(&self, id: u64) -> Result<User> {
        let v = self.weapi(&format!("/weapi/v1/user/detail/{id}"), json!({}))?;
        v.get("profile")
            .and_then(User::from_json)
            .ok_or_else(|| Error::Api {
                code: -1,
                message: "用户不存在".into(),
            })
    }

    pub fn user_playlists(&self, uid: u64) -> Result<Vec<Playlist>> {
        let v = self.weapi(
            "/api/user/playlist",
            json!({ "uid": uid, "limit": 1000, "offset": 0, "includeVideo": true }),
        )?;
        Ok(as_array(&v, "playlist")
            .iter()
            .filter_map(Playlist::from_json)
            .collect())
    }

    /// `kind` ∈ `song | album | artist | playlist | user`, using the cloud
    /// search endpoint (`eapi /api/cloudsearch/pc`) exactly like Cirrus'
    /// `Search/CloudSearchApi`.
    pub fn search(
        &self,
        keyword: &str,
        kind: &str,
        offset: i32,
        limit: i32,
    ) -> Result<SearchResult> {
        let type_code = match kind {
            "album" => 10,
            "artist" => 100,
            "playlist" => 1000,
            "user" => 1002,
            _ => 1,
        };
        let v = self.eapi(
            "/api/cloudsearch/pc",
            json!({
                "s": keyword,
                "type": type_code,
                "limit": limit,
                "offset": offset
            }),
            &[],
        )?;

        let result = v.get("result").cloned().unwrap_or(Value::Null);
        Ok(SearchResult {
            songs: as_array(&result, "songs")
                .iter()
                .filter_map(Track::from_json)
                .collect(),
            playlists: as_array(&result, "playlists")
                .iter()
                .filter_map(Playlist::from_json)
                .collect(),
            albums: as_array(&result, "albums")
                .iter()
                .filter_map(Album::from_json)
                .collect(),
            artists: as_array(&result, "artists")
                .iter()
                .filter_map(Artist::from_json)
                .collect(),
            users: as_array(&result, "userprofiles")
                .iter()
                .filter_map(User::from_json)
                .collect(),
        })
    }

    // -- library -----------------------------------------------------------

    pub fn like_list(&self, uid: u64) -> Result<Vec<u64>> {
        let v = self.weapi("/api/song/like/get", json!({ "uid": uid }))?;
        Ok(as_array(&v, "ids")
            .iter()
            .filter_map(Value::as_u64)
            .collect())
    }

    pub fn set_like(&self, track_id: u64, like: bool) -> Result<()> {
        let _ = self.weapi(
            "/api/radio/like",
            json!({
                "alg": "itembased",
                "trackId": track_id,
                "like": like,
                "time": 3
            }),
        )?;
        Ok(())
    }

    pub fn cloud_tracks(&self) -> Result<Vec<Track>> {
        let v = self.weapi("/api/v1/cloud/get", json!({ "limit": 200, "offset": 0 }))?;
        Ok(as_array(&v, "data")
            .iter()
            .map(|item| {
                let mut object = item.clone();
                if !object.get("song").map(Value::is_object).unwrap_or(false) {
                    // Cloud items expose `simpleSong`; synthesise a `song` node
                    // so the shared Track mapper can be reused.
                    if let Some(simple) = item.get("simpleSong") {
                        object["song"] = simple.clone();
                    }
                }
                object
            })
            .filter_map(|v| Track::from_json(&v))
            .collect())
    }

    pub fn play_history(&self, uid: u64) -> Result<Vec<Track>> {
        let v = self.weapi(
            "/api/v1/play/record",
            json!({ "uid": uid, "type": 1, "limit": 100 }),
        )?;
        Ok(as_array(&v, "allData")
            .iter()
            .filter_map(|entry| {
                let song = entry.get("song")?;
                let mut object = song.clone();
                if let Some(play_count) = entry.get("playCount") {
                    object["playCount"] = play_count.clone();
                }
                Track::from_json(&object)
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapi_path_rewrite() {
        assert_eq!(
            weapi_path("/api/v6/playlist/detail"),
            "/weapi/v6/playlist/detail"
        );
        assert_eq!(
            weapi_path("/weapi/personalized/playlist"),
            "/weapi/personalized/playlist"
        );
    }

    #[test]
    fn eapi_target_uses_matching_host() {
        let (path, host) = eapi_target("/api/song/lyric/v1");
        assert_eq!(path, "/eapi/song/lyric/v1");
        assert_eq!(host, HOST_INTERFACE3);

        let (path, host) = eapi_target("/api/song/enhance/player/url/v1");
        assert_eq!(path, "/eapi/song/enhance/player/url/v1");
        assert_eq!(host, HOST_INTERFACE);
    }

    #[test]
    fn form_encoding_escapes_base64() {
        assert_eq!(urlencode("a+b/c="), "a%2Bb%2Fc%3D");
        assert_eq!(urlencode("a b"), "a+b");
    }

    #[test]
    fn quality_roundtrip() {
        for q in [
            AudioQuality::Standard,
            AudioQuality::Higher,
            AudioQuality::Lossless,
            AudioQuality::HiRes,
        ] {
            assert_eq!(AudioQuality::from_index(q.index()), q);
        }
        assert_eq!(AudioQuality::Lossless.level(), "lossless");
    }
}
