//! Pure Rust application core for Cirrus.
//!
//! This crate owns the state machine, the 23 typed commands and the two
//! channel ends used to talk to the UI. It deliberately has **zero UI
//! dependencies**: no `gpui_kit`, no `&mut App`, no `Entity`.
//!
//! Threading invariants:
//! 1. `Core` is only ever mutated on the GPUI foreground thread by
//!    `Entity<CoreHost>` (via `CoreMessagePump` or direct `cx.listener`).
//! 2. Worker threads only receive `Arc<Api>` and plain data; they post
//!    `CoreMessage::Apply` back through `CoreTx` and never touch `Core`.
//! 3. A 4 Hz ticker reads lock-free `PlayerStatus` atomics and posts
//!    `CoreMessage::Tick(ProgressSnapshot)`.

pub mod bridge;
pub mod command;
pub mod core;
pub mod local_library;
pub mod paths;
pub mod state;

pub use bridge::{CoreMailbox, CoreMessage, CoreTx, UiMessage, UiPort};
pub use command::Command;
pub use core::{Core, Settings};
pub use local_library::{CachedLibrary, LocalTrack, ScanResult};
pub use state::{AppState, Detail, ProgressSnapshot, QueueKind, ScanPhase, State};
