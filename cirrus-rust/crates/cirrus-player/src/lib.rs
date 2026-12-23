//! Playback engine.
//!
//! Cirrus uses `Windows.Media.Playback.MediaPlayer`. There is no such thing in
//! a pure Rust build, so this crate plays a downloaded file through `rodio`
//! (symphonia decoders) and keeps the UI contract identical: position, playing
//! state and volume live in [`PlayerStatus`], and events are pushed through a
//! callback so the UI thread can react (auto-advance to the next track, etc.).
//!
//! Position is tracked on the player thread from wall-clock deltas rather than
//! queried from the decoder. That keeps the progress bar alive even when the
//! audio endpoint stalls, and it makes the silent fallback backend behave
//! exactly like the real one.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

/// Events emitted by the player thread. The closure is invoked **on that
/// thread**, never on the UI thread, so callers must marshal before touching
/// Windows UI state.
#[derive(Debug, Clone)]
pub enum Event {
    Started,
    Paused,
    Resumed,
    Stopped,
    /// Natural end of the current track.
    Ended,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Sequential,
    RepeatAll,
    RepeatOne,
    Shuffle,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            RepeatMode::Sequential => RepeatMode::RepeatAll,
            RepeatMode::RepeatAll => RepeatMode::RepeatOne,
            RepeatMode::RepeatOne => RepeatMode::Shuffle,
            RepeatMode::Shuffle => RepeatMode::Sequential,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RepeatMode::Sequential => "sequential",
            RepeatMode::RepeatAll => "repeatAll",
            RepeatMode::RepeatOne => "repeatOne",
            RepeatMode::Shuffle => "shuffle",
        }
    }

    /// i18n key resolved through the loaded language packs (`repeat.*`).
    pub fn label(self) -> &'static str {
        match self {
            RepeatMode::Sequential => "repeat.sequential",
            RepeatMode::RepeatAll => "repeat.all",
            RepeatMode::RepeatOne => "repeat.one",
            RepeatMode::Shuffle => "repeat.shuffle",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "repeatAll" => RepeatMode::RepeatAll,
            "repeatOne" => RepeatMode::RepeatOne,
            "shuffle" => RepeatMode::Shuffle,
            _ => RepeatMode::Sequential,
        }
    }
}

/// Lock-free snapshot of the playback state, readable from any thread.
#[derive(Debug, Default)]
pub struct PlayerStatus {
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    playing: AtomicBool,
    volume: AtomicU32,
}

impl PlayerStatus {
    fn new(volume: f32) -> Self {
        Self {
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            volume: AtomicU32::new(volume.to_bits()),
        }
    }

    pub fn position_ms(&self) -> u64 {
        self.position_ms.load(Ordering::Relaxed)
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_ms.load(Ordering::Relaxed)
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    /// 0.0..=1.0 for the progress bar.
    pub fn progress(&self) -> f64 {
        let total = self.duration_ms();
        if total == 0 {
            0.0
        } else {
            (self.position_ms() as f64 / total as f64).clamp(0.0, 1.0)
        }
    }
}

enum Command {
    Load { path: PathBuf, duration_ms: u64 },
    Pause,
    Resume,
    Stop,
    Seek(f64),
    Volume(f32),
}

pub struct Player {
    tx: Sender<Command>,
    status: Arc<PlayerStatus>,
}

impl Player {
    pub fn spawn<F>(volume: f32, on_event: F) -> Player
    where
        F: Fn(Event) + Send + 'static,
    {
        let (tx, rx) = channel();
        let status = Arc::new(PlayerStatus::new(volume));

        let thread_status = Arc::clone(&status);
        std::thread::Builder::new()
            .name("cirrus-audio".into())
            .spawn(move || backend::run(rx, thread_status, Box::new(on_event)))
            .expect("failed to spawn audio thread");

        Self { tx, status }
    }

    pub fn status(&self) -> Arc<PlayerStatus> {
        Arc::clone(&self.status)
    }

