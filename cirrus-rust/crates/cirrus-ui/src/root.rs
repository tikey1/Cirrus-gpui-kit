//! Root view: title bar, sidebar, page, floating player bar, drawer and overlays.
//!
//! All rendering reads only `self.snapshot` (a plain `AppState` clone refreshed
//! by `cx.observe_in`); no `render` body reads or updates another entity.

use cirrus_app::{AppState, Command};
use gpui_kit::component::StyledExt;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        input::{InputEvent, InputState},
        slider::{SliderEvent, SliderState, SliderValue},
        ActiveTheme, Sizable,
    },
    div, px, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    Window,
};

use crate::bridge::CoreHost;
use crate::i18n::tr;
use crate::views::{
    common::toast_overlay, drawer, login_modal, pages, player_bar, sidebar::sidebar,
};

pub struct RootView {
    pub core_host: Entity<CoreHost>,
    /// Keeps the state entity alive for the lifetime of the root view.
    #[allow(dead_code)]
    pub app_state: Entity<AppState>,
    /// Plain snapshot refreshed by `observe_in`; the only data read in `render`.
    pub snapshot: AppState,
    pub search_input: Entity<InputState>,
    /// Manual path entry for adding local music folders (Settings section).
    pub local_dir_input: Entity<InputState>,
    pub progress_slider: Entity<SliderState>,
    pub volume_slider: Entity<SliderState>,
    pub sidebar_collapsed: bool,
    pub drawer_tab: String,
    pub login_dismissed: bool,
    /// When the current toast appeared; drives its 4s auto-dismiss.
    pub toast_at: Option<std::time::Instant>,
    pub _subscriptions: Vec<Subscription>,
}

