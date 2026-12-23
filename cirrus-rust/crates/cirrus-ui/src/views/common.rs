//! Reusable presentation primitives shared by every page and bar.
//!
//! All views consume a plain [`AppState`] snapshot and dispatch typed
//! [`Command`]s through `cx.listener`. No view reads or updates another entity
//! from `render`.

use std::collections::HashMap;

use cirrus_app::{AppState, Command};
use cirrus_net::{Album, Artist, Playlist, Track, User};
use gpui_kit::component::StyledExt;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        ActiveTheme, Icon, Sizable,
    },
    div, img, px, App, Context, ElementId, ImageSource, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage,
};

use crate::assets::cover_name;
use crate::i18n::tr;
use crate::root::RootView;

/// Resolves a downloaded cover/avatar into a GPUI image source.
pub fn cover_source(
    covers: &HashMap<String, Vec<u8>>,
    url: &str,
    size: u32,
) -> Option<ImageSource> {
    let name = cover_name(url, size);
    let bytes = covers.get(&name)?;
    crate::assets::image_source(bytes)
}

/// Fixed-size rounded cover box with a themed placeholder when not yet downloaded.
pub fn cover_box(
    covers: &HashMap<String, Vec<u8>>,
    url: &str,
    size: u32,
    width: f32,
    height: f32,
    cx: &App,
) -> gpui_kit::AnyElement {
    let theme = cx.theme();
    let base = div()
        .w(gpui_kit::px(width))
        .h(gpui_kit::px(height))
        .flex_none()
        .rounded(theme.radius)
        .overflow_hidden()
        .bg(theme.secondary);
    match cover_source(covers, url, size) {
        Some(source) => base
            .child(img(source).size_full().object_fit(ObjectFit::Cover))
            .into_any_element(),
        None => base
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Music)
                            .size(gpui_kit::px(height * 0.38))
                            .text_color(theme.muted_foreground),
                    ),
            )
            .into_any_element(),
    }
}

/// Small icon-only button that dispatches a command on click.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    tooltip: &'static str,
    command: Command,
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    Button::new(id)
        .icon(icon)
        .tooltip(tooltip)
        .ghost()
        .small()
        .on_click(cx.listener(move |this, _, _, cx| this.send(command.clone(), cx)))
}

/// Section title with an optional trailing action button.
pub fn section_header(
    title: impl Into<SharedString>,
    action: Option<(&'static str, Command)>,
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    let title: SharedString = title.into();
    let mut row = div().flex().items_center().justify_between().pb_3().child(
        div()
            .text_lg()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(title),
    );
    if let Some((label, command)) = action {
        row = row.child(
            Button::new((ElementId::Name("section-action".into()), label))
                .label(label)
                .ghost()
                .xsmall()
                .on_click(cx.listener(move |this, _, _, cx| this.send(command.clone(), cx))),
        );
    }
    row
}

/// A single track row with domain-derived `ElementId` and play / like actions.
pub fn track_row(
    source: &'static str,
    track: &Track,
    index: usize,
    liked: bool,
    state: &AppState,
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    let locale = &state.locale;
    let theme = cx.theme();
    let track_id = track.id;
    let play_command = Command::PlayFrom {
        source: source.to_string(),
        index,
    };
    let like_command = Command::ToggleLike;
    let is_current = state.data.current.as_ref().map(|t| t.id) == Some(track.id);
    let name_color = if is_current {
        theme.primary
    } else {
        theme.foreground
    };

    div()
        .id(ElementId::named_usize("track-row", track_id as usize))
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .hover(|style| style.bg(theme.list_hover))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| this.send(play_command.clone(), cx)))
        .child(
            div()
                .w(px(22.))
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(format!("{:02}", index + 1)),
        )
        .child(cover_box(&state.covers, &track.cover, 224, 40.0, 40.0, cx))
        .child(
            div()
                .flex_1()
                .min_w(px(80.))
                .overflow_hidden()
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_medium()
                        .text_color(name_color)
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
                .w(px(150.))
                .truncate()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(track.album.clone()),
        )
        .child(
            div()
                .w(px(56.))
                .text_right()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format_duration(track.duration)),
        )
        .child(
            Button::new(("like", track_id))
                .icon(if liked {
                    IconName::Heart
                } else {
                    IconName::HeartOff
                })
                .tooltip(tr(locale, "action.play"))
                .ghost()
                .xsmall()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(like_command.clone(), cx);
                })),
        )
        .into_any_element()
}

