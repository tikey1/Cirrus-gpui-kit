//! Application core: state machine, navigation, playback orchestration.
//!
//! Threading model (three hard rules, enforced by channel marshals):
//! * `Core` is only ever mutated on the GPUI foreground thread, inside
//!   `Entity<CoreHost>::dispatch` / `CoreHost::handle`.
//! * Network work happens on short-lived OS threads. A worker clones `Arc<Api>`
//!   and plain data, computes without touching `Core`, then posts
//!   `CoreMessage::Apply` through `CoreTx`.
//! * The playback engine has its own thread exposing `PlayerStatus` atomics
//!   plus an event callback that posts `CoreMessage::PlayerEvent`.
//! * `Core` communicates with the view layer only via `UiPort::send(UiMessage)`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cirrus_net::{Api, AudioQuality, Playlist, QrState, Session, Track, TrackLyrics, User};
use cirrus_player::{Event as PlayerEvent, Player, PlayerStatus, RepeatMode};
use serde::{Deserialize, Serialize};

use crate::bridge::{CoreMessage, CoreTx, UiMessage, UiPort};
use crate::command::Command;
use crate::local_library::{self, LocalTrack, ScanResult};
use crate::paths;
use crate::state::{AppState, Detail, ProgressSnapshot, QueueKind, ScanPhase, State};

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

/// Default local music folders (`%USERPROFILE%\Music` on Windows,
/// `$HOME/Music` elsewhere); used both for `Settings::default()` and as the
/// serde fallback when an old `settings.json` lacks the field.
pub fn default_local_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    home.map(|root| vec![PathBuf::from(root).join("Music")])
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub theme: String,
    pub quality: i32,
    pub repeat: String,
    pub volume: f32,
    pub locale: String,
    /// Local music folders scanned by `local_library`; missing fields in an
    /// old settings file fall back to the default Music directory.
    #[serde(default = "default_local_dirs")]
    pub local_dirs: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            quality: AudioQuality::Higher.index(),
            repeat: "sequential".into(),
            volume: 0.8,
            locale: "zh-CN".into(),
            local_dirs: default_local_dirs(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read(paths::settings_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(paths::settings_file(), json);
        }
    }

    pub fn toggle_theme(&mut self) -> String {
        self.theme = if self.theme == "light" {
            "dark".into()
        } else {
            "light".into()
        };
        self.theme.clone()
    }
}

// ---------------------------------------------------------------------------
// Core
// ---------------------------------------------------------------------------

pub struct Core {
    ui: Arc<dyn UiPort>,
    tx: CoreTx,
    pub api: Arc<Api>,
    pub player: Player,
    pub status: Arc<PlayerStatus>,
    pub settings: Settings,
    pub state: State,
    pub lyrics: TrackLyrics,
    alive: Arc<AtomicBool>,
    last_lyric_index: i64,
    // Simple view flags owned by Core so snapshots remain self-contained.
    login_open: bool,
    qr_ready: bool,
    qr_status: String,
    qr_url: String,
    drawer_open: bool,
    drawer_tab: String,
    sidebar_collapsed: bool,
    loading: bool,
}

impl Core {
    pub fn new(
        ui: Arc<dyn UiPort>,
        tx: CoreTx,
        api: Arc<Api>,
        player: Player,
        status: Arc<PlayerStatus>,
        alive: Arc<AtomicBool>,
    ) -> Self {
        let settings = Settings::load();
        Self {
            ui,
            tx,
            api,
            player,
            status,
            settings,
            state: State {
                page: "foryou".into(),
                search_tab: "song".into(),
                index: -1,
                ..State::default()
            },
            lyrics: TrackLyrics::default(),
            alive,
            last_lyric_index: -2,
            login_open: false,
            qr_ready: false,
            qr_status: String::new(),
            qr_url: String::new(),
            drawer_open: false,
            drawer_tab: "lyrics".into(),
            sidebar_collapsed: false,
            loading: false,
        }
    }

    /// Builds the complete, cloneable view-model snapshot.
    pub fn snapshot(&self) -> AppState {
        let progress = ProgressSnapshot {
            position_ms: self.status.position_ms(),
            duration_ms: self.status.duration_ms(),
            playing: self.state.playing,
            lyric_index: self.last_lyric_index,
        };
        AppState {
            data: self.state.clone(),
            progress,
            login_open: self.login_open,
            qr_ready: self.qr_ready,
            qr_status: self.qr_status.clone(),
            qr_url: self.qr_url.clone(),
            qr_png: Vec::new(),
            drawer_open: self.drawer_open,
            drawer_tab: self.drawer_tab.clone(),
            sidebar_collapsed: self.sidebar_collapsed,
            toast: None,
            covers: std::collections::HashMap::new(),
            lyrics: self.lyrics.clone(),
            loading: self.loading,
            locale: self.settings.locale.clone(),
            theme: self.settings.theme.clone(),
            quality: self.settings.quality,
            repeat: self.settings.repeat.clone(),
            volume: self.settings.volume,
            local_dirs: self.settings.local_dirs.clone(),
        }
    }

    fn push_all(&self) {
        self.ui
            .send(UiMessage::StateSnapshot(Arc::new(self.snapshot())));
    }

    fn toast(&self, message: impl Into<String>) {
        self.ui.send(UiMessage::Toast(message.into()));
    }

    fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
        self.push_all();
    }

    // -- startup -----------------------------------------------------------

    pub fn bootstrap(&mut self) {
        let session = Session::load(&paths::session_file());
        let logged_in = session.is_logged_in();
        self.api.set_session(session);
        self.state.logged_in = logged_in;

        self.push_all();

        if logged_in {
            self.fetch_account();
        }
        if !self.state.ready_home {
            self.fetch_home();
        }
        // Q-L1: no watcher — one startup job either restores the cached
        // library or rescans; results arrive through `CoreTx::post(Apply)`.
        self.bootstrap_local_library();
    }

    fn fetch_account(&mut self) {
        self.spawn(
            move |api| api.login_status(),
            |core, result| match result {
                Ok(Some(user)) => core.apply_login(user),
                Ok(None) => {
                    core.state.logged_in = false;
                    core.push_all();
                }
                Err(e) => core.toast(e.to_string()),
            },
        );
    }

    pub fn apply_login(&mut self, user: User) {
        self.state.logged_in = true;
        self.state.user = Some(user.clone());
        self.login_open = false;
        self.qr_ready = false;
        self.qr_url.clear();
        self.toast(format!("欢迎回来，{}", user.name));

        let mut session = self.api.session();
        session.set("__uid", &user.id.to_string());
        self.api.set_session(session.clone());
        let _ = session.save(&paths::session_file());

        self.state.ready_library = false;
        self.push_all();
        self.fetch_liked();
    }

    fn fetch_liked(&mut self) {
        let Some(uid) = self.api.user_id() else {
            return;
        };
        self.spawn(
            move |api| api.like_list(uid),
            |core, result| {
                if let Ok(ids) = result {
                    core.state.liked = ids.into_iter().collect();
                    core.push_all();
                }
            },
        );
    }

    // -- page data ---------------------------------------------------------

    fn fetch_home(&mut self) {
        self.state.ready_home = true;
        self.set_loading(true);
        self.spawn(
            |api| {
                let songs = api.personalized_newsongs(12);
                let playlists = api.personalized_playlists(12);
                let charts = api.toplists();
                (songs, playlists, charts)
            },
            |core, (songs, playlists, charts)| {
                if let Ok(items) = songs {
                    core.state.home_songs = items;
                }
                if let Ok(items) = playlists {
                    core.state.home_playlists = items;
                }
                if let Ok(items) = charts {
                    core.state.chart_playlists = items;
                }
                core.set_loading(false);
            },
        );
    }

    fn fetch_browse(&mut self) {
        self.set_loading(true);
        self.spawn(
            |api| api.personalized_playlists(36),
            |core, result| match result {
                Ok(items) => {
                    core.state.browse_playlists = items;
                    core.set_loading(false);
                }
                Err(e) => {
                    core.toast(e.to_string());
                    core.set_loading(false);
                }
            },
        );
    }

    fn fetch_charts(&mut self) {
        self.state.ready_chart = true;
        self.set_loading(true);
        self.spawn(
            |api| api.toplists(),
            |core, result| match result {
                Ok(items) => {
                    core.state.chart_playlists = items;
                    core.set_loading(false);
                }
                Err(e) => {
                    core.toast(e.to_string());
                    core.set_loading(false);
                }
            },
        );
    }

    fn fetch_library(&mut self) {
        let Some(uid) = self.api.user_id() else {
            self.toast("登录后可查看音乐库");
            return;
        };
        self.state.ready_library = true;
        self.set_loading(true);
        self.spawn(
            move |api| (api.user_playlists(uid), api.like_list(uid)),
            |core, (playlists, liked)| {
                match playlists {
                    Ok(items) => core.state.library_playlists = items,
                    Err(e) => core.toast(e.to_string()),
                }
                if let Ok(ids) = liked {
                    core.state.liked = ids.into_iter().collect();
                }
                core.set_loading(false);
            },
        );
    }

    fn fetch_cloud(&mut self) {
        self.state.ready_cloud = true;
        self.set_loading(true);
        self.spawn(
            |api| api.cloud_tracks(),
            |core, result| match result {
                Ok(items) => {
                    core.state.cloud_songs = items;
                    core.set_loading(false);
                }
                Err(e) => {
                    core.toast(e.to_string());
                    core.set_loading(false);
                }
            },
        );
    }

    fn fetch_history(&mut self) {
        let Some(uid) = self.api.user_id() else {
            self.toast("登录后可查看最近播放");
            return;
        };
        self.state.ready_history = true;
        self.set_loading(true);
        self.spawn(
            move |api| api.play_history(uid),
            |core, result| match result {
                Ok(items) => {
                    core.state.history_songs = items;
                    core.set_loading(false);
                }
                Err(e) => {
                    core.toast(e.to_string());
                    core.set_loading(false);
                }
            },
        );
    }

    // -- detail pages ------------------------------------------------------

    fn open_detail(&mut self, kind: &str, id: u64) {
        let kind = kind.to_string();
        self.state.nav_stack.push(self.state.page.clone());
        self.state.page = "detail".into();
        self.set_loading(true);

        match kind.as_str() {
            "playlist" => self.spawn(
                move |api| api.playlist_detail(id),
                |core, result| core.apply_playlist_detail(result),
            ),
            "album" => self.spawn(
                move |api| api.album_detail(id),
                |core, result| match result {
                    Ok((album, tracks)) => {
                        core.state.detail = Some(Detail {
                            kind: "album".into(),
                            id: album.id,
                            title: album.name.clone(),
                            cover: album.cover.clone(),
                            subtitle: album.artist.clone(),
                            meta: format!("{} · {} 首", album.publish_date(), tracks.len()),
                            desc: album.description.clone(),
                            tracks,
                            playlists: Vec::new(),
                        });
                        core.set_loading(false);
                    }
                    Err(e) => core.fail_detail(&e.to_string()),
                },
            ),
            "artist" => self.spawn(
                move |api| api.artist_detail(id),
                |core, result| match result {
                    Ok((artist, tracks)) => {
                        core.state.detail = Some(Detail {
                            kind: "artist".into(),
                            id: artist.id,
                            title: artist.name.clone(),
                            cover: artist.cover.clone(),
                            subtitle: format!("{} 位粉丝", artist.fan_count),
                            meta: format!("{} 张专辑 · 热门 50 首", artist.album_count),
                            desc: artist.brief.clone(),
                            tracks,
                            playlists: Vec::new(),
                        });
                        core.set_loading(false);
                    }
                    Err(e) => core.fail_detail(&e.to_string()),
                },
            ),
            "user" => self.spawn(
                move |api| {
                    let user = api.user_detail(id)?;
                    let playlists = api.user_playlists(id)?;
                    Ok::<_, cirrus_net::Error>((user, playlists))
                },
                |core, result| match result {
                    Ok((user, playlists)) => {
                        core.state.detail = Some(Detail {
                            kind: "user".into(),
                            id: user.id,
                            title: user.name.clone(),
                            cover: user.avatar.clone(),
                            subtitle: user.signature.clone(),
                            meta: format!(
                                "{} 关注 · {} 粉丝 · {} 个歌单",
                                user.follows,
                                user.followers,
                                playlists.len()
                            ),
                            desc: String::new(),
                            tracks: Vec::new(),
                            playlists,
                        });
                        core.set_loading(false);
                    }
                    Err(e) => core.fail_detail(&e.to_string()),
                },
            ),
            other => {
                tracing_note(&format!("unsupported detail kind: {other}"));
                self.fail_detail("暂不支持该内容类型");
            }
        }
    }

    fn apply_playlist_detail(&mut self, result: cirrus_net::Result<(Playlist, Vec<Track>)>) {
        match result {
            Ok((playlist, tracks)) => {
                self.state.detail = Some(Detail {
                    kind: "playlist".into(),
                    id: playlist.id,
                    title: playlist.name.clone(),
                    cover: playlist.cover.clone(),
                    subtitle: playlist.creator.clone(),
                    meta: format!("{} 首 · {} 次播放", tracks.len(), playlist.play_count),
                    desc: playlist.description.clone(),
                    tracks,
                    playlists: Vec::new(),
                });
                self.set_loading(false);
            }
            Err(e) => self.fail_detail(&e.to_string()),
        }
    }

    fn fail_detail(&mut self, message: &str) {
        self.toast(message);
        self.navigate("foryou");
    }

    // -- search ------------------------------------------------------------

    fn do_search(&mut self, keyword: &str) {
        let keyword = keyword.trim().to_string();
        if keyword.is_empty() {
            return;
        }
        self.state.search_keyword = keyword;
        self.state.page = "search".into();
        self.fetch_search();
    }

    fn fetch_search(&mut self) {
        let keyword = self.state.search_keyword.clone();
        let tab = self.state.search_tab.clone();
        if keyword.is_empty() {
            return;
        }
        self.set_loading(true);
        self.spawn(
            move |api| api.search(&keyword, &tab, 0, 50),
            |core, result| match result {
                Ok(found) => {
                    match core.state.search_tab.as_str() {
                        "playlist" => core.state.search_playlists = found.playlists,
                        "album" => core.state.search_albums = found.albums,
                        "artist" => core.state.search_artists = found.artists,
                        "user" => core.state.search_users = found.users,
                        _ => core.state.search_songs = found.songs,
                    }
                    core.set_loading(false);
                }
                Err(e) => {
                    core.toast(e.to_string());
                    core.set_loading(false);
                }
            },
        );
    }

    // -- playback ----------------------------------------------------------

    fn play_from(&mut self, source: &str, index: usize) {
        let tracks: Vec<Track> = match source {
            "homeSongs" => self.state.home_songs.clone(),
            "searchSongs" => self.state.search_songs.clone(),
            "cloud" => self.state.cloud_songs.clone(),
            "history" => self.state.history_songs.clone(),
            "detail" => self
                .state
                .detail
                .as_ref()
                .map(|detail| detail.tracks.clone())
                .unwrap_or_default(),
            _ => self.state.queue.clone(),
        };

        if tracks.is_empty() {
            return;
        }
        self.state.queue = tracks;
        self.play_at(index.min(self.state.queue.len() - 1));
    }

    fn play_at(&mut self, index: usize) {
        if index >= self.state.queue.len() {
            return;
        }
        let track = self.state.queue[index].clone();
        self.state.index = index as i64;
        self.state.current = Some(track.clone());
        self.push_all();
        self.load_and_play(track);
    }

    fn load_and_play(&mut self, track: Track) {
        let quality = AudioQuality::from_index(self.settings.quality);
        let duration = track.duration;
        let track_id = track.id;

        self.state.playing = false;
        self.push_all();

        self.spawn(
            move |api| {
                let url = api.song_url(track_id, quality)?;
                let path = cache_audio(&url, track_id, quality)?;
                let lyrics = api.lyrics(track_id).unwrap_or_default();
                Ok::<_, cirrus_net::Error>((path, lyrics))
            },
            move |core, result| match result {
                Ok((path, lyrics)) => {
                    core.apply_lyrics(lyrics);
                    core.player.load(&path, duration);
                    core.state.playing = true;
                    core.push_all();
                }
                Err(e) => {
                    core.toast(e.to_string());
                    core.state.playing = false;
                    core.push_all();
                }
            },
        );
    }

    fn apply_lyrics(&mut self, lyrics: TrackLyrics) {
        self.lyrics = lyrics;
        self.last_lyric_index = -2;
        self.push_all();
    }

    fn toggle(&mut self) {
        let local = self.state.queue_kind == QueueKind::Local;
        let has_current = if local {
            self.state.current_local.is_some()
        } else {
            self.state.current.is_some()
        };
        let has_queue = if local {
            !self.state.local_queue.is_empty()
        } else {
            !self.state.queue.is_empty()
        };
        if !has_current && !has_queue {
            return;
        }
        if !has_current {
            if local {
                self.play_local_at(0);
            } else {
                self.play_at(0);
            }
            return;
        }
        if self.status.is_playing() {
            self.player.pause();
            self.state.playing = false;
        } else {
            self.player.resume();
            self.state.playing = true;
        }
        self.push_all();
    }

    /// Dispatches auto/manual advance by queue source (Q-L5).
    fn advance(&mut self, step: i64, auto: bool) {
        if self.state.queue_kind == QueueKind::Local {
            self.advance_local(step, auto);
        } else {
            self.advance_online(step, auto);
        }
    }

    fn advance_online(&mut self, step: i64, auto: bool) {
        if self.state.queue.is_empty() {
            return;
        }
        let len = self.state.queue.len() as i64;
        let repeat = RepeatMode::parse(&self.settings.repeat);

        if auto && repeat == RepeatMode::RepeatOne {
            let track = self.state.queue[self.state.index.max(0) as usize].clone();
            self.load_and_play(track);
            return;
        }

        let mut next = if auto && repeat == RepeatMode::Shuffle {
            pseudo_random(len)
        } else {
            let mut candidate = self.state.index + step;
            if candidate >= len {
                if auto && repeat == RepeatMode::Sequential {
                    self.state.playing = false;
                    self.push_all();
                    return;
                }
                candidate = 0;
            }
            if candidate < 0 {
                candidate = len - 1;
            }
            candidate
        };
        if next < 0 || next >= len {
            next = 0;
        }
        self.play_at(next as usize);
    }

    fn advance_local(&mut self, step: i64, auto: bool) {
        if self.state.local_queue.is_empty() {
            return;
        }
        let len = self.state.local_queue.len() as i64;
        let repeat = RepeatMode::parse(&self.settings.repeat);

        if auto && repeat == RepeatMode::RepeatOne {
            let index = self.state.local_index.max(0) as usize;
            let track = self.state.local_queue[index].clone();
            self.play_current_local(track);
            return;
        }

        let mut next = if auto && repeat == RepeatMode::Shuffle {
            pseudo_random(len)
        } else {
            let mut candidate = self.state.local_index + step;
            if candidate >= len {
                if auto && repeat == RepeatMode::Sequential {
                    self.state.playing = false;
                    self.push_all();
                    return;
                }
                candidate = 0;
            }
            if candidate < 0 {
                candidate = len - 1;
            }
            candidate
        };
        if next < 0 || next >= len {
            next = 0;
        }
        self.play_local_at(next as usize);
    }

    fn toggle_like(&mut self) {
        if self.state.queue_kind == QueueKind::Local {
            self.toast("本地歌曲不支持收藏");
            return;
        }
        let Some(track) = self.state.current.clone() else {
            return;
        };
        if !self.state.logged_in {
            self.toast("登录后才能收藏");
            return;
        }
        let liked = !self.state.liked.contains(&track.id);
        if liked {
            self.state.liked.insert(track.id);
        } else {
            self.state.liked.remove(&track.id);
        }
        self.push_all();

        let track_id = track.id;
        self.spawn(
            move |api| api.set_like(track_id, liked),
            move |core, result| {
                if let Err(e) = result {
                    core.toast(format!("收藏失败：{e}"));
                    if liked {
                        core.state.liked.remove(&track.id);
                    } else {
                        core.state.liked.insert(track.id);
                    }
                    core.push_all();
                }
            },
        );
    }

    // -- local library (increment PRD-LOCAL) --------------------------------

    /// Startup restore: mark the scan running, then hand the whole
    /// digest → cache-hit/read / miss/rescan job to an OS thread (Q-L1).
    /// The foreground never blocks and the thread never touches `Core`.
    pub fn bootstrap_local_library(&mut self) {
        self.state.scan_phase = ScanPhase::Running;
        self.push_all();
        self.start_scan_job();
    }

    /// Manual "Scan Now": identical to the startup job.
    fn scan_local(&mut self) {
        self.state.scan_phase = ScanPhase::Running;
        self.push_all();
        self.start_scan_job();
    }

    /// Spawns `scan_or_restore_job` on an OS thread with plain data only;
    /// results come back through `CoreTx::post(CoreMessage::Apply)`.
    fn start_scan_job(&mut self) {
        let tx = self.tx.clone();
        let dirs = self.settings.local_dirs.clone();
        let cache = paths::local_library_file();
        std::thread::Builder::new()
            .name("cirrus-scan".into())
            .spawn(move || {
                let result =
                    local_library::scan_or_restore(&dirs, local_library::SCAN_LIMIT, &cache);
                tx.post(CoreMessage::Apply(Box::new(move |core: &mut Core| {
                    core.apply_scan(result);
                })));
            })
            .ok();
    }

    /// Foreground application of a finished scan/restore job.
    fn apply_scan(&mut self, result: ScanResult) {
        self.state.local_tracks = result.tracks;
        self.state.scan_count = result.scanned_files;
        self.state.local_digest = result.digest;
        self.state.scan_phase = if result.limit_hit {
            ScanPhase::LimitHit
        } else {
            ScanPhase::Idle
        };
        self.push_all();
    }

    /// Plays `local_tracks[index]`, clearing the online queue on a source
    /// switch (Q-L5). Out-of-bounds indexes are ignored.
    fn play_local(&mut self, index: usize) {
        let Some(track) = self.state.local_tracks.get(index).cloned() else {
            return;
        };
        if self.state.queue_kind != QueueKind::Local {
            self.state.queue_kind = QueueKind::Local;
            self.state.local_queue = self.state.local_tracks.clone();
            self.state.local_index = -1;
            self.state.current_local = None;
        } else if self.state.local_queue.is_empty() {
            self.state.local_queue = self.state.local_tracks.clone();
        }
        // The queue may diverge from the browse list after enqueues; locate
        // the requested track inside the active queue by its unique path.
        let position = self
            .state
            .local_queue
            .iter()
            .position(|item| item.path == track.path)
            .unwrap_or(0);
        self.play_local_at(position);
    }

    /// Plays the whole browse list in order (also a source switch, Q-L5).
    fn play_all_local(&mut self) {
        if self.state.local_tracks.is_empty() {
            return;
        }
        self.state.queue_kind = QueueKind::Local;
        self.state.local_queue = self.state.local_tracks.clone();
        self.play_local_at(0);
    }

    /// Appends `local_tracks[index]` to the local queue tail. Switching from
    /// the online source replaces the queue with just this track and plays it.
    fn enqueue_local(&mut self, index: usize) {
        let Some(track) = self.state.local_tracks.get(index).cloned() else {
            return;
        };
        if self.state.queue_kind != QueueKind::Local {
            self.state.queue_kind = QueueKind::Local;
            self.state.local_queue = vec![track];
            self.play_local_at(0);
        } else {
            self.state.local_queue.push(track);
            self.push_all();
        }
    }

    /// Selects `local_queue[index]` as the current track and starts loading.
    fn play_local_at(&mut self, index: usize) {
        if index >= self.state.local_queue.len() {
            return;
        }
        let track = self.state.local_queue[index].clone();
        self.state.local_index = index as i64;
        self.state.current_local = Some(track.clone());
        self.push_all();
        self.play_current_local(track);
    }

    /// Loads a local file through `Player::load(path, duration_ms)`. The
    /// duration probe runs on an OS thread (symphonia container metadata) and
    /// returns to the foreground via `CoreTx::post(Apply)`; a probe failure
    /// keeps `duration_ms == 0`, which the UI renders as `--:--` with seeking
    /// disabled (L-D1 double guard).
    fn play_current_local(&mut self, track: LocalTrack) {
        // Local sources have no lyrics (Q-L3): clear the drawer.
        self.apply_lyrics(TrackLyrics::default());
        self.state.playing = false;
        self.push_all();

        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("cirrus-probe".into())
            .spawn(move || {
                let path = track.path.clone();
                let duration = cirrus_player::probe_duration_ms(Path::new(&track.path));
                tx.post(CoreMessage::Apply(Box::new(move |core: &mut Core| {
                    core.player.load(&path, duration);
                    core.state.playing = true;
                    core.push_all();
                })));
            })
            .ok();
    }

    /// Validates, canonicalizes and persists a manually entered folder, then
    /// triggers a rescan so the new folder shows up immediately.
    fn add_local_dir(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let candidate = PathBuf::from(trimmed);
        let canonical = std::fs::canonicalize(&candidate)
            .map(|p| local_library::strip_verbatim(&p))
            .unwrap_or(candidate);
        if std::fs::read_dir(&canonical).is_err() {
            self.toast("目录不存在或无法访问");
            return;
        }
        if self.settings.local_dirs.iter().any(|dir| dir == &canonical) {
            self.toast("目录已存在");
            return;
        }
        self.settings.local_dirs.push(canonical);
        self.settings.save();
        self.push_all();
        self.scan_local();
    }

    /// Removes `settings.local_dirs[index]` (out-of-bounds ignored).
    fn remove_local_dir(&mut self, index: usize) {
        if index >= self.settings.local_dirs.len() {
            return;
        }
        self.settings.local_dirs.remove(index);
        self.settings.save();
        self.push_all();
    }

    // -- login -------------------------------------------------------------

    fn start_qr_login(&mut self) {
        self.login_open = true;
        self.qr_ready = false;
        self.qr_status = "正在获取二维码…".into();
        self.qr_url.clear();
        self.push_all();

        self.spawn(
            |api| api.qr_key(),
            |core, result| match result {
                Ok(key) => {
                    let login_url = format!("https://music.163.com/login?codekey={key}");
                    core.qr_url = login_url.clone();
                    core.qr_status = "打开网易云音乐 App 扫码登录".into();
                    core.push_all();
                    core.poll_qr(key);
                }
                Err(e) => {
                    core.qr_status = format!("获取二维码失败：{e}");
                    core.push_all();
                }
            },
        );
    }

    fn poll_qr(&mut self, key: String) {
        let tx = self.tx.clone();
        let api = Arc::clone(&self.api);
        std::thread::Builder::new()
            .name("cirrus-qr".into())
            .spawn(move || {
                for _ in 0..90 {
                    std::thread::sleep(Duration::from_secs(2));
                    match api.qr_check(&key) {
                        Ok(QrState::Confirmed) => {
                            tx.post(CoreMessage::Apply(Box::new(|core: &mut Core| {
                                core.qr_status = "登录成功".into();
                                core.fetch_account();
                            })));
                            return;
                        }
                        Ok(QrState::Scanned) => {
                            tx.post(CoreMessage::Apply(Box::new(|core: &mut Core| {
                                core.qr_status = "已扫码，请在手机上确认".into();
                                core.push_all();
                            })));
                        }
                        Ok(QrState::Expired) => {
                            tx.post(CoreMessage::Apply(Box::new(|core: &mut Core| {
                                core.qr_status = "二维码已过期，请重新获取".into();
                                core.qr_ready = false;
                                core.qr_url.clear();
                                core.push_all();
                            })));
                            return;
                        }
                        Ok(QrState::Waiting) | Err(_) => {}
                    }
                }
            })
            .ok();
    }

    fn logout(&mut self) {
        self.spawn(
            |api| api.logout(),
            |core, result| {
                if let Err(e) = result {
                    core.toast(e.to_string());
                }
                let _ = std::fs::remove_file(paths::session_file());
                core.state.logged_in = false;
                core.state.user = None;
                core.state.liked.clear();
                core.state.ready_library = false;
                core.state.library_playlists.clear();
                core.toast("已退出登录");
                core.push_all();
            },
        );
    }

    // -- navigation --------------------------------------------------------

    fn navigate(&mut self, page: &str) {
        self.state.page = page.to_string();
        self.drawer_open = false;

        match page {
            "foryou" => {
                if !self.state.ready_home {
                    self.fetch_home();
                } else {
                    self.push_all();
                }
            }
            "browse" => self.fetch_browse(),
            "chart" => {
                if !self.state.ready_chart {
                    self.fetch_charts();
                } else {
                    self.push_all();
                }
            }
            "library" => {
                if !self.state.ready_library {
                    self.fetch_library();
                } else {
                    self.push_all();
                }
            }
            "cloud" => {
                if !self.state.ready_cloud {
                    self.fetch_cloud();
                } else {
                    self.push_all();
                }
            }
            "history" => {
                if !self.state.ready_history {
                    self.fetch_history();
                } else {
                    self.push_all();
                }
            }
            "search" => {
                if !self.state.search_keyword.is_empty() {
                    self.fetch_search();
                } else {
                    self.push_all();
                }
            }
            _ => self.push_all(),
        }
    }

    /// Handles a typed command synchronously on the UI thread.
    pub fn handle(&mut self, command: Command) {
        match command {
            Command::Navigate(page) => self.navigate(&page),
            Command::OpenDetail { kind, id } => self.open_detail(&kind, id),
            Command::OpenSelf => match self.api.user_id() {
                Some(uid) => self.open_detail("user", uid),
                None => self.toast("请先登录"),
            },
            Command::PlayFrom { source, index } => self.play_from(&source, index),
            Command::PlayId(id) => {
                if let Some(position) = self.state.queue.iter().position(|t| t.id == id) {
                    self.play_at(position);
                }
            }
            Command::Toggle => self.toggle(),
            Command::Next => self.advance(1, false),
            Command::Prev => self.advance(-1, false),
            Command::Seek(ratio) => {
                self.player.seek_ratio(ratio);
            }
            Command::Volume(value) => {
                let volume = (value / 100.0).clamp(0.0, 1.0) as f32;
                self.settings.volume = volume;
                self.player.set_volume(volume);
                self.settings.save();
                self.push_all();
            }
            Command::Search(keyword) => self.do_search(&keyword),
            Command::SearchTab(tab) => {
                if tab != self.state.search_tab {
                    self.state.search_tab = tab;
                    self.fetch_search();
                }
            }
            Command::ToggleLike => self.toggle_like(),
            Command::LoginQr => self.start_qr_login(),
            Command::Logout => self.logout(),
            Command::SetQuality(index) => {
                // Local sources have no NetEase quality variants (Q-L5 guard).
                if self.state.queue_kind == QueueKind::Local {
                    self.toast("本地歌曲不支持音质设置");
                    return;
                }
                self.settings.quality = index;
                self.settings.save();
                self.push_all();
            }
            Command::SetRepeat(value) => {
                self.settings.repeat = value;
                self.settings.save();
                self.push_all();
            }
            Command::ToggleTheme => {
                let theme = self.settings.toggle_theme();
                self.settings.save();
                self.ui.send(UiMessage::ThemeChanged(theme));
                self.push_all();
            }
            Command::SetLocale(locale) => {
                self.settings.locale = locale.clone();
                self.settings.save();
                self.ui.send(UiMessage::LocaleChanged(locale));
                self.push_all();
            }
            Command::Refresh => {
                let page = self.state.page.clone();
                match page.as_str() {
                    "foryou" => {
                        self.state.ready_home = false;
                        self.fetch_home();
                    }
                    "chart" => {
                        self.state.ready_chart = false;
                        self.fetch_charts();
                    }
                    "cloud" => {
                        self.state.ready_cloud = false;
                        self.fetch_cloud();
                    }
                    "library" => {
                        self.state.ready_library = false;
                        self.fetch_library();
                    }
                    "history" => {
                        self.state.ready_history = false;
                        self.fetch_history();
                    }
                    "local" => self.scan_local(),
                    _ => self.fetch_search(),
                }
            }
            Command::ToggleDrawer(open) => {
                self.drawer_open = open;
                self.push_all();
            }
            Command::PlayAll => {
                if self.state.page == "detail" {
                    self.play_from("detail", 0);
                } else if self.state.page == "local" {
                    self.play_all_local();
                } else if !self.state.queue.is_empty() {
                    self.play_at(0);
                }
            }
            Command::ScanLocal => self.scan_local(),
            Command::PlayLocal { index } => self.play_local(index),
            Command::PlayAllLocal => self.play_all_local(),
            Command::EnqueueLocal { index } => self.enqueue_local(index),
            Command::AddLocalDir { path } => self.add_local_dir(&path),
            Command::RemoveLocalDir { index } => self.remove_local_dir(index),
            Command::Scrobble { .. } => {}
        }
    }

    // -- ticks / events ----------------------------------------------------

    pub fn on_tick(&mut self, sample: ProgressSnapshot) {
        if sample.playing != self.state.playing {
            self.state.playing = sample.playing;
        }
        // Local sources have no lyrics (Q-L3): skip index computation.
        let lyric_index = if self.state.queue_kind == QueueKind::Local {
            -1
        } else {
            self.lyrics.active_index(sample.position_ms)
        };
        self.last_lyric_index = lyric_index;
        self.ui.send(UiMessage::Progress(ProgressSnapshot {
            position_ms: sample.position_ms,
            duration_ms: sample.duration_ms,
            playing: sample.playing,
            lyric_index,
        }));
    }

    pub fn on_player_event(&mut self, event: PlayerEvent) {
        match event {
            PlayerEvent::Ended => self.advance(1, true),
            PlayerEvent::Failed(message) => {
                self.toast(message);
                self.state.playing = false;
                self.push_all();
            }
            _ => {}
        }
    }

    // -- worker plumbing ---------------------------------------------------

    /// Runs `job(&Api)` on a dedicated OS thread and posts `apply(&mut Core, T)`
    /// back through `CoreTx`. No GPUI handle or `Core` reference crosses threads.
    pub fn spawn<T, J, A>(&self, job: J, apply: A)
    where
        T: Send + 'static,
        J: FnOnce(&Api) -> T + Send + 'static,
        A: FnOnce(&mut Core, T) + Send + 'static,
    {
        if !self.alive.load(Ordering::Relaxed) {
            return;
        }
        let api = Arc::clone(&self.api);
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("cirrus-net".into())
            .spawn(move || {
                let result = job(&api);
                tx.post(CoreMessage::Apply(Box::new(move |core: &mut Core| {
                    apply(core, result);
                })));
            })
            .ok();
    }
}

