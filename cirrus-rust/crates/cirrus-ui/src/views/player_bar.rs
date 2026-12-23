//! Floating rounded playback bar: transport, progress, volume and drawer toggles.

use cirrus_app::{AppState, Command, QueueKind};
use cirrus_player::RepeatMode;
use gpui_kit::component::{Disableable, StyledExt};
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        slider::Slider,
        ActiveTheme, Sizable,
    },
    div, px, Context, IntoElement, ParentElement, Styled,
};

use crate::i18n::tr;
use crate::root::RootView;
use crate::views::common::{
    cover_box, format_duration, format_duration_or_placeholder, icon_button, placeholder_line,
};

/// Renders the floating player bar anchored above the bottom edge.
pub fn player_bar(
    state: &AppState,
    _drawer_tab: &str,
    view: &RootView,
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let locale = &state.locale;
    let current = state.data.current.as_ref();
    let is_local = state.data.queue_kind == QueueKind::Local;
    let playing = state.progress.playing || state.data.playing;
    let liked = !is_local
        && current
            .map(|track| state.data.liked.contains(&track.id))
            .unwrap_or(false);
    // Display values flow through the State adapters so the bar works for
    // both queue sources (Q-L5).
    let title = state.data.current_title();
    let artist = state.data.current_artist();
    let cover_url = if is_local {
        String::new()
    } else {
        current.map(|track| track.cover.clone()).unwrap_or_default()
    };
    let repeat = RepeatMode::parse(&state.repeat);
    let repeat_icon = match repeat {
        RepeatMode::Sequential => IconName::RepeatOff,
        RepeatMode::RepeatAll => IconName::Repeat,
        RepeatMode::RepeatOne => IconName::Repeat1,
        RepeatMode::Shuffle => IconName::Shuffle,
    };

    let bar = div()
        .flex()
        .items_center()
        .gap_4()
        .h(px(68.))
        .px_4()
        .rounded(theme.radius_lg)
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .child(if title.is_empty() {
            div()
                .w(px(230.))
                .child(placeholder_line(tr(locale, "state.nothing"), cx))
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap_3()
                .w(px(230.))
                .child(cover_box(&state.covers, &cover_url, 320, 46.0, 46.0, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .font_medium()
                                .text_color(theme.foreground)
                                .child(title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(artist),
                        ),
                )
                .into_any_element()
        })
        .child(
            div()
                .flex_1()
                .flex_col()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            Button::new("player-prev")
                                .icon(IconName::SkipBack)
                                .tooltip(tr(locale, "action.prev"))
                                .ghost()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send(Command::Prev, cx);
                                })),
                        )
                        .child(
                            Button::new("player-toggle")
                                .icon(if playing {
                                    IconName::Pause
                                } else {
                                    IconName::Play
                                })
                                .tooltip(tr(
                                    locale,
                                    if playing {
                                        "action.pause"
                                    } else {
                                        "action.play"
                                    },
                                ))
                                .primary()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send(Command::Toggle, cx);
                                })),
                        )
                        .child(
                            Button::new("player-next")
                                .icon(IconName::SkipForward)
                                .tooltip(tr(locale, "action.next"))
                                .ghost()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send(Command::Next, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .child(
                            div()
                                .w(px(40.))
                                .text_right()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format_duration(state.progress.position_ms)),
                        )
                        .child(
                            div().flex_1().child(
                                // Seek is disabled while the duration is
                                // unknown (local probe failure → 0): the
                                // UI-side half of the G4 double guard.
                                Slider::new(&view.progress_slider)
                                    .horizontal()
                                    .disabled(progress_duration_ms(state, is_local) == 0),
                            ),
                        )
                        .child(
                            div()
                                .w(px(40.))
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format_duration_or_placeholder(progress_duration_ms(
                                    state, is_local,
                                ))),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .w(px(250.))
                .justify_end()
                .child(
                    // Likes are a NetEase online feature: disabled for the
                    // local source (UI half of the Q-L5 double guard).
                    Button::new("player-like")
                        .icon(if liked {
                            IconName::Heart
                        } else {
                            IconName::HeartOff
                        })
                        .tooltip(tr(locale, "action.play"))
                        .ghost()
                        .xsmall()
                        .disabled(is_local)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.send(Command::ToggleLike, cx);
                        })),
                )
                .child(icon_button(
                    "player-repeat",
                    repeat_icon,
                    tr(locale, repeat.label()),
                    Command::SetRepeat(repeat.as_str().to_string()),
                    cx,
                ))
                .child(
                    // Quality variants only exist for streaming tracks.
                    Button::new("player-quality")
                        .label(tr(locale, quality_label(state.quality)))
                        .ghost()
                        .xsmall()
                        .disabled(is_local)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = if this.snapshot.quality >= 6 {
                                0
                            } else {
                                this.snapshot.quality + 1
                            };
                            this.send(Command::SetQuality(next), cx);
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("player-mute")
                                .icon(if state.volume <= 0.001 {
                                    IconName::VolumeX
                                } else {
                                    IconName::Volume2
                                })
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send(Command::Volume(0.0), cx);
                                })),
                        )
                        .child(
                            div()
                                .w(px(72.))
                                .child(Slider::new(&view.volume_slider).horizontal()),
                        ),
                )
                .child(
                    Button::new("player-lyrics")
                        .icon(IconName::MicVocal)
                        .tooltip(tr(locale, "nav.lyrics"))
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(|this, _, _, cx| {
                            let open = !(this.snapshot.drawer_open && this.drawer_tab == "lyrics");
                            this.drawer_tab = "lyrics".into();
                            this.send(Command::ToggleDrawer(open), cx);
                        })),
                )
                .child(
                    Button::new("player-queue")
                        .icon(IconName::ListMusic)
                        .tooltip(tr(locale, "drawer.queue"))
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(|this, _, _, cx| {
                            let open = !(this.snapshot.drawer_open && this.drawer_tab == "queue");
                            this.drawer_tab = "queue".into();
                            this.send(Command::ToggleDrawer(open), cx);
                        })),
                ),
        );

    bar.into_any_element()
}

fn quality_label(index: i32) -> &'static str {
    match index {
        1 => "quality.higher",
        2 => "quality.lossless",
        3 => "quality.hires",
        4 => "quality.spatial",
        5 => "quality.surround",
        6 => "quality.master",
        _ => "quality.standard",
    }
}

/// Total duration used by the progress row: the live player status wins; for
/// online tracks fall back to the track metadata, for local tracks to the
/// probed value (0 = unknown → `--:--` and a disabled slider).
fn progress_duration_ms(state: &AppState, is_local: bool) -> u64 {
    if state.progress.duration_ms > 0 {
        state.progress.duration_ms
    } else if is_local {
        0
    } else {
        state
            .data
            .current
            .as_ref()
            .map(|track| track.duration)
            .unwrap_or(0)
    }
}
