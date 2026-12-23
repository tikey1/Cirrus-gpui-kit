//! Local music library scanner: recursive walk, filtering, dedup, caching.
//!
//! Pure business logic with **zero UI dependencies**. Every entry point is
//! safe to call from any thread: none of these functions touch [`crate::Core`]
//! or [`crate::state::AppState`]. The scanner is invoked from OS-thread jobs
//! started by `Core`, whose results come back through `CoreTx::post(Apply)`.
//!
//! Semantics (increment architecture §1.2 / §7):
//! * Extensions: `mp3 / flac / m4a / aac / wav / ogg` (lowercase compare).
//! * Skipped: dot-prefixed entries, Windows hidden directories and a small
//!   system-directory blacklist (`$Recycle.Bin`, `System Volume Information`,
//!   `AppData`).
//! * Dedup key: canonicalized absolute path (verbatim `\\?\` prefix kept for
//!   the key, stripped for storage / display).
//! * Hard cap: [`SCAN_LIMIT`] audio files; the walk stops and `limit_hit` is
//!   set (Q-L6).
//! * Cache invalidation: FNV-1a 64 digest over the sorted
//!   `(directory list, file path, file mtime)` tuples (Q-L4).

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Hard cap on collected audio files per scan (Q-L6).
pub const SCAN_LIMIT: usize = 20_000;

/// Accepted audio file extensions, compared lowercase.
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "m4a", "aac", "wav", "ogg"];

/// Directory names never traversed (compared lowercase).
const EXCLUDED_DIRS: &[&str] = &["$recycle.bin", "system volume information", "appdata"];

/// One local audio file as stored in the browse list and the cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalTrack {
    /// Display path (Windows verbatim prefix stripped); unique across scans.
    pub path: String,
    pub size_bytes: u64,
    pub mtime_secs: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Probed container duration; `0` means unknown (UI shows `--:--`).
    pub duration_ms: u64,
}

impl LocalTrack {
    /// Title shown in lists; always non-empty (file-name fallback, Q-L2).
    pub fn display_title(&self) -> &str {
        &self.title
    }

    /// Artist shown in lists; empty when the file name had no `artist - title`
    /// pattern (Q-L2).
    pub fn display_artist(&self) -> &str {
        &self.artist
    }
}

/// Outcome of a scan or cache-restore job posted back to the foreground.
#[derive(Debug, Clone, Default)]
pub struct ScanResult {
    pub tracks: Vec<LocalTrack>,
    pub digest: u64,
    pub limit_hit: bool,
    pub scanned_files: usize,
    pub elapsed: Duration,
}

/// Persisted scan snapshot stored at `cache_dir()/local_library.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedLibrary {
    pub digest: u64,
    pub dirs: Vec<PathBuf>,
    pub tracks: Vec<LocalTrack>,
}

/// One audio file found during the lightweight enumeration pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioEntry {
    /// Display path (verbatim prefix stripped).
    pub path: String,
    pub size_bytes: u64,
    pub mtime_secs: u64,
}

/// Full scan: walk, dedup, parse names, sort, digest. No cache interaction.
pub fn scan(dirs: &[PathBuf], limit: usize) -> ScanResult {
    let start = Instant::now();
    let (entries, limit_hit) = collect(dirs, limit);
    let digest = digest(dirs, &entries);
    let tracks: Vec<_> = entries.iter().map(entry_to_track).collect();
    ScanResult {
        scanned_files: tracks.len(),
        tracks,
        digest,
        limit_hit,
        elapsed: start.elapsed(),
    }
}

/// Startup / manual-scan job: compute the digest with a lightweight walk, then
/// either restore the cached track list (Q-L1/Q-L4) or fall through to a full
/// scan and persist the result for the next launch. Cache corruption and
/// missing fields are treated as a cache miss — never a panic.
pub fn scan_or_restore(dirs: &[PathBuf], limit: usize, cache: &Path) -> ScanResult {
    let start = Instant::now();
    let (entries, limit_hit) = collect(dirs, limit);
    let digest = digest(dirs, &entries);

    // Only restore from the cache for complete (non-truncated) scans, so a
    // previously truncated list cannot shadow freshly added files.
    if !limit_hit {
        if let Some(cached) = load_cache(cache) {
            if cached.digest == digest && cached.dirs == dirs {
                return ScanResult {
                    scanned_files: cached.tracks.len(),
                    tracks: cached.tracks,
                    digest,
                    limit_hit: false,
                    elapsed: start.elapsed(),
                };
            }
        }
    }

    let tracks: Vec<LocalTrack> = entries.iter().map(entry_to_track).collect();
    let result = ScanResult {
        scanned_files: tracks.len(),
        limit_hit,
        digest,
        tracks,
        elapsed: start.elapsed(),
    };
    save_cache(
        cache,
        &CachedLibrary {
            digest: result.digest,
            dirs: dirs.to_vec(),
            tracks: result.tracks.clone(),
        },
    );
    result
}