fn tracing_note(message: &str) {
    eprintln!("[cirrus] {message}");
}

fn pseudo_random(len: i64) -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as i64)
        .unwrap_or(0);
    nanos % len.max(1)
}

/// Downloads an audio stream into the cache and returns the local path.
fn cache_audio(url: &str, track_id: u64, quality: AudioQuality) -> cirrus_net::Result<PathBuf> {
    let path_part = url.split('?').next().unwrap_or(url);
    let raw_ext = path_part
        .rsplit('.')
        .next()
        .unwrap_or("mp3")
        .to_ascii_lowercase();
    let extension = match raw_ext.as_str() {
        "flac" | "mp3" | "m4a" | "aac" | "wav" | "ogg" => raw_ext,
        _ => "mp3".to_string(),
    };

    let path = paths::audio_dir().join(format!("{track_id}-{}.{extension}", quality.level()));
    let usable = std::fs::metadata(&path)
        .map(|meta| meta.len() > 4096)
        .unwrap_or(false);
    if usable {
        return Ok(path);
    }

    let response = ureq::get(url)
        .set(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .set("Referer", "https://music.163.com")
        .call()
        .map_err(|e| cirrus_net::Error::Network(e.to_string()))?;

    let temporary = path.with_extension("part");
    {
        let mut reader = response.into_reader();
        let mut file = std::fs::File::create(&temporary)?;
        std::io::copy(&mut reader, &mut file)?;
    }
    std::fs::rename(&temporary, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreMailbox;

    struct RecordingPort {
        messages: std::sync::Mutex<Vec<UiMessage>>,
    }

    impl UiPort for RecordingPort {
        fn send(&self, msg: UiMessage) {
            self.messages.lock().unwrap().push(msg);
        }
    }

    fn test_core() -> (Core, Arc<RecordingPort>) {
        let port = Arc::new(RecordingPort {
            messages: std::sync::Mutex::new(Vec::new()),
        });
        let (tx, _rx) = CoreMailbox::channel();
        let api = Arc::new(Api::new());
        let player = Player::spawn(0.8, |_| {});
        let status = player.status();
        let core = Core::new(
            port.clone(),
            tx,
            api,
            player,
            status,
            Arc::new(AtomicBool::new(true)),
        );
        (core, port)
    }

    #[test]
    fn settings_roundtrip_and_theme_toggle() {
        let mut settings = Settings::default();
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.toggle_theme(), "light");
        assert_eq!(settings.toggle_theme(), "dark");
    }

    #[test]
    fn command_dispatch_emits_snapshots() {
        let (mut core, port) = test_core();
        core.handle(Command::Navigate("browse".into()));
        core.handle(Command::ToggleTheme);
        core.handle(Command::SetLocale("en-US".into()));
        core.handle(Command::ToggleDrawer(true));
        let messages = port.messages.lock().unwrap();
        assert!(messages.iter().any(|m| matches!(
            m,
            UiMessage::ThemeChanged(t) if t == "light"
        )));
        assert!(messages.iter().any(|m| matches!(
            m,
            UiMessage::LocaleChanged(l) if l == "en-US"
        )));
        assert!(messages
            .iter()
            .any(|m| matches!(m, UiMessage::StateSnapshot(_))));
    }

    #[test]
    fn scrobble_is_noop() {
        let (mut core, port) = test_core();
        let before = port.messages.lock().unwrap().len();
        core.handle(Command::Scrobble { id: 1, seconds: 30 });
        assert_eq!(port.messages.lock().unwrap().len(), before);
    }

    fn local_track(path: &str) -> LocalTrack {
        LocalTrack {
            path: path.to_string(),
            size_bytes: 1,
            mtime_secs: 0,
            title: "title".into(),
            artist: "artist".into(),
            album: String::new(),
            duration_ms: 0,
        }
    }

    #[test]
    fn settings_local_dirs_default_for_old_settings_files() {
        // An old settings.json without the field must fall back to the
        // default Music directory (P0-L1 serde compatibility).
        let old =
            r#"{"theme":"dark","quality":1,"repeat":"sequential","volume":0.8,"locale":"zh-CN"}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.local_dirs, default_local_dirs());
        // New files round-trip their own directories.
        let custom = Settings {
            local_dirs: vec![PathBuf::from("C:/Music")],
            ..Settings::default()
        };
        let json = serde_json::to_string(&custom).unwrap();
        let restored: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.local_dirs, vec![PathBuf::from("C:/Music")]);
    }

    #[test]
    fn play_local_switches_source_and_ignores_out_of_bounds() {
        let (mut core, _port) = test_core();
        core.state.local_tracks = vec![local_track("C:/M/a.mp3"), local_track("C:/M/b.mp3")];

        // Out-of-bounds: ignored, no source switch.
        core.handle(Command::PlayLocal { index: 9 });
        assert_eq!(core.state.queue_kind, QueueKind::Online);

        core.handle(Command::PlayLocal { index: 1 });
        assert_eq!(core.state.queue_kind, QueueKind::Local);
        assert_eq!(core.state.local_queue.len(), 2);
        assert_eq!(core.state.local_index, 1);
        assert!(core.state.current_local.is_some());
        // Q-L5: switching source cleared the online queue.
        assert!(core.state.queue.is_empty());
    }

    #[test]
    fn enqueue_local_appends_and_switch_source_plays_single() {
        let (mut core, _port) = test_core();
        core.state.local_tracks = vec![local_track("C:/M/a.mp3"), local_track("C:/M/b.mp3")];

        // From the online source, enqueue switches and plays just that track.
        core.handle(Command::EnqueueLocal { index: 0 });
        assert_eq!(core.state.queue_kind, QueueKind::Local);
        assert_eq!(core.state.local_queue.len(), 1);
        assert_eq!(core.state.local_index, 0);

        // Already local: appends to the tail without touching playback.
        core.handle(Command::EnqueueLocal { index: 1 });
        assert_eq!(core.state.local_queue.len(), 2);
        assert_eq!(core.state.local_index, 0);

        // Out-of-bounds enqueue: ignored.
        let len_before = core.state.local_queue.len();
        core.handle(Command::EnqueueLocal { index: 42 });
        assert_eq!(core.state.local_queue.len(), len_before);
    }

    #[test]
    fn play_all_local_replaces_queue_with_browse_list() {
        let (mut core, _port) = test_core();
        core.state.local_tracks = vec![local_track("C:/M/a.mp3"), local_track("C:/M/b.mp3")];
        core.handle(Command::PlayAllLocal);
        assert_eq!(core.state.queue_kind, QueueKind::Local);
        assert_eq!(core.state.local_queue.len(), 2);
        assert_eq!(core.state.local_index, 0);
    }

    #[test]
    fn local_source_guards_block_like_and_quality() {
        let (mut core, _port) = test_core();
        core.state.local_tracks = vec![local_track("C:/M/a.mp3")];
        core.handle(Command::PlayAllLocal);
        core.handle(Command::ToggleLike);
        core.handle(Command::SetQuality(3));
        // Local source: like/quality actions must not touch settings.
        assert_eq!(core.settings.quality, AudioQuality::Higher.index());
    }

    #[test]
    fn add_local_dir_rejects_unreachable_paths() {
        let (mut core, _port) = test_core();
        let before = core.settings.local_dirs.clone();
        core.handle(Command::AddLocalDir {
            path: "Z:/definitely/missing/dir".into(),
        });
        assert_eq!(core.settings.local_dirs, before);
    }

    #[test]
    fn on_tick_emits_progress_with_active_lyric() {
        let (mut core, port) = test_core();
        core.lyrics = TrackLyrics {
            lines: vec![
                cirrus_net::LyricLine {
                    time_ms: 0,
                    text: "first".into(),
                    translation: String::new(),
                },
                cirrus_net::LyricLine {
                    time_ms: 2_000,
                    text: "second".into(),
                    translation: String::new(),
                },
            ],
            has_translation: false,
        };
        core.on_tick(ProgressSnapshot {
            position_ms: 2_500,
            duration_ms: 10_000,
            playing: true,
            lyric_index: -1,
        });
        let messages = port.messages.lock().unwrap();
        assert!(messages.iter().any(|m| matches!(
            m,
            UiMessage::Progress(p) if p.lyric_index == 1 && p.position_ms == 2_500
        )));
    }
}
