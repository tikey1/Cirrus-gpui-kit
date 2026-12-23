//! The nine baseline pages: foryou / search / browse / chart / library /
//! cloud / history / detail / settings.

use cirrus_app::{AppState, Command};
use cirrus_player::RepeatMode;
use gpui_kit::component::StyledExt;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        input::Input,
        tab::{Tab, TabBar},
        ActiveTheme, Sizable,
    },
    div, px, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::i18n::tr;
use crate::root::RootView;
use crate::views::common::{
    album_grid, artist_grid, cover_box, icon_button, placeholder_line, playlist_grid,
    section_header, track_row, user_grid,
};
use crate::views::local::{local_settings_section, local_view};

const SEARCH_TABS: &[(&str, &str)] = &[
    ("song", "tab.song"),
    ("playlist", "tab.playlist"),
    ("album", "tab.album"),
    ("artist", "tab.artist"),
    ("user", "tab.user"),
];

/// Builds the currently active page inside the main content area.
pub fn page(state: &AppState, view: &RootView, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .px_6()
        .pt_4()
        .pb_2()
        .child(page_title(state, cx))
        .child(
            div().flex().items_center().gap_2().child(
                Button::new("page-refresh")
                    .icon(IconName::RefreshCw)
                    .tooltip(tr(&state.locale, "action.refresh"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send(Command::Refresh, cx);
                    })),
            ),
        );

    let body = match state.data.page.as_str() {
        "search" => search_page(state, view, cx),
        "browse" => browse_page(state, cx),
        "chart" => chart_page(state, cx),
        "library" => library_page(state, cx),
        "cloud" => cloud_page(state, cx),
        "history" => history_page(state, cx),
        "detail" => detail_page(state, cx),
        "local" => local_view(state, cx),
        "settings" => settings_page(state, view, cx),
        _ => foryou_page(state, cx),
    };

    // The local page must NOT go through the `page-scroll` wrapper:
    // `v_virtual_list` is itself a scroll container and collapses to zero
    // height when nested inside another scrollable element.
    let body_wrap = if state.data.page == "local" {
        div()
            .id("page-local")
            .flex_1()
            .min_h(px(0.))
            .px_6()
            .pb_6()
            .child(body)
    } else {
        div()
            .id("page-scroll")
            .flex_1()
            .overflow_y_scroll()
            .px_6()
            .pb_6()
            .child(body)
    };

    div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(header)
        .child(body_wrap)
        .into_any_element()
}

fn page_title(state: &AppState, cx: &Context<RootView>) -> gpui_kit::AnyElement {
    let locale = &state.locale;
    let key = match state.data.page.as_str() {
        "search" => "nav.search",
        "browse" => "nav.browse",
        "chart" => "nav.chart",
        "library" => "nav.library",
        "cloud" => "nav.cloud",
        "history" => "nav.history",
        "detail" => "nav.library",
        "local" => "nav.local",
        "settings" => "nav.settings",
        _ => "nav.foryou",
    };
    div()
        .text_xl()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .child(tr(locale, key))
        .into_any_element()
}

fn foryou_page(state: &AppState, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    let locale = &state.locale;
    let mut column = div().flex_col().gap_6();
    column = column.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(tr(locale, "foryou.subtitle")),
    );

    column = column.child(
        div()
            .flex_col()
            .child(section_header(tr(locale, "section.recommend"), None, cx))
            .when(state.data.home_playlists.is_empty(), |this| {
                this.child(placeholder_line(tr(locale, "loading.playlists"), cx))
            })
            .child(playlist_grid(&state.data.home_playlists, state, cx)),
    );

    column = column.child(
        div()
            .flex_col()
            .child(section_header(
                tr(locale, "section.newmusic"),
                Some((tr(locale, "action.playall"), Command::PlayAll)),
                cx,
            ))
            .when(state.data.home_songs.is_empty(), |this| {
                this.child(placeholder_line(tr(locale, "loading.songs"), cx))
            }),
    );
    for (index, track) in state.data.home_songs.iter().enumerate() {
        column = column.child(track_row(
            "homeSongs",
            track,
            index,
            state.data.liked.contains(&track.id),
            state,
            cx,
        ));
    }
    column.into_any_element()
}

