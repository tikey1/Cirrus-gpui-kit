//! Pure data snapshot shared between `Core` and the gpui-kit view layer.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use cirrus_net::{Album, Artist, Playlist, Track, TrackLyrics, User};

use crate::bridge::UiMessage;
use crate::local_library::LocalTrack;

/// Which queue the player is currently drawing from (Q-L5: P0 clears the
/// queue when switching sources; P1-L5 will upgrade to a mixed queue).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QueueKind {
    #[default]
    Online,
    Local,
}

/// Progress of the local-library scan surfaced to the UI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScanPhase {
    #[default]
    Idle,
    /// A scan or startup restore job is running on a worker thread.
    Running,
    /// The scan stopped at the 20 000-file cap (Q-L6).
    LimitHit,
}

/// Domain state owned by `Core` and projected into the UI snapshot.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub page: String,
    pub logged_in: bool,
    pub user: Option<User>,
    pub queue: Vec<Track>,
    pub index: i64,
    pub current: Option<Track>,
    pub playing: bool,
    pub liked: HashSet<u64>,
    pub search_keyword: String,
    pub search_tab: String,
    pub detail: Option<Detail>,
    pub home_songs: Vec<Track>,
    pub search_songs: Vec<Track>,
    pub search_playlists: Vec<Playlist>,
    pub search_albums: Vec<Album>,
    pub search_artists: Vec<Artist>,
    pub search_users: Vec<User>,
    pub home_playlists: Vec<Playlist>,
    pub chart_playlists: Vec<Playlist>,
    pub browse_playlists: Vec<Playlist>,
    pub library_playlists: Vec<Playlist>,
    pub cloud_songs: Vec<Track>,
    pub history_songs: Vec<Track>,
    pub ready_home: bool,
    pub ready_chart: bool,
    pub ready_library: bool,
    pub ready_cloud: bool,
    pub ready_history: bool,
    pub login_hint: String,
    /// Navigation history for returning from a detail page.
    pub nav_stack: Vec<String>,
    // -- local music (increment PRD-LOCAL) --------------------------------
    pub queue_kind: QueueKind,
    /// Full browse list produced by the scanner.
    pub local_tracks: Vec<LocalTrack>,
    /// The active playback queue for the Local source.
    pub local_queue: Vec<LocalTrack>,
    pub local_index: i64,
    pub current_local: Option<LocalTrack>,
    pub scan_phase: ScanPhase,
    /// Number of files reported by the last scan/restore job.
    pub scan_count: usize,
    /// Digest of the last scan, used by the UI to avoid redundant refreshes.
    pub local_digest: u64,
}

impl State {
    /// Display title of the current track regardless of queue source.
    ///
    /// The single presentation outlet used by `PlayerBarView` and queue-related
    /// views; never read `current`/`current_local` directly from views.
    pub fn current_title(&self) -> String {
        match self.queue_kind {
            QueueKind::Local => self
                .current_local
                .as_ref()
                .map(|track| track.title.clone())
                .unwrap_or_default(),
            QueueKind::Online => self
                .current
                .as_ref()
                .map(|track| track.name.clone())
                .unwrap_or_default(),
        }
    }

    /// Display artist of the current track regardless of queue source.
    pub fn current_artist(&self) -> String {
        match self.queue_kind {
            QueueKind::Local => self
                .current_local
                .as_ref()
                .map(|track| track.artist.clone())
                .unwrap_or_default(),
            QueueKind::Online => self
                .current
                .as_ref()
                .map(|track| track.artists.clone())
                .unwrap_or_default(),
        }
    }

    /// Duration in milliseconds of the current track; `0` means unknown.
    pub fn current_duration_ms(&self) -> u64 {
        match self.queue_kind {
            QueueKind::Local => self
                .current_local
                .as_ref()
                .map(|track| track.duration_ms)
                .unwrap_or(0),
            QueueKind::Online => self
                .current
                .as_ref()
                .map(|track| track.duration)
                .unwrap_or(0),
        }
    }
}

/// Unified detail page (playlist / album / artist / user).
#[derive(Debug, Clone, Default)]
pub struct Detail {
    pub kind: String,
    pub id: u64,
    pub title: String,
    pub cover: String,
    pub subtitle: String,
    pub meta: String,
    pub desc: String,
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
}

/// Lock-free playback sample produced by the 4 Hz ticker.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProgressSnapshot {
    pub position_ms: u64,
    pub duration_ms: u64,
    pub playing: bool,
    pub lyric_index: i64,
}