/// Playlist / album / artist card with a domain-derived click command.
pub fn playlist_card(
    kind: &'static str,
    id: u64,
    cover: &str,
    title: &str,
    subtitle: &str,
    state: &AppState,
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let command = Command::OpenDetail {
        kind: kind.to_string(),
        id,
    };
    div()
        .id(ElementId::named_usize("card", id as usize))
        .w(px(164.))
        .flex_none()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded(theme.radius_lg)
        .hover(|style| style.bg(theme.list_hover))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| this.send(command.clone(), cx)))
        .child(cover_box(&state.covers, cover, 224, 148.0, 148.0, cx))
        .child(
            div()
                .truncate()
                .text_sm()
                .font_medium()
                .text_color(theme.foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .truncate()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(subtitle.to_string()),
        )
        .into_any_element()
}

pub fn playlist_grid(
    playlists: &[Playlist],
    state: &AppState,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    let mut row = div().flex().flex_wrap().gap_3();
    for playlist in playlists {
        row = row.child(playlist_card(
            "playlist",
            playlist.id,
            &playlist.cover,
            &playlist.name,
            &playlist.creator,
            state,
            cx,
        ));
    }
    row.into_any_element()
}

pub fn album_grid(
    albums: &[Album],
    state: &AppState,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    let mut row = div().flex().flex_wrap().gap_3();
    for album in albums {
        row = row.child(playlist_card(
            "album",
            album.id,
            &album.cover,
            &album.name,
            &album.artist,
            state,
            cx,
        ));
    }
    row.into_any_element()
}

pub fn artist_grid(
    artists: &[Artist],
    state: &AppState,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    let mut row = div().flex().flex_wrap().gap_3();
    for artist in artists {
        row = row.child(playlist_card(
            "artist",
            artist.id,
            &artist.cover,
            &artist.name,
            tr(&state.locale, "tab.artist"),
            state,
            cx,
        ));
    }
    row.into_any_element()
}

pub fn user_grid(
    users: &[User],
    state: &AppState,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    let mut row = div().flex().flex_wrap().gap_3();
    for user in users {
        row = row.child(playlist_card(
            "user",
            user.id,
            &user.avatar,
            &user.name,
            &format!("{} {}", user.followers, tr(&state.locale, "unit.fans")),
            state,
            cx,
        ));
    }
    row.into_any_element()
}

/// Centered empty / loading placeholder.
pub fn placeholder_line(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .py_6()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into().to_string())
}

/// One-off toast overlay anchored at the bottom center of the main area.
pub fn toast_overlay(toast: Option<&str>, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    let Some(message) = toast else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    div()
        .absolute()
        .bottom(px(96.))
        .left(px(0.))
        .right(px(0.))
        .flex()
        .justify_center()
        .child(
            div()
                .px_4()
                .py_2()
                .rounded(theme.radius_lg)
                .bg(theme.popover)
                .border_1()
                .border_color(theme.border)
                .text_sm()
                .text_color(theme.popover_foreground)
                .child(message.to_string()),
        )
        .into_any_element()
}

/// Formats milliseconds as `m:ss`.
pub fn format_duration(ms: u64) -> String {
    let total = ms / 1000;
    format!("{}:{:02}", total / 60, total % 60)
}

/// Formats milliseconds as `m:ss`, or `--:--` when the duration is unknown
/// (local files whose symphonia probe returned 0; seeking is disabled then).
pub fn format_duration_or_placeholder(ms: u64) -> String {
    if ms == 0 {
        "--:--".to_string()
    } else {
        format_duration(ms)
    }
}
