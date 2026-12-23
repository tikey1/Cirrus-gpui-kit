//! Typed commands from the UI to [`crate::Core`].
//!
//! Replaces the old `ui_page_watch("command")` JSON + `seq` protocol: all
//! payloads are checked at compile time and dispatched directly on the UI
//! thread through `cx.listener`.

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Navigate(String),
    OpenDetail {
        kind: String,
        id: u64,
    },
    OpenSelf,
    PlayFrom {
        source: String,
        index: usize,
    },
    PlayId(u64),
    Toggle,
    Next,
    Prev,
    Seek(f64),
    Volume(f64),
    Search(String),
    SearchTab(String),
    ToggleLike,
    LoginQr,
    Logout,
    SetQuality(i32),
    SetRepeat(String),
    ToggleTheme,
    SetLocale(String),
    Refresh,
    ToggleDrawer(bool),
    PlayAll,
    // -- local music (increment PRD-LOCAL) --------------------------------
    /// Trigger a full library scan on a worker thread ("Scan Now" button).
    ScanLocal,
    /// Play `state.local_tracks[index]` (clears the queue on source switch).
    PlayLocal {
        index: usize,
    },
    /// Play the whole browse list in order (clears the queue on source switch).
    PlayAllLocal,
    /// Append `state.local_tracks[index]` to the local queue tail.
    EnqueueLocal {
        index: usize,
    },
    /// Validate, canonicalize and persist a music folder from Settings.
    AddLocalDir {
        path: String,
    },
    /// Remove `settings.local_dirs[index]` and persist.
    RemoveLocalDir {
        index: usize,
    },
    /// Reserved for P1-4 (Last.fm / NetEase scrobbling); intentionally a no-op.
    Scrobble {
        id: u64,
        seconds: u64,
    },
}

/// Windows `VK_MEDIA_*` virtual keys, used by the P1-4 hotkey fallback.
#[allow(dead_code)]
pub fn media_key(vk: i32) -> Option<Command> {
    match vk {
        0xB3 => Some(Command::Toggle),             // VK_MEDIA_PLAY_PAUSE
        0xB0 => Some(Command::Next),               // VK_MEDIA_NEXT_TRACK
        0xB1 => Some(Command::Prev),               // VK_MEDIA_PREV_TRACK
        0xB2 => Some(Command::ToggleDrawer(true)), // VK_MEDIA_STOP -> show lyrics
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_keys_map_to_commands() {
        assert_eq!(media_key(0xB3), Some(Command::Toggle));
        assert_eq!(media_key(0xB0), Some(Command::Next));
        assert_eq!(media_key(0xB1), Some(Command::Prev));
        assert_eq!(media_key(0xB2), Some(Command::ToggleDrawer(true)));
        assert_eq!(media_key(0x41), None);
    }
}