/// The single read-only view-model snapshot held by `Entity<AppState>`.
#[derive(Debug, Clone, Default)]
pub struct AppState {
    pub data: State,
    pub progress: ProgressSnapshot,
    pub login_open: bool,
    pub qr_ready: bool,
    pub qr_status: String,
    /// Login URL whose PNG is generated by `cirrus-ui::AssetCache`.
    pub qr_url: String,
    pub qr_png: Vec<u8>,
    pub drawer_open: bool,
    pub drawer_tab: String,
    pub sidebar_collapsed: bool,
    pub toast: Option<String>,
    /// Cover / avatar bytes keyed by `assets::cover_name(url, size)`.
    pub covers: HashMap<String, Vec<u8>>,
    /// Loaded lyrics for the current track.
    pub lyrics: TrackLyrics,
    pub loading: bool,
    pub locale: String,
    pub theme: String,
    pub quality: i32,
    pub repeat: String,
    pub volume: f32,
    /// Configured local music folders, echoed from `Settings` for the
    /// Settings page "Local Music" section.
    pub local_dirs: Vec<PathBuf>,
}

impl AppState {
    /// Applies a foreground patch delivered by `UiMessagePump`.
    ///
    /// A full `StateSnapshot` preserves cached cover bytes and any pending
    /// toast, because those live outside the `Core` state machine.
    pub fn apply(&mut self, msg: UiMessage) {
        match msg {
            UiMessage::StateSnapshot(snapshot) => {
                let covers = std::mem::take(&mut self.covers);
                let toast = self.toast.take();
                *self = (*snapshot).clone();
                self.covers = covers;
                self.toast = toast;
            }
            UiMessage::Progress(progress) => self.progress = progress,
            UiMessage::Toast(message) => self.toast = Some(message),
            UiMessage::QrPng(bytes) => {
                self.qr_png = bytes;
                self.qr_ready = !self.qr_png.is_empty();
            }
            UiMessage::CoverReady { name, bytes } => {
                if !bytes.is_empty() {
                    self.covers.insert(name, bytes);
                }
            }
            UiMessage::ThemeChanged(theme) => self.theme = theme,
            UiMessage::LocaleChanged(locale) => self.locale = locale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn snapshot_preserves_cover_cache() {
        let mut state = AppState::default();
        state.covers.insert("cover".into(), vec![1, 2, 3]);
        state.apply(UiMessage::CoverReady {
            name: "other".into(),
            bytes: vec![4],
        });
        assert_eq!(state.covers.len(), 2);

        let mut fresh = AppState::default();
        fresh.data.page = "chart".into();
        state.apply(UiMessage::StateSnapshot(Arc::new(fresh)));
        assert_eq!(state.data.page, "chart");
        assert_eq!(state.covers.len(), 2);
    }

    #[test]
    fn toast_and_progress_apply_as_patches() {
        let mut state = AppState::default();
        state.apply(UiMessage::Toast("hello".into()));
        state.apply(UiMessage::Progress(ProgressSnapshot {
            position_ms: 1_000,
            duration_ms: 10_000,
            playing: true,
            lyric_index: 2,
        }));
        assert_eq!(state.toast.as_deref(), Some("hello"));
        assert_eq!(state.progress.position_ms, 1_000);
        assert_eq!(state.progress.lyric_index, 2);
    }

    #[test]
    fn current_display_adapters_follow_queue_kind() {
        let mut state = State::default();
        state.queue = vec![Track {
            id: 7,
            name: "online song".into(),
            artists: "online artist".into(),
            duration: 200_000,
            ..Track::default()
        }];
        state.current = Some(state.queue[0].clone());
        assert_eq!(state.current_title(), "online song");
        assert_eq!(state.current_artist(), "online artist");
        assert_eq!(state.current_duration_ms(), 200_000);

        state.queue_kind = QueueKind::Local;
        state.current_local = Some(LocalTrack {
            path: "C:/Music/local.mp3".into(),
            size_bytes: 1,
            mtime_secs: 0,
            title: "local song".into(),
            artist: "local artist".into(),
            album: String::new(),
            duration_ms: 150_000,
        });
        assert_eq!(state.current_title(), "local song");
        assert_eq!(state.current_artist(), "local artist");
        assert_eq!(state.current_duration_ms(), 150_000);
    }
}