fn search_page(
    state: &AppState,
    view: &RootView,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    let locale = &state.locale;
    let active = SEARCH_TABS
        .iter()
        .position(|(tab, _)| *tab == state.data.search_tab)
        .unwrap_or(0);

    let mut tabs = TabBar::new("search-tabs");
    for (tab, label_key) in SEARCH_TABS {
        let command = Command::SearchTab((*tab).to_string());
        tabs = tabs.child(
            Tab::new()
                .label(tr(locale, label_key))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(command.clone(), cx);
                })),
        );
    }
    tabs = tabs.selected_index(active);

    let mut column = div()
        .flex_col()
        .gap_4()
        .child(Input::new(&view.search_input).cleanable(true).h(px(40.)))
        .child(tabs);

    if state.data.search_keyword.is_empty() {
        return column
            .child(placeholder_line(tr(locale, "search.hint"), cx))
            .into_any_element();
    }

    match state.data.search_tab.as_str() {
        "playlist" => {
            column = column.child(playlist_grid(&state.data.search_playlists, state, cx));
        }
        "album" => {
            column = column.child(album_grid(&state.data.search_albums, state, cx));
        }
        "artist" => {
            column = column.child(artist_grid(&state.data.search_artists, state, cx));
        }
        "user" => {
            column = column.child(user_grid(&state.data.search_users, state, cx));
        }
        _ => {
            for (index, track) in state.data.search_songs.iter().enumerate() {
                column = column.child(track_row(
                    "searchSongs",
                    track,
                    index,
                    state.data.liked.contains(&track.id),
                    state,
                    cx,
                ));
            }
        }
    }
    column.into_any_element()
}

fn browse_page(state: &AppState, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    div()
        .flex_col()
        .child(section_header(
            tr(&state.locale, "section.discover"),
            None,
            cx,
        ))
        .child(playlist_grid(&state.data.browse_playlists, state, cx))
        .into_any_element()
}

fn chart_page(state: &AppState, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    div()
        .flex_col()
        .child(section_header(
            tr(&state.locale, "section.charts"),
            None,
            cx,
        ))
        .child(playlist_grid(&state.data.chart_playlists, state, cx))
        .into_any_element()
}

fn library_page(state: &AppState, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    let locale = &state.locale;
    let mut column = div()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pb_3()
                .child(section_header(tr(locale, "section.mine"), None, cx))
                .child(
                    div().flex().gap_2().child(
                        Button::new("library-self")
                            .icon(IconName::User)
                            .label(tr(locale, "nav.login"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send(Command::OpenSelf, cx);
                            })),
                    ),
                ),
        )
        .child(playlist_grid(&state.data.library_playlists, state, cx));
    if !state.data.logged_in {
        column = column.child(placeholder_line(tr(locale, "state.nologin"), cx));
    }
    column.into_any_element()
}

fn cloud_page(state: &AppState, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    let locale = &state.locale;
    let mut column = div().flex_col().child(section_header(
        tr(locale, "section.cloud"),
        Some((tr(locale, "action.refresh"), Command::Refresh)),
        cx,
    ));
    if state.data.cloud_songs.is_empty() {
        column = column.child(placeholder_line(tr(locale, "cloud.empty"), cx));
    }
    for (index, track) in state.data.cloud_songs.iter().enumerate() {
        column = column.child(track_row(
            "cloud",
            track,
            index,
            state.data.liked.contains(&track.id),
            state,
            cx,
        ));
    }
    column.into_any_element()
}

fn history_page(state: &AppState, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    let locale = &state.locale;
    let mut column = div().flex_col().child(section_header(
        tr(locale, "section.recent"),
        Some((tr(locale, "action.playall"), Command::PlayAll)),
        cx,
    ));
    if state.data.history_songs.is_empty() {
        column = column.child(placeholder_line(tr(locale, "history.empty"), cx));
    }
    for (index, track) in state.data.history_songs.iter().enumerate() {
        column = column.child(track_row(
            "history",
            track,
            index,
            state.data.liked.contains(&track.id),
            state,
            cx,
        ));
    }
    column.into_any_element()
}

fn detail_page(state: &AppState, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    let locale = &state.locale;
    let back_page = state
        .data
        .nav_stack
        .last()
        .cloned()
        .unwrap_or_else(|| "foryou".to_string());
    let back_command = Command::Navigate(back_page);

    let mut column = div().flex_col().gap_4().child(
        div().flex().items_center().child(
            Button::new("detail-back")
                .icon(IconName::ChevronLeft)
                .label(tr(locale, "nav.library"))
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(back_command.clone(), cx);
                })),
        ),
    );

    if let Some(detail) = &state.data.detail {
        column = column.child(
            div()
                .flex()
                .items_end()
                .gap_5()
                .child(cover_box(
                    &state.covers,
                    &detail.cover,
                    320,
                    168.0,
                    168.0,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xl()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child(detail.title.clone()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(detail.subtitle.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(detail.meta.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(detail.desc.clone()),
                        )
                        .child(
                            div().pt_2().child(
                                Button::new("detail-playall")
                                    .icon(IconName::Play)
                                    .label(tr(locale, "action.playall"))
                                    .primary()
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.send(Command::PlayAll, cx);
                                    })),
                            ),
                        ),
                ),
        );

        if !detail.tracks.is_empty() {
            for (index, track) in detail.tracks.iter().enumerate() {
                column = column.child(track_row(
                    "detail",
                    track,
                    index,
                    state.data.liked.contains(&track.id),
                    state,
                    cx,
                ));
            }
        } else if !detail.playlists.is_empty() {
            column = column.child(playlist_grid(&detail.playlists, state, cx));
        }
    } else {
        column = column.child(placeholder_line(tr(locale, "state.loading"), cx));
    }
    column.into_any_element()
}

