//! Collapsible sidebar (232 px expanded / 64 px collapsed, physical px).

use cirrus_app::{AppState, Command};
use gpui_kit::component::StyledExt;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        ActiveTheme, Icon, Sizable,
    },
    div, px, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::i18n::tr;
use crate::root::RootView;
use crate::views::common::cover_box;

const EXPANDED_WIDTH: f32 = 232.0;
const COLLAPSED_WIDTH: f32 = 64.0;

struct NavItem {
    page: &'static str,
    label_key: &'static str,
    icon: IconName,
}

const NAV_ITEMS: &[NavItem] = &[
    NavItem {
        page: "foryou",
        label_key: "nav.foryou",
        icon: IconName::House,
    },
    NavItem {
        page: "search",
        label_key: "nav.search",
        icon: IconName::Search,
    },
    NavItem {
        page: "browse",
        label_key: "nav.browse",
        icon: IconName::Compass,
    },
    NavItem {
        page: "chart",
        label_key: "nav.chart",
        icon: IconName::ChartBarBig,
    },
    NavItem {
        page: "library",
        label_key: "nav.library",
        icon: IconName::LibraryBig,
    },
    NavItem {
        page: "cloud",
        label_key: "nav.cloud",
        icon: IconName::Cloud,
    },
    NavItem {
        page: "history",
        label_key: "nav.history",
        icon: IconName::Clock3,
    },
    NavItem {
        page: "local",
        label_key: "nav.local",
        icon: IconName::FolderOpen,
    },
    NavItem {
        page: "settings",
        label_key: "nav.settings",
        icon: IconName::Settings2,
    },
];

/// Renders the 232/64 two-state navigation rail.
pub fn sidebar(state: &AppState, collapsed: bool, cx: &mut Context<RootView>) -> impl IntoElement {
    let width = if collapsed {
        COLLAPSED_WIDTH
    } else {
        EXPANDED_WIDTH
    };
    let theme = cx.theme();
    let locale = &state.locale;

    let mut column = div()
        .w(px(width))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .bg(theme.sidebar)
        .border_r(px(1.))
        .border_color(theme.sidebar_border)
        .px_2()
        .py_3()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_2()
                .h(px(36.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::Disc3)
                                .size(px(20.))
                                .text_color(theme.primary),
                        )
                        .when(!collapsed, |this| {
                            this.child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .text_color(theme.sidebar_foreground)
                                    .child(tr(locale, "app.name")),
                            )
                        }),
                ),
        );

    for (nav_index, item) in NAV_ITEMS.iter().enumerate() {
        let active = state.data.page == item.page;
        let label = tr(locale, item.label_key);
        let command = Command::Navigate(item.page.to_string());
        let row = div()
            .id(ElementId::named_usize("nav", nav_index))
            .flex()
            .items_center()
            .gap_3()
            .h(px(40.))
            .px_3()
            .rounded(theme.radius)
            .bg(if active {
                theme.sidebar_accent
            } else {
                theme.transparent
            })
            .text_color(if active {
                theme.sidebar_accent_foreground
            } else {
                theme.sidebar_foreground
            })
            .hover(|style| style.bg(theme.sidebar_primary))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.send(command.clone(), cx)))
            .child(Icon::new(item.icon).size(px(18.)).text_color(if active {
                theme.sidebar_accent_foreground
            } else {
                theme.sidebar_foreground
            }))
            .when(!collapsed, |this| {
                this.child(div().truncate().text_sm().child(label))
            });
        column = column.child(row);
    }

    column = column.child(div().flex_1()).child(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_1()
            .pb_2()
            .child(if let Some(user) = &state.data.user {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(cover_box(&state.covers, &user.avatar, 96, 32.0, 32.0, cx))
                    .when(!collapsed, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_sm()
                                .text_color(theme.sidebar_foreground)
                                .child(user.name.clone()),
                        )
                    })
                    .into_any_element()
            } else {
                Button::new("nav-login")
                    .icon(IconName::QrCode)
                    .label(tr(locale, "nav.login"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send(Command::LoginQr, cx);
                    }))
                    .into_any_element()
            })
            .child(
                div().flex().items_center().gap_1().child(
                    Button::new("nav-collapse")
                        .icon(if collapsed {
                            IconName::PanelLeftOpen
                        } else {
                            IconName::PanelLeftClose
                        })
                        .tooltip(tr(locale, "action.switch"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_collapsed = !this.sidebar_collapsed;
                            cx.notify();
                        })),
                ),
            ),
    );

    column.into_any_element()
}