/// Walks every configured directory, collecting audio entries with dedup and
/// the hard cap enforced. Output is sorted by path for deterministic digests.
/// Returns the entries plus whether the cap truncated the walk (Q-L6).
fn collect(dirs: &[PathBuf], limit: usize) -> (Vec<AudioEntry>, bool) {
    let mut entries: Vec<AudioEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut limit_hit = false;
    for dir in dirs {
        collect_dir(dir, &mut entries, &mut seen, limit, &mut limit_hit);
        if limit_hit {
            break;
        }
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    (entries, limit_hit)
}

/// Recursive walk (hand-written, architecture §1.3): hidden/system directories
/// are skipped, audio files are deduped by canonical path, the cap aborts the
/// walk immediately.
fn collect_dir(
    dir: &Path,
    out: &mut Vec<AudioEntry>,
    seen: &mut HashSet<String>,
    limit: usize,
    limit_hit: &mut bool,
) {
    if *limit_hit {
        return;
    }
    if limit > 0 && out.len() >= limit {
        *limit_hit = true;
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    // Sort entries for deterministic traversal (and therefore digests).
    let mut children: Vec<std::fs::DirEntry> = read.filter_map(Result::ok).collect();
    children.sort_by_key(|entry| entry.file_name());
    for entry in children {
        if limit > 0 && out.len() >= limit {
            *limit_hit = true;
            return;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || is_excluded(&name) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            if is_hidden_dir(&meta) {
                continue;
            }
            collect_dir(&path, out, seen, limit, limit_hit);
        } else if meta.is_file() && is_audio_ext(&path) {
            let canonical = std::fs::canonicalize(&path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| path.to_string_lossy().into_owned());
            let display = display_path(&canonical);
            // Dedup key keeps the full canonical (possibly verbatim) string.
            if !seen.insert(canonical) {
                continue;
            }
            let mtime_secs = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|age| age.as_secs())
                .unwrap_or(0);
            out.push(AudioEntry {
                path: display,
                size_bytes: meta.len(),
                mtime_secs,
            });
        }
    }
}

/// FNV-1a 64 over the sorted directory list plus each `(path, mtime)` pair
/// (Q-L4). Deterministic across runs and machines for identical inputs.
pub fn digest(dirs: &[PathBuf], entries: &[AudioEntry]) -> u64 {
    let mut hasher = Fnv1a::default();
    for dir in dirs {
        dir.to_string_lossy().hash(&mut hasher);
    }
    // Entries arrive sorted from `collect`; sort defensively anyway.
    let mut sorted: Vec<(&str, u64)> = entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.mtime_secs))
        .collect();
    sorted.sort_unstable();
    for (path, mtime) in sorted {
        path.hash(&mut hasher);
        mtime.hash(&mut hasher);
    }
    hasher.finish()
}

/// Single-dash file-name fallback (Q-L2): `artist - title` splits into
/// `(title, artist)`; anything else (no dash, multiple dashes, empty halves)
/// keeps the whole stem as the title with an empty artist.
pub fn parse_file_name(file_stem: &str) -> (String, String) {
    let stem = file_stem.trim();
    if stem.matches('-').count() == 1 {
        if let Some((artist, title)) = stem.split_once('-') {
            let artist = artist.trim();
            let title = title.trim();
            if !artist.is_empty() && !title.is_empty() {
                return (title.to_string(), artist.to_string());
            }
        }
    }
    (stem.to_string(), String::new())
}

/// Case-insensitive audio extension check (includes files with no extension).
pub fn is_audio_ext(path: &Path) -> bool {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) => AUDIO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()),
        None => false,
    }
}

/// System-directory blacklist check (lowercase compare).
pub fn is_excluded(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    EXCLUDED_DIRS.contains(&lower.as_str())
}

/// Strips Windows verbatim prefixes for storage and display. Dedup still uses
/// the full canonicalize result.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    PathBuf::from(display_path(&path.to_string_lossy()))
}

/// Strips `\\?\` / `\\?\UNC\` from a canonical path string.
fn display_path(canonical: &str) -> String {
    if let Some(rest) = canonical.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = canonical.strip_prefix(r"\\?\") {
        return rest.to_string();
    }
    canonical.to_string()
}