    pub fn load(&self, path: impl Into<PathBuf>, duration_ms: u64) {
        let _ = self.tx.send(Command::Load {
            path: path.into(),
            duration_ms,
        });
    }

    pub fn pause(&self) {
        let _ = self.tx.send(Command::Pause);
    }

    pub fn resume(&self) {
        let _ = self.tx.send(Command::Resume);
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Command::Stop);
    }

    /// `ratio` is 0.0..=1.0 of the track duration.
    pub fn seek_ratio(&self, ratio: f64) {
        let _ = self.tx.send(Command::Seek(ratio.clamp(0.0, 1.0)));
    }

    pub fn seek_seconds(&self, seconds: f64) {
        let total = self.status.duration_ms() as f64 / 1000.0;
        if total > 0.0 {
            self.seek_ratio(seconds / total);
        }
    }

    pub fn set_volume(&self, volume: f32) {
        let _ = self.tx.send(Command::Volume(volume.clamp(0.0, 1.0)));
    }
}

// ---------------------------------------------------------------------------
// Local duration probe
// ---------------------------------------------------------------------------

/// Reads the container duration of a local audio file without playing it.
///
/// Uses symphonia's probe to open the container read-only (no Sink, no audio
/// output) and converts `CodecParameters::n_frames` through the stream time
/// base. Returns `0` whenever the file cannot be read, the format is
/// unsupported, or the container exposes no frame count — callers must treat
/// `0` as "unknown" and the UI shows `--:--` with seeking disabled (L-D1).
///
/// Thread-safe: the function owns no shared state and may be called from any
/// worker thread.
#[cfg(feature = "rodio")]
pub fn probe_duration_ms(path: &std::path::Path) -> u64 {
    use std::fs::File;

    use symphonia::core::formats::{FormatOptions, FormatReader};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let Ok(file) = File::open(path) else {
        return 0;
    };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(extension);
    }
    let Ok(probed) = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    ) else {
        return 0;
    };
    let Some(track) = probed.format.default_track() else {
        return 0;
    };
    let params = &track.codec_params;
    match (params.n_frames, params.time_base) {
        (Some(frames), Some(time_base)) => {
            let time = time_base.calc_time(frames);
            ((time.seconds as f64 + time.frac) * 1000.0).round() as u64
        }
        _ => 0,
    }
}

/// Silent-backend build: no symphonia in the dependency tree, so the probe is
/// a constant `0` and local durations render as `--:--`.
#[cfg(not(feature = "rodio"))]
pub fn probe_duration_ms(_path: &std::path::Path) -> u64 {
    0
}

// ---------------------------------------------------------------------------
// Backends
// ---------------------------------------------------------------------------

mod backend {
    use super::*;
    use std::time::Instant;

    pub type EventFn = Box<dyn Fn(Event) + Send>;

    /// Shared command handling for both backends. `sink`-specific operations are
    /// delegated to the closures.
    pub fn run(rx: Receiver<Command>, status: Arc<PlayerStatus>, on_event: EventFn) {
        #[cfg(feature = "rodio")]
        {
            rodio_backend(rx, status, on_event);
        }
        #[cfg(not(feature = "rodio"))]
        {
            silent_backend(rx, status, on_event);
        }
    }

