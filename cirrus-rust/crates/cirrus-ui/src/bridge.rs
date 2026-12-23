//! Foreground GPUI bridge: two independent channels and their async pumps.
//!
//! `CoreHost` and `AppState` are deliberately separate entities so that no
//! update ever re-enters the same entity lock. `Core` only pushes
//! `UiMessage`s into `UiBridge` (which merely calls `try_send`), and the
//! `UiMessagePump` is the sole owner of `Receiver<UiMessage>`. Likewise `Core`
//! only holds `CoreTx`, while `CoreMessagePump` solely awaits
//! `Receiver<CoreMessage>`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use cirrus_app::{
    AppState, Command, Core, CoreMailbox, CoreMessage, CoreTx, ProgressSnapshot, UiMessage, UiPort,
};
use cirrus_net::Api;
use cirrus_player::{Event as PlayerEvent, Player, PlayerStatus};
use gpui_kit::{App, AppContext as _, AsyncApp, Entity};

use crate::assets::AssetCache;

/// Channel-backed implementation of `UiPort`: never touches `&mut App`.
#[derive(Clone)]
pub struct UiBridge {
    tx: Sender<UiMessage>,
}

impl UiBridge {
    pub fn channel() -> (Self, Receiver<UiMessage>) {
        let (tx, rx) = async_channel::bounded(512);
        (Self { tx }, rx)
    }
}

impl UiPort for UiBridge {
    fn send(&self, msg: UiMessage) {
        let _ = self.tx.try_send(msg);
    }
}

/// Sole foreground owner of `Core`. Never shared across threads.
pub struct CoreHost {
    pub core: Core,
}

impl CoreHost {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// Called only by foreground `cx.listener` handlers.
    pub fn handle(&mut self, command: Command) {
        self.core.handle(command);
    }

    /// Called only by `CoreMessagePump` on the GPUI foreground task.
    pub fn dispatch(&mut self, message: CoreMessage) {
        match message {
            CoreMessage::Command(command) => self.core.handle(command),
            CoreMessage::Apply(apply) => apply(&mut self.core),
            CoreMessage::Tick(sample) => self.core.on_tick(sample),
            CoreMessage::PlayerEvent(event) => self.core.on_player_event(event),
        }
    }
}

/// Builds all runtime entities and starts the two foreground pumps + 4 Hz ticker.
pub fn build_runtime(cx: &mut App) -> (Entity<CoreHost>, Entity<AppState>, Arc<AssetCache>) {
    let (core_tx, core_rx) = CoreMailbox::channel();
    let (ui_bridge, ui_rx) = UiBridge::channel();
    let assets = AssetCache::new(ui_bridge.clone());
    let app_state = cx.new(|_| AppState::default());

    let settings = cirrus_app::Settings::load();
    let api = Arc::new(Api::with_session(cirrus_net::Session::load(
        &cirrus_app::paths::session_file(),
    )));
    let alive = Arc::new(AtomicBool::new(true));
    let events_tx = core_tx.clone();
    let player = Player::spawn(settings.volume, move |event: PlayerEvent| {
        events_tx.post(CoreMessage::PlayerEvent(event));
    });
    let status = player.status();

    let core = Core::new(
        Arc::new(ui_bridge),
        core_tx.clone(),
        api,
        player,
        Arc::clone(&status),
        Arc::clone(&alive),
    );
    let core_host = cx.new(|_| CoreHost::new(core));

    start_core_pump(cx, core_host.downgrade(), core_rx);
    start_ui_pump(cx, app_state.clone(), ui_rx, Arc::clone(&assets));
    start_ticker(cx, core_tx, status, alive);

    (core_host, app_state, assets)
}

fn start_core_pump(cx: &mut App, host: gpui_kit::WeakEntity<CoreHost>, rx: Receiver<CoreMessage>) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(message) = rx.recv().await {
            if host
                .update(cx, |core_host, _cx| core_host.dispatch(message))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

fn start_ui_pump(
    cx: &mut App,
    app_state: Entity<AppState>,
    rx: Receiver<UiMessage>,
    assets: Arc<AssetCache>,
) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        let mut last_qr_url = String::new();
        while let Ok(message) = rx.recv().await {
            if let UiMessage::StateSnapshot(ref snapshot) = message {
                if snapshot.qr_url != last_qr_url {
                    last_qr_url = snapshot.qr_url.clone();
                    if !last_qr_url.is_empty() {
                        assets.generate_qr(&last_qr_url);
                    }
                }
                assets.prefetch(snapshot);
            }
            // Strong handle: `Entity::update` panics if the entity was released,
            // which cannot happen while `RootView` holds a strong reference.
            app_state.update(cx, |state, inner_cx| {
                state.apply(message);
                inner_cx.notify();
            });
        }
    })
    .detach();
}

/// Independent 4 Hz ticker reading lock-free `PlayerStatus` atomics.
fn start_ticker(cx: &mut App, tx: CoreTx, status: Arc<PlayerStatus>, alive: Arc<AtomicBool>) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        while alive.load(Ordering::Relaxed) {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let sample = ProgressSnapshot {
                position_ms: status.position_ms(),
                duration_ms: status.duration_ms(),
                playing: status.is_playing(),
                lyric_index: -1,
            };
            tx.post(CoreMessage::Tick(sample));
        }
    })
    .detach();
}
