//! QR-code login modal (PNG bytes rendered via `img` byte source).

use cirrus_app::{AppState, Command};
use gpui_kit::component::StyledExt;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        ActiveTheme, Sizable,
    },
    div, img, px, Context, IntoElement, ObjectFit, ParentElement, Styled, StyledImage,
};

use crate::i18n::tr;
use crate::root::RootView;

/// Renders the login overlay when `state.login_open` is true.
pub fn login_modal(
    state: &AppState,
    dismissed: bool,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    if !state.login_open || dismissed {
        return div().into_any_element();
    }
    let theme = cx.theme();
    let locale = &state.locale;
    let qr_command = Command::LoginQr;

    let mut body = div().flex().flex_col().items_center().gap_3().child(
        div()
            .text_lg()
            .font_semibold()
            .text_color(theme.foreground)
            .child(tr(locale, "login.title")),
    );

    if let Some(source) = crate::assets::image_source(&state.qr_png) {
        body = body.child(
            div()
                .w(px(232.))
                .h(px(232.))
                .rounded(theme.radius_lg)
                .bg(theme.background)
                .overflow_hidden()
                .child(img(source).size_full().object_fit(ObjectFit::Contain)),
        );
    } else {
        body = body.child(
            div()
                .w(px(232.))
                .h(px(232.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius_lg)
                .bg(theme.secondary)
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(tr(locale, "state.loading")),
        );
    }

    body = body
        .child(div().text_sm().text_color(theme.muted_foreground).child(
            if state.qr_status.is_empty() {
                tr(locale, "login.scan").to_string()
            } else {
                state.qr_status.clone()
            },
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Button::new("login-refresh")
                        .icon(IconName::RefreshCw)
                        .label(tr(locale, "login.refresh"))
                        .secondary()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send(qr_command.clone(), cx);
                        })),
                )
                .child(
                    Button::new("login-close")
                        .label(tr(locale, "login.later"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.login_dismissed = true;
                            cx.notify();
                        })),
                ),
        );

    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.overlay)
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .p_6()
                .rounded(theme.radius_lg)
                .bg(theme.popover)
                .border_1()
                .border_color(theme.border)
                .child(body),
        )
        .into_any_element()
}
