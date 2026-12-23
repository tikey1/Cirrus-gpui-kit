//! Right-side drawer: scrolling highlighted lyrics and play queue.
//!
//! Queue rows dispatch `Command::PlayId` (the baseline UI lacked a direct
//! click-to-play entry in the queue).

use cirrus_app::{AppState, Command};
use gpui_kit::component::StyledExt;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        ActiveTheme, Sizable,
    },
    div, px, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::i18n::tr;
use crate::root::RootView;
use crate::views::common::{cover_box, format_duration, placeholder_line};

/// Renders the right-side drawer when `state.drawer_open` is true.
pub fn drawer(
    state: &AppState,
    drawer_tab: &str,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    if !state.drawer_open {
        return div().into_any_element();
    }
    let theme = cx.theme();
    let locale = &state.locale;
    let active = drawer_tab;

    let lyrics_command = Command::ToggleDrawer(true);
    let queue_command = Command::ToggleDrawer(true);
    let close_command = Command::ToggleDrawer(false);

    let mut column = div()
        .w(px(340.))
        .flex_none()
        .h_full()
        .flex_col()
        .bg(theme.popover)
        .border_l(px(1.))
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_4()
                .py_3()
                .border_b(px(1.))
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("drawer-tab-lyrics")
                                .label(tr(locale, "nav.lyrics"))
                                .when(active == "lyrics", |b| b.primary())
                                .when(active != "lyrics", |b| b.ghost())
                                .xsmall()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.drawer_tab = "lyrics".into();
                                    this.send(lyrics_command.clone(), cx);
                                })),
                        )
                        .child(
                            Button::new("drawer-tab-queue")
                                .label(tr(locale, "drawer.queue"))
                                .when(active == "queue", |b| b.primary())
                                .when(active != "queue", |b| b.ghost())
                                .xsmall()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.drawer_tab = "queue".into();
                                    this.send(queue_command.clone(), cx);
                                })),
                        ),
                )
                .child(
                    Button::new("drawer-close")
                        .icon(IconName::X)
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send(close_command.clone(), cx);
                        })),
                ),
        );

    if active == "queue" {
        column = column
            .child(
                div()
                    .px_4()
                    .py_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} · {}",
                        tr(locale, "drawer.queue"),
                        state.data.queue.len()
                    )),
            )
            .child(
                div()
                    .id("drawer-queue")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_4()
                    .child(state.data.queue.iter().enumerate().fold(
                        div().flex_col().gap_1(),
                        |acc, (index, track)| {
                            let command = Command::PlayId(track.id);
                            let is_current =
                                state.data.current.as_ref().map(|t| t.id) == Some(track.id);
                            acc.child(
                                div()
                                    .id(ElementId::named_usize("queue-row", track.id as usize))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .py_2()
                                    .rounded(theme.radius)
                                    .bg(if is_current {
                                        theme.list_active
                                    } else {
                                        theme.transparent
                                    })
                                    .hover(|s| s.bg(theme.list_hover))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.send(command.clone(), cx);
                                    }))
                                    .child(
                                        div()
                                            .w(px(20.))
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("{:02}", index + 1)),
                                    )
                                    .child(cover_box(
                                        &state.covers,
                                        &track.cover,
                                        224,
                                        34.0,
                                        34.0,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_sm()
                                                    .text_color(if is_current {
                                                        theme.primary
                                                    } else {
                                                        theme.foreground
                                                    })
                                                    .child(track.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(track.artists.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format_duration(track.duration)),
                                    ),
                            )
                        },
                    )),
            );
    } else {
        let active_index = state.progress.lyric_index;
        let mut lines = div().flex_col().gap_3().px_5().py_4();
        if state.lyrics.lines.is_empty() {
            lines = lines.child(placeholder_line(tr(locale, "drawer.nolyrics"), cx));
        }
        for (index, line) in state.lyrics.lines.iter().enumerate() {
            let is_active = index as i64 == active_index;
            lines = lines.child(
                div()
                    .id(ElementId::named_usize("lyric-line", index))
                    .py_1()
                    .text_sm()
                    .when(is_active, |d| {
                        d.font_semibold().text_color(theme.primary).text_base()
                    })
                    .when(!is_active, |d| d.text_color(theme.muted_foreground))
                    .child(line.text.clone())
                    .when(!line.translation.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(line.translation.clone()),
                        )
                    }),
            );
        }
        column = column.child(
            div()
                .id("drawer-lyrics")
                .flex_1()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex_col()
                        .gap_2()
                        .px_5()
                        .pt_4()
                        .text_sm()
                        .font_semibold()
                        .text_color(theme.foreground)
                        .child(tr(locale, "drawer.nowplaying")),
                )
                .child(lines),
        );
    }

    column.into_any_element()
}