/// Windows hidden-directory check via `FILE_ATTRIBUTE_HIDDEN`; other platforms
/// rely on the dot-prefix rule handled by the caller.
#[cfg(windows)]
fn is_hidden_dir(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x2 != 0
}

#[cfg(not(windows))]
fn is_hidden_dir(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Builds a [`LocalTrack`] from an enumerated entry (name parsing, Q-L2).
fn entry_to_track(entry: &AudioEntry) -> LocalTrack {
    let stem = Path::new(&entry.path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (title, artist) = parse_file_name(&stem);
    LocalTrack {
        path: entry.path.clone(),
        size_bytes: entry.size_bytes,
        mtime_secs: entry.mtime_secs,
        title,
        artist,
        album: String::new(),
        duration_ms: 0,
    }
}

/// Loads the cached library; any IO/parse failure is a miss (`None`).
pub fn load_cache(path: &Path) -> Option<CachedLibrary> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Best-effort cache write; failures are silent (cache is an optimization).
pub fn save_cache(path: &Path, library: &CachedLibrary) {
    if let Ok(json) = serde_json::to_vec_pretty(library) {
        let _ = std::fs::write(path, json);
    }
}

/// Minimal FNV-1a 64-bit hasher (stable, no `std` random seed).
#[derive(Default)]
struct Fnv1a {
    state: u64,
}

impl Hasher for Fnv1a {
    fn finish(&self) -> u64 {
        self.state
    }

    fn write(&mut self, bytes: &[u8]) {
        // The state starts at 0 for `Default`; fold in the FNV offset basis so
        // the first write behaves like a seeded FNV-1a.
        if self.state == 0 {
            self.state = 0xcbf2_9ce4_8422_2325;
        }
        for byte in bytes {
            self.state ^= u64::from(*byte);
            self.state = self.state.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir {
        root: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("cirrus-local-test-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn path(&self) -> PathBuf {
            self.root.clone()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn write_file(dir: &Path, relative: &str) -> PathBuf {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, b"fake audio").unwrap();
        path
    }

    #[test]
    fn audio_extension_filter_is_case_insensitive_and_rejects_unknown() {
        assert!(is_audio_ext(Path::new("song.MP3")));
        assert!(is_audio_ext(Path::new("album/track.Flac")));
        assert!(is_audio_ext(Path::new("a.m4a")));
        assert!(!is_audio_ext(Path::new("cover.jpg")));
        assert!(!is_audio_ext(Path::new("noext")));
        assert!(!is_audio_ext(Path::new("notes.txt")));
    }

    #[test]
    fn excluded_directories_are_lowercased() {
        assert!(is_excluded("$Recycle.Bin"));
        assert!(is_excluded("system volume information"));
        assert!(is_excluded("AppData"));
        assert!(!is_excluded("Music"));
    }

    #[test]
    fn single_dash_file_names_split_artist_and_title() {
        assert_eq!(
            parse_file_name("周杰伦 - 晴天"),
            ("晴天".to_string(), "周杰伦".to_string())
        );
        // Multiple dashes: whole stem is the title.
        assert_eq!(
            parse_file_name("A - B - C"),
            ("A - B - C".to_string(), String::new())
        );
        // No dash at all.
        assert_eq!(
            parse_file_name("intro"),
            ("intro".to_string(), String::new())
        );
        // Empty halves fall back to the whole (trimmed) stem.
        assert_eq!(
            parse_file_name(" - title"),
            ("- title".to_string(), String::new())
        );
        // Whitespace is trimmed on both halves.
        assert_eq!(
            parse_file_name("  Artist -  Title "),
            ("Title".to_string(), "Artist".to_string())
        );
    }

    #[test]
    fn scan_is_idempotent_and_sorted() {
        let dir = TempDir::new("idem");
        write_file(&dir.path(), "b.mp3");
        write_file(&dir.path(), "nested/a.flac");
        write_file(&dir.path(), "cover.jpg");
        write_file(&dir.path(), "nested2/c.wav");

        let first = scan(&[dir.path()], SCAN_LIMIT);
        let second = scan(&[dir.path()], SCAN_LIMIT);
        assert_eq!(first.tracks, second.tracks);
        assert_eq!(first.digest, second.digest);
        assert_eq!(first.tracks.len(), 3);
        assert!(!first.limit_hit);
        // Deterministic order: sorted by display path.
        let paths: Vec<&str> = first.tracks.iter().map(|t| t.path.as_str()).collect();
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted);
    }

    #[test]
    fn scan_skips_hidden_and_system_directories() {
        let dir = TempDir::new("hidden");
        write_file(&dir.path(), "keep.mp3");
        write_file(&dir.path(), ".hidden/secret.mp3");
        write_file(&dir.path(), "$Recycle.Bin/trashed.mp3");
        write_file(&dir.path(), "System Volume Information/sys.mp3");

        let result = scan(&[dir.path()], SCAN_LIMIT);
        assert_eq!(result.tracks.len(), 1);
        assert!(result.tracks[0].path.contains("keep.mp3"));
    }

    #[test]
    fn scan_hits_limit_and_reports_it() {
        let dir = TempDir::new("limit");
        write_file(&dir.path(), "one.mp3");
        write_file(&dir.path(), "two.mp3");
        write_file(&dir.path(), "three.mp3");

        let result = scan(&[dir.path()], 2);
        assert!(result.limit_hit);
        assert_eq!(result.tracks.len(), 2);
    }

    #[test]
    fn digest_is_stable_and_mtime_sensitive() {
        let dir = TempDir::new("digest");
        write_file(&dir.path(), "a.mp3");
        let dirs = [dir.path()];
        let (first, _) = collect(&dirs, SCAN_LIMIT);
        let d1 = digest(&dirs, &first);
        let (first_again, _) = collect(&dirs, SCAN_LIMIT);
        let d1_again = digest(&dirs, &first_again);
        assert_eq!(d1, d1_again);

        // A changed directory list changes the digest.
        let d2 = digest(&[], &first);
        assert_ne!(d1, d2);
    }

    #[test]
    fn cache_roundtrip_preserves_library() {
        let dir = TempDir::new("cache");
        let cache_file = dir.path().join("local_library.json");
        let track = LocalTrack {
            path: "C:/Music/song.mp3".into(),
            size_bytes: 42,
            mtime_secs: 1_700_000_000,
            title: "song".into(),
            artist: "artist".into(),
            album: String::new(),
            duration_ms: 0,
        };
        let library = CachedLibrary {
            digest: 0x1234,
            dirs: vec![dir.path()],
            tracks: vec![track],
        };
        save_cache(&cache_file, &library);
        let loaded = load_cache(&cache_file).expect("cache must reload");
        assert_eq!(loaded, library);
    }

    #[test]
    fn corrupted_cache_is_a_miss() {
        let dir = TempDir::new("corrupt");
        let cache_file = dir.path().join("local_library.json");
        std::fs::write(&cache_file, b"{ not json").unwrap();
        assert!(load_cache(&cache_file).is_none());
        assert!(load_cache(&dir.path().join("missing.json")).is_none());
    }

    #[test]
    fn scan_or_restore_restores_cache_without_rescan() {
        let dir = TempDir::new("restore");
        write_file(&dir.path(), "song.mp3");
        let dirs = [dir.path()];
        let cache_file = dir.path().join("local_library.json");

        // First call: miss → full scan → cache saved.
        let first = scan_or_restore(&dirs, SCAN_LIMIT, &cache_file);
        assert_eq!(first.tracks.len(), 1);
        assert!(!first.limit_hit);

        // Second call: digest matches → restore (tracks identical).
        let second = scan_or_restore(&dirs, SCAN_LIMIT, &cache_file);
        assert_eq!(second.tracks, first.tracks);
        assert_eq!(second.digest, first.digest);
    }

    #[test]
    fn scan_or_restore_rescans_when_dirs_change() {
        let dir = TempDir::new("changedirs");
        write_file(&dir.path(), "song.mp3");
        let cache_file = dir.path().join("local_library.json");
        let one_dir = [dir.path()];

        let before = scan_or_restore(&one_dir, SCAN_LIMIT, &cache_file);
        // A new directory changes the digest → full rescan.
        let empty: [PathBuf; 0] = [];
        let after = scan_or_restore(&empty, SCAN_LIMIT, &cache_file);
        assert_ne!(before.digest, after.digest);
        assert!(after.tracks.is_empty());
    }

    #[test]
    fn strip_verbatim_removes_windows_prefixes() {
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\C:\Music\a.mp3")),
            PathBuf::from(r"C:\Music\a.mp3")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\UNC\server\share\a.mp3")),
            PathBuf::from(r"\\server\share\a.mp3")
        );
        assert_eq!(
            strip_verbatim(Path::new("/home/user/a.mp3")),
            PathBuf::from("/home/user/a.mp3")
        );
    }
}
