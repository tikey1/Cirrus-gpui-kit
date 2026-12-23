//! Channel-based bridge between the foreground GPUI view layer and `Core`.
//!
//! Two independent multi-producer / single-consumer channels:
//! * `CoreTx` -> `CoreMessagePump` (`CoreMessage`): `Core` and its worker
//!   threads only hold `CoreTx`; the `Receiver` is exclusively awaited by the
//!   foreground GPUI task.
//! * `UiBridge` -> `UiMessagePump` (`UiMessage`): `Core` only holds
//!   `Arc<dyn UiPort>`; [`UiBridge`] (in `cirrus-ui`) stores a
//!   `Sender<UiMessage>` and `try_send`s without touching `&mut App` or any
//!   `Entity`, keeping this crate UI-free.

use std::sync::Arc;

use async_channel::{Receiver, Sender};
use cirrus_player::Event as PlayerEvent;

use crate::command::Command;
use crate::core::Core;
use crate::state::{AppState, ProgressSnapshot};

/// Single output seam used by `Core` to push updates towards the UI.
pub trait UiPort: Send + Sync {
    fn send(&self, msg: UiMessage);
}

/// Immutable/cloneable updates delivered to `Entity<AppState>` on the UI thread.
#[derive(Debug, Clone)]
pub enum UiMessage {
    /// Full discrete snapshot (navigation, login, loading, queue, settings…).
    StateSnapshot(Arc<AppState>),
    /// 4 Hz lightweight playback patch.
    Progress(ProgressSnapshot),
    /// One-off user feedback.
    Toast(String),
    /// Scanned login QR code as PNG bytes.
    QrPng(Vec<u8>),
    /// Downloaded cover/avatar bytes, keyed by [`crate::state::AppState::covers`].
    CoverReady { name: String, bytes: Vec<u8> },
    /// Theme mode changed ("light" / "dark").
    ThemeChanged(String),
    /// Locale changed ("zh-CN" / "en-US").
    LocaleChanged(String),
}

/// Messages handled by the foreground `CoreMessagePump` on `Entity<CoreHost>`.
pub enum CoreMessage {
    Command(Command),
    /// Async marshal equivalent to the old `Window::invoke`.
    Apply(Box<dyn FnOnce(&mut Core) + Send>),
    Tick(ProgressSnapshot),
    PlayerEvent(PlayerEvent),
}

/// Cloneable sending half of the core mailbox; never holds the `Receiver`.
#[derive(Clone)]
pub struct CoreTx {
    tx: Sender<CoreMessage>,
}

impl CoreTx {
    pub fn post(&self, msg: CoreMessage) {
        let _ = self.tx.try_send(msg);
    }
}

/// Factory splitting the core mailbox into its sending and receiving halves.
pub struct CoreMailbox;

impl CoreMailbox {
    /// Bounded channel sized for bursts of network completions and 4 Hz ticks.
    pub fn channel() -> (CoreTx, Receiver<CoreMessage>) {
        let (tx, rx) = async_channel::bounded(256);
        (CoreTx { tx }, rx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mailbox_posts_commands_without_receiver() {
        let (tx, rx) = CoreMailbox::channel();
        let sender = tx.clone();
        sender.post(CoreMessage::Command(Command::Toggle));
        match rx.try_recv().unwrap() {
            CoreMessage::Command(Command::Toggle) => {}
            _ => panic!("unexpected message"),
        }
    }
}
