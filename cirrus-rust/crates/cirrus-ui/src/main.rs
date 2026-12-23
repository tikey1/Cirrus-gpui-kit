//! Cirrus — a NetEase Cloud Music desktop client built with gpui-kit 1.1.
//!
//! Original app: <https://github.com/brandonw3612/Cirrus> (C# / .NET NativeAOT,
//! WinUI 3 on Windows + SwiftUI on macOS). This build replaces both UI stacks
//! with pure Rust + <https://github.com/longbridge/gpui-kit>.
//!
//! Process layout:
//! ```text
//! GPUI foreground (UI thread)       worker threads              audio thread
//! ├─ CoreHost (Entity<Core>)  <---- ├─ CoreTx::Apply / Tick      ├─ PlayerStatus atomics
//! ├─ AppState (Entity<snapshot>) <--├─ UiBridge::try_send         └─ PlayerEvent callback
//! ├─ CoreMessagePump / UiMessagePump└─ AssetCache cover/QR bytes
//! └─ 4 Hz ticker (background timer)
//! ```

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod bridge;
mod i18n;
mod root;
mod theme;
mod views;

use gpui_kit::{AppContext as _, TaskExt as _, WindowOptions};

fn main() {
    let settings = cirrus_app::Settings::load();

    gpui_kit::application()
        // AllAssets embeds the full Lucide catalog so every IconName resolves
        // from the single executable without external files.
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx); // must be first
            theme::apply(cx, &settings.theme);

            let (core_host, app_state, _assets) = bridge::build_runtime(cx);
            core_host.update(cx, |host, _cx| host.core.bootstrap());

            let host_for_view = core_host.clone();
            let state_for_view = app_state.clone();
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    root::RootView::new(window, cx, host_for_view.clone(), state_for_view.clone())
                })
            })
            .detach_and_log_err(cx);
        });
}
