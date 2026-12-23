//! Image assets owned exclusively by `cirrus-ui`.
//!
//! NetEase covers and avatars are downloaded on short-lived `ureq` worker
//! threads and delivered to `Entity<AppState>` as
//! [`UiMessage::CoverReady`]. Login QR codes are generated as PNG bytes with
//! the `qrcode` crate and delivered as [`UiMessage::QrPng`]. `Core` never
//! holds an `Arc<AssetCache>`.

use std::collections::HashSet;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cirrus_app::{AppState, UiMessage, UiPort};
use gpui_kit::{Image, ImageFormat, ImageSource};
use qrcode::QrCode;

use crate::bridge::UiBridge;

/// Stable, filesystem-safe cache key for a cover URL at `size` px.
pub fn cover_name(url: &str, size: u32) -> String {
    let url = cirrus_net::model::normalize_image_url(url);
    if url.is_empty() {
        return String::new();
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.as_bytes().iter().chain(size.to_string().as_bytes()) {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("c{hash:016x}.img")
}

/// Builds a GPUI `ImageSource` from encoded image bytes.
pub fn image_source(bytes: &[u8]) -> Option<ImageSource> {
    let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ImageFormat::Png
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        ImageFormat::Jpeg
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        ImageFormat::Webp
    } else if bytes.starts_with(b"GIF8") {
        ImageFormat::Gif
    } else if bytes.starts_with(b"BM") {
        ImageFormat::Bmp
    } else {
        return None;
    };
    Some(Arc::new(Image::from_bytes(format, bytes.to_vec())).into())
}

/// Encodes a login URL as a 232x232 PNG QR code.
pub fn qr_png(content: &str) -> Option<Vec<u8>> {
    let code = QrCode::new(content.as_bytes()).ok()?;
    let image = code
        .render::<image::Luma<u8>>()
        .min_dimensions(232, 232)
        .quiet_zone(true)
        .build();
    let mut buffer = Cursor::new(Vec::new());
    image::DynamicImage::ImageLuma8(image)
        .write_to(&mut buffer, image::ImageFormat::Png)
        .ok()?;
    Some(buffer.into_inner())
}

pub struct AssetCache {
    agent: ureq::Agent,
    ready: Mutex<HashSet<String>>,
    inflight: Mutex<HashSet<String>>,
    ui: UiBridge,
}

impl AssetCache {
    pub fn new(ui: UiBridge) -> Arc<Self> {
        Arc::new(Self {
            agent: ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(20))
                .build(),
            ready: Mutex::new(HashSet::new()),
            inflight: Mutex::new(HashSet::new()),
            ui,
        })
    }

    pub fn name_for(&self, url: &str, size: u32) -> String {
        cover_name(url, size)
    }

    fn is_ready(&self, name: &str) -> bool {
        self.ready.lock().map(|g| g.contains(name)).unwrap_or(false)
    }

    /// Returns the stable cache key synchronously and downloads in the
    /// background. Safe on the UI thread: never blocks on the network.
    pub fn ensure_cover(self: &Arc<Self>, url: &str, size: u32) -> String {
        let url = cirrus_net::model::normalize_image_url(url);
        if url.is_empty() {
            return String::new();
        }
        let name = Self::name_for(&self, &url, size);
        if name.is_empty() || self.is_ready(&name) {
            return name;
        }
        {
            let Ok(mut inflight) = self.inflight.lock() else {
                return name;
            };
            if !inflight.insert(name.clone()) {
                return name;
            }
        }

        let this = Arc::clone(self);
        let remote = cirrus_net::resized(&url, size);
        let key = name.clone();
        std::thread::Builder::new()
            .name(format!("cover-{key}"))
            .spawn(move || {
                let downloaded = this
                    .agent
                    .get(&remote)
                    .set("Referer", "https://music.163.com")
                    .call()
                    .ok()
                    .and_then(|response| {
                        let mut buffer = Vec::new();
                        std::io::copy(&mut response.into_reader(), &mut buffer)
                            .ok()
                            .map(|_| buffer)
                    });
                if let Some(bytes) = downloaded.filter(|b| !b.is_empty()) {
                    if let Ok(mut ready) = this.ready.lock() {
                        ready.insert(key.clone());
                    }
                    this.ui.send(UiMessage::CoverReady {
                        name: key.clone(),
                        bytes,
                    });
                }
                if let Ok(mut inflight) = this.inflight.lock() {
                    inflight.remove(&key);
                }
            })
            .ok();
        name
    }

    /// Enqueues downloads for the covers visible in the current snapshot.
    /// Called from `UiMessagePump`, never from `render`.
    pub fn prefetch(self: &Arc<Self>, state: &AppState) {
        let data = &state.data;
        for track in data
            .home_songs
            .iter()
            .chain(data.search_songs.iter())
            .chain(data.cloud_songs.iter())
            .chain(data.history_songs.iter())
            .chain(data.queue.iter())
            .chain(
                data.detail
                    .as_ref()
                    .map(|d| d.tracks.as_slice())
                    .unwrap_or(&[]),
            )
        {
            self.ensure_cover(&track.cover, 224);
        }
        if let Some(track) = &data.current {
            self.ensure_cover(&track.cover, 320);
        }
        for playlist in data
            .home_playlists
            .iter()
            .chain(data.chart_playlists.iter())
            .chain(data.browse_playlists.iter())
            .chain(data.library_playlists.iter())
            .chain(data.search_playlists.iter())
            .chain(
                data.detail
                    .as_ref()
                    .map(|d| d.playlists.as_slice())
                    .unwrap_or(&[]),
            )
        {
            self.ensure_cover(&playlist.cover, 224);
        }
        for album in &data.search_albums {
            self.ensure_cover(&album.cover, 224);
        }
        for artist in &data.search_artists {
            self.ensure_cover(&artist.cover, 224);
        }
        for user in data.search_users.iter().chain(data.user.iter()) {
            self.ensure_cover(&user.avatar, 96);
        }
        if let Some(detail) = &data.detail {
            self.ensure_cover(&detail.cover, 320);
        }
    }

    /// Generates the login QR PNG on a worker thread and sends `UiMessage::QrPng`.
    pub fn generate_qr(&self, url: &str) {
        let ui = self.ui.clone();
        let url = url.to_string();
        std::thread::Builder::new()
            .name("cirrus-qr-png".into())
            .spawn(move || {
                if let Some(bytes) = qr_png(&url) {
                    ui.send(UiMessage::QrPng(bytes));
                }
            })
            .ok();
    }
}