fn settings_page(
    state: &AppState,
    view: &RootView,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    let locale = &state.locale;
    let theme = cx.theme();
    // Copy the palette entries needed below so the `cx.theme()` borrow ends
    // before `local_settings_section(state, view, cx)` takes `&mut cx`.
    let fg = theme.foreground;
    let muted_fg = theme.muted_foreground;
    let card = |title: &'static str| {
        div()
            .text_sm()
            .font_semibold()
            .text_color(fg)
            .pb_2()
            .child(tr(locale, title))
    };

    let mut column = div().flex_col().gap_6().max_w(px(720.));

    // Appearance: dark / light + locale.
    column = column.child(
        div()
            .flex_col()
            .gap_2()
            .child(card("settings.appearance"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("settings-theme")
                            .icon(if state.theme == "light" {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            })
                            .label(tr(
                                locale,
                                if state.theme == "light" {
                                    "settings.light"
                                } else {
                                    "settings.dark"
                                },
                            ))
                            .secondary()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send(Command::ToggleTheme, cx);
                            })),
                    )
                    .child(
                        Button::new("settings-locale")
                            .label(if locale == "en-US" {
                                "中文"
                            } else {
                                "English"
                            })
                            .secondary()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let next = if this.snapshot.locale == "en-US" {
                                    "zh-CN"
                                } else {
                                    "en-US"
                                };
                                this.send(Command::SetLocale(next.to_string()), cx);
                            })),
                    ),
            ),
    );

    // Online quality.
    let quality_keys = [
        "quality.standard",
        "quality.higher",
        "quality.lossless",
        "quality.hires",
        "quality.spatial",
        "quality.surround",
        "quality.master",
    ];
    let mut qualities = div().flex().flex_wrap().gap_2();
    for (index, key) in quality_keys.iter().enumerate() {
        let selected = state.quality == index as i32;
        qualities = qualities.child(
            Button::new(ElementId::named_usize("quality", index))
                .label(tr(locale, key))
                .when(selected, |b| b.primary())
                .when(!selected, |b| b.secondary())
                .xsmall()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(Command::SetQuality(index as i32), cx);
                })),
        );
    }
    column = column.child(
        div()
            .flex_col()
            .gap_2()
            .child(card("settings.quality"))
            .child(qualities),
    );

    // Repeat mode.
    let repeat_modes = [
        RepeatMode::Sequential,
        RepeatMode::RepeatAll,
        RepeatMode::RepeatOne,
        RepeatMode::Shuffle,
    ];
    let repeat_icon = |mode: RepeatMode| match mode {
        RepeatMode::Sequential => IconName::RepeatOff,
        RepeatMode::RepeatAll => IconName::Repeat,
        RepeatMode::RepeatOne => IconName::Repeat1,
        RepeatMode::Shuffle => IconName::Shuffle,
    };
    let mut repeats = div().flex().flex_wrap().gap_2();
    for (mode_index, mode) in repeat_modes.iter().copied().enumerate() {
        let selected = state.repeat == mode.as_str();
        let value = mode.as_str().to_string();
        repeats = repeats.child(
            Button::new(ElementId::named_usize("repeat", mode_index))
                .icon(repeat_icon(mode))
                .label(tr(locale, mode.label()))
                .when(selected, |b| b.primary())
                .when(!selected, |b| b.secondary())
                .xsmall()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(Command::SetRepeat(value.clone()), cx);
                })),
        );
    }
    column = column.child(
        div()
            .flex_col()
            .gap_2()
            .child(card("settings.mode"))
            .child(repeats),
    );

    // Local music (increment PRD-LOCAL): folders, add/remove, scan.
    column = column.child(local_settings_section(state, view, cx));

    // Account.
    let mut account =
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(muted_fg)
                    .child(if state.data.logged_in {
                        state
                            .data
                            .user
                            .as_ref()
                            .map(|u| u.name.clone())
                            .unwrap_or_else(|| tr(locale, "settings.notLoggedIn").to_string())
                    } else {
                        tr(locale, "settings.notLoggedIn").to_string()
                    }),
            );
    if state.data.logged_in {
        account = account.child(
            Button::new("settings-logout")
                .icon(IconName::LogOut)
                .label(tr(locale, "action.logout"))
                .secondary()
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.send(Command::Logout, cx);
                })),
        );
    } else {
        account = account.child(
            Button::new("settings-login")
                .icon(IconName::QrCode)
                .label(tr(locale, "nav.login"))
                .primary()
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.send(Command::LoginQr, cx);
                })),
        );
    }
    column = column.child(
        div()
            .flex_col()
            .gap_2()
            .child(card("settings.account"))
            .child(account),
    );

    column = column.child(
        div()
            .flex_col()
            .gap_2()
            .child(card("settings.about"))
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(tr(locale, "about.reference")),
            )
            .child(icon_button(
                "settings-refresh",
                IconName::RefreshCw,
                tr(locale, "action.refresh"),
                Command::Refresh,
                cx,
            )),
    );

    column.into_any_element()
}