impl RootView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        core_host: Entity<CoreHost>,
        app_state: Entity<AppState>,
    ) -> Self {
        let snapshot = cx.read_entity(&app_state, |state, _| state.clone());
        let search_input = cx.new(|cx| InputState::new(window, cx));
        let local_dir_input = cx.new(|cx| InputState::new(window, cx));
        let progress_slider = cx.new(|_| SliderState::new());
        let volume_slider = cx.new(|_| SliderState::new());

        let mut subscriptions = Vec::new();

        // Refresh the local snapshot on every UiMessagePump notification.
        subscriptions.push(
            cx.observe_in(&app_state, window, |this, entity, window, cx| {
                let snapshot = cx.read_entity(&entity, |state, _| state.clone());
                if snapshot.theme != this.snapshot.theme {
                    crate::theme::apply(cx, &snapshot.theme);
                }
                if snapshot.login_open && !this.snapshot.login_open {
                    this.login_dismissed = false;
                }
                this.sidebar_collapsed = snapshot.sidebar_collapsed;
                this.drawer_tab = snapshot.drawer_tab.clone();
                let duration = snapshot.progress.duration_ms as f32;
                let position = snapshot.progress.position_ms as f32;
                let ratio = if duration > 0.0 {
                    (position / duration * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                this.progress_slider
                    .update(cx, |slider, cx| slider.set_value(ratio, window, cx));
                this.volume_slider.update(cx, |slider, cx| {
                    slider.set_value(snapshot.volume * 100.0, window, cx)
                });
                this.snapshot = snapshot;
                if this.snapshot.toast.is_some() {
                    this.toast_at = Some(std::time::Instant::now());
                }
                cx.notify();
            }),
        );

        subscriptions.push(cx.subscribe_in(
            &search_input,
            window,
            |this, input, event, _window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    let keyword = input.read(cx).value().to_string();
                    this.send(Command::Search(keyword), cx);
                }
            },
        ));

        // Enter in the settings folder input adds the directory (the Add
        // button reads the same state at click time).
        subscriptions.push(cx.subscribe_in(
            &local_dir_input,
            window,
            |this, input, event, _window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let path = input.read(cx).value().to_string();
                    this.send(Command::AddLocalDir { path }, cx);
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &progress_slider,
            window,
            |this, _slider, event, _window, cx| {
                if let SliderEvent::Release(SliderValue::Single(percent)) = event {
                    // Never seek while the duration is unknown (G4 guard).
                    if this.snapshot.progress.duration_ms > 0 {
                        let ratio = (*percent / 100.0).clamp(0.0, 1.0) as f64;
                        this.send(Command::Seek(ratio), cx);
                    }
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &volume_slider,
            window,
            |this, _slider, event, _window, cx| {
                if let SliderEvent::Change(SliderValue::Single(percent)) = event {
                    let value = (*percent / 100.0).clamp(0.0, 1.0) as f64;
                    this.send(Command::Volume(value), cx);
                }
            },
        ));

        Self {
            core_host,
            app_state,
            snapshot,
            search_input,
            local_dir_input,
            progress_slider,
            volume_slider,
            sidebar_collapsed: false,
            drawer_tab: "lyrics".into(),
            login_dismissed: false,
            toast_at: None,
            _subscriptions: subscriptions,
        }
    }

    /// Foreground-only command dispatch into the sole `CoreHost` entity.
    pub fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        self.core_host.update(cx, |host, _cx| host.handle(command));
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let locale = &self.snapshot.locale;
        div()
            .h(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px_4()
            .bg(theme.title_bar)
            .border_b(px(1.))
            .border_color(theme.title_bar_border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child(tr(locale, "app.name")),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child(tr(
                        locale,
                        match self.snapshot.data.page.as_str() {
                            "search" => "nav.search",
                            "browse" => "nav.browse",
                            "chart" => "nav.chart",
                            "library" => "nav.library",
                            "cloud" => "nav.cloud",
                            "history" => "nav.history",
                            "local" => "nav.local",
                            "settings" => "nav.settings",
                            "detail" => "nav.library",
                            _ => "nav.foryou",
                        },
                    ))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("title-theme")
                            .icon(if self.snapshot.theme == "light" {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            })
                            .tooltip(tr(locale, "settings.appearance"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send(Command::ToggleTheme, cx);
                            })),
                    )
                    .child(
                        Button::new("title-language")
                            .icon(IconName::Globe)
                            .tooltip(tr(locale, "settings.language"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let next = if this.snapshot.locale == "en-US" {
                                    "zh-CN"
                                } else {
                                    "en-US"
                                };
                                this.send(Command::SetLocale(next.to_string()), cx);
                            })),
                    )
                    .child(
                        Button::new("title-minimize")
                            .icon(IconName::Minus)
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|_, _, window, _| {
                                window.minimize_window();
                            })),
                    ),
            )
    }
}

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let snapshot = &self.snapshot;
        let drawer_tab = self.drawer_tab.clone();

        div()
            .relative()
            .size_full()
            .min_w(px(900.))
            .min_h(px(600.))
            .bg(theme.background)
            .text_color(theme.foreground)
            // `flex_col` only sets the direction; `display` defaults to Block
            // in gpui, which silently disables every `flex_1` below.
            .flex()
            .flex_col()
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .overflow_hidden()
                    .child(sidebar(snapshot, self.sidebar_collapsed, cx))
                    .child(pages::page(snapshot, self, cx))
                    .child(drawer::drawer(snapshot, &drawer_tab, cx)),
            )
            .child(
                div()
                    .h(px(80.))
                    .flex_none()
                    .px_4()
                    .pb_2()
                    .child(player_bar::player_bar(snapshot, &drawer_tab, self, cx)),
            )
            .child(login_modal::login_modal(snapshot, self.login_dismissed, cx))
            // Toast auto-dismisses after 4s; the 4 Hz ticker guarantees a
            // repaint once it expires.
            .child(toast_overlay(
                snapshot.toast.as_deref().filter(|_| {
                    self.toast_at
                        .is_some_and(|t| t.elapsed().as_secs_f32() < 4.0)
                }),
                cx,
            ))
    }
}