    #[cfg(feature = "rodio")]
    fn rodio_backend(rx: Receiver<Command>, status: Arc<PlayerStatus>, on_event: EventFn) {
        use rodio::{Decoder, OutputStream, Sink};
        use std::fs::File;
        use std::io::BufReader;

        let Ok((_stream, handle)) = OutputStream::try_default() else {
            on_event(Event::Failed(
                "未找到可用的音频输出设备，已切换为静音播放".into(),
            ));
            silent_backend(rx, status, on_event);
            return;
        };

        let mut sink: Option<Sink> = None;
        let mut armed = false;
        let mut playing = false;
        let mut last_tick = Instant::now();
        let mut volume = status.volume();

        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Command::Load { path, duration_ms }) => {
                    if let Some(old) = sink.take() {
                        old.stop();
                    }
                    status.position_ms.store(0, Ordering::Relaxed);
                    status.duration_ms.store(duration_ms, Ordering::Relaxed);

                    let file = match File::open(&path) {
                        Ok(f) => f,
                        Err(e) => {
                            playing = false;
                            status.playing.store(false, Ordering::Relaxed);
                            on_event(Event::Failed(format!("无法读取缓存音频：{e}")));
                            continue;
                        }
                    };
                    let decoder = match Decoder::new(BufReader::new(file)) {
                        Ok(d) => d,
                        Err(e) => {
                            playing = false;
                            status.playing.store(false, Ordering::Relaxed);
                            on_event(Event::Failed(format!("音频解码失败：{e}")));
                            continue;
                        }
                    };
                    match Sink::try_new(&handle) {
                        Ok(new_sink) => {
                            new_sink.set_volume(volume);
                            new_sink.append(decoder);
                            new_sink.play();
                            sink = Some(new_sink);
                            armed = true;
                            playing = true;
                            status.playing.store(true, Ordering::Relaxed);
                            last_tick = Instant::now();
                            on_event(Event::Started);
                        }
                        Err(e) => {
                            playing = false;
                            status.playing.store(false, Ordering::Relaxed);
                            on_event(Event::Failed(format!("音频输出初始化失败：{e}")));
                        }
                    }
                }
                Ok(Command::Pause) => {
                    if let Some(s) = &sink {
                        s.pause();
                    }
                    playing = false;
                    status.playing.store(false, Ordering::Relaxed);
                    on_event(Event::Paused);
                }
                Ok(Command::Resume) => {
                    if let Some(s) = &sink {
                        s.play();
                        playing = true;
                        status.playing.store(true, Ordering::Relaxed);
                        last_tick = Instant::now();
                        on_event(Event::Resumed);
                    }
                }
                Ok(Command::Stop) => {
                    if let Some(s) = sink.take() {
                        s.stop();
                    }
                    armed = false;
                    playing = false;
                    status.playing.store(false, Ordering::Relaxed);
                    status.position_ms.store(0, Ordering::Relaxed);
                    on_event(Event::Stopped);
                }
                Ok(Command::Seek(ratio)) => {
                    // Guard: with an unknown duration (local probe failure)
                    // a seek would collapse the position to 0 (G4).
                    let total = status.duration_ms() as f64 / 1000.0;
                    if total > 0.0 {
                        let target = Duration::from_secs_f64((ratio * total).max(0.0));
                        if let Some(s) = &sink {
                            let _ = s.try_seek(target);
                        }
                        status
                            .position_ms
                            .store((target.as_secs_f64() * 1000.0) as u64, Ordering::Relaxed);
                        last_tick = Instant::now();
                    }
                }
                Ok(Command::Volume(v)) => {
                    volume = v;
                    if let Some(s) = &sink {
                        s.set_volume(v);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }

            // Advance the clock and detect the end of the file.
            let now = Instant::now();
            if playing {
                let delta = now.duration_since(last_tick).as_millis() as u64;
                last_tick = now;
                status.position_ms.fetch_add(delta, Ordering::Relaxed);
            }

            if armed {
                let finished = sink.as_ref().map(|s| s.empty()).unwrap_or(true);
                let over_time = status.duration_ms() > 0
                    && status.position_ms() >= status.duration_ms() + 1_000;
                if finished || over_time {
                    armed = false;
                    playing = false;
                    status.playing.store(false, Ordering::Relaxed);
                    if let Some(s) = sink.take() {
                        s.stop();
                    }
                    on_event(Event::Ended);
                }
            }
        }
    }

    // The silent backend is used both by `--no-default-features` builds and as a
    // runtime fallback on machines without an audio endpoint.
    pub fn silent_backend(rx: Receiver<Command>, status: Arc<PlayerStatus>, on_event: EventFn) {
        let mut playing = false;
        let mut last_tick = Instant::now();

        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Command::Load { duration_ms, .. }) => {
                    status.position_ms.store(0, Ordering::Relaxed);
                    status.duration_ms.store(duration_ms, Ordering::Relaxed);
                    playing = true;
                    status.playing.store(true, Ordering::Relaxed);
                    last_tick = Instant::now();
                    on_event(Event::Started);
                }
                Ok(Command::Pause) => {
                    playing = false;
                    status.playing.store(false, Ordering::Relaxed);
                    on_event(Event::Paused);
                }
                Ok(Command::Resume) => {
                    playing = true;
                    status.playing.store(true, Ordering::Relaxed);
                    last_tick = Instant::now();
                    on_event(Event::Resumed);
                }
                Ok(Command::Stop) => {
                    playing = false;
                    status.playing.store(false, Ordering::Relaxed);
                    status.position_ms.store(0, Ordering::Relaxed);
                    on_event(Event::Stopped);
                }
                Ok(Command::Seek(ratio)) => {
                    // Same unknown-duration guard as the rodio backend.
                    let total = status.duration_ms() as f64;
                    if total > 0.0 {
                        status
                            .position_ms
                            .store((ratio * total) as u64, Ordering::Relaxed);
                        last_tick = Instant::now();
                    }
                }
                Ok(Command::Volume(_)) => {}
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }

            let now = Instant::now();
            if playing {
                let delta = now.duration_since(last_tick).as_millis() as u64;
                last_tick = now;
                let pos = status.position_ms.fetch_add(delta, Ordering::Relaxed) + delta;
                let total = status.duration_ms();
                if total > 0 && pos >= total {
                    playing = false;
                    status.playing.store(false, Ordering::Relaxed);
                    on_event(Event::Ended);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_mode_cycles() {
        assert_eq!(RepeatMode::Sequential.next(), RepeatMode::RepeatAll);
        assert_eq!(RepeatMode::Shuffle.next(), RepeatMode::Sequential);
    }

    #[test]
    fn probe_returns_zero_for_missing_or_invalid_files() {
        use std::path::Path;

        // Missing file, wrong format and directories must all degrade to 0
        // instead of panicking (L-D1 fallback contract).
        assert_eq!(probe_duration_ms(Path::new("definitely-missing.mp3")), 0);
        let dir = std::env::temp_dir();
        assert_eq!(probe_duration_ms(&dir), 0);
        let text = std::env::temp_dir().join(format!("cirrus-probe-{}.txt", std::process::id()));
        std::fs::write(&text, b"not audio").unwrap();
        assert_eq!(probe_duration_ms(&text), 0);
        let _ = std::fs::remove_file(&text);
    }

    #[test]
    fn status_computes_progress() {
        let s = PlayerStatus::new(0.8);
        assert_eq!(s.progress(), 0.0);
        s.duration_ms.store(200_000, Ordering::Relaxed);
        s.position_ms.store(50_000, Ordering::Relaxed);
        assert!((s.progress() - 0.25).abs() < f64::EPSILON);
        assert!((s.volume() - 0.8).abs() < f32::EPSILON);
    }

    #[test]
    fn silent_backend_advances_and_ends() {
        let (tx, rx) = channel();
        let status = Arc::new(PlayerStatus::new(1.0));
        let ended = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ended);
        let events: backend::EventFn = Box::new(move |e| {
            if matches!(e, Event::Ended) {
                flag.store(true, Ordering::Relaxed);
            }
        });
        let s2 = Arc::clone(&status);
        let handle = std::thread::spawn(move || backend::silent_backend(rx, s2, events));

        tx.send(Command::Load {
            path: PathBuf::from("ignored.mp3"),
            duration_ms: 200,
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(ended.load(Ordering::Relaxed));
        drop(tx);
        let _ = handle.join();
    }
}
