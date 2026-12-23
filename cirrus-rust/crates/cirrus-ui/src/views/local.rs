//! Local music page and the Settings "Local Music" section.
//!
//! Function-style views matching the existing `fn xxx(state, cx)` convention.
//! The track list uses `v_virtual_list` (gpui-kit 1.1) with its three hard
//! constraints: the bound entity must be a `Render` view (`RootView`), row
//! heights are pre-built into `Rc<Vec<Size<Pixels>>>`, and the row callback is
//! a `Fn` that reads from `&mut RootView`'s `self.snapshot`.

use std::rc::Rc;

use cirrus_app::local_library::LocalTrack;
use cirrus_app::{AppState, Command, QueueKind, ScanPhase};
use gpui_kit::component::StyledExt;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        input::Input,
        v_virtual_list, ActiveTheme, Icon, Sizable,
    },
    div, px, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Size, StatefulInteractiveElement, Styled,
};

use crate::i18n::tr;
use crate::root::RootView;
use crate::views::common::{format_duration_or_placeholder, placeholder_line};

/// Fixed row height driving the virtual-list size table.
const LOCAL_ROW_HEIGHT: f32 = 44.0;

/// The Local Music page: header (title · count · Play All · Scan Now),
/// limit-hit warning, empty/scanning states and the virtualized track list.
pub fn local_view(state: &AppState, cx: &mut Context<RootView>) -> gpui_kit::AnyElement {
    let theme = cx.theme();
    let locale = &state.locale;
    let scanning = state.data.scan_phase == ScanPhase::Running;
    let tracks = &state.data.local_tracks;

    let mut column = div().flex().flex_col().h_full().gap_3();

    // Header: title · count, plus Play All / Scan Now.
    column = column.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child(tr(locale, "local.title")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} {}", tracks.len(), tr(locale, "unit.tracks"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("local-playall")
                            .icon(IconName::Play)
                            .label(tr(locale, "local.playall"))
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send(Command::PlayAllLocal, cx);
                            })),
                    )
                    .child(
                        Button::new("local-scan")
                            .icon(IconName::RefreshCw)
                            .label(tr(locale, "local.scan"))
                            .secondary()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send(Command::ScanLocal, cx);
                            })),
                    ),
            ),
    );

    // Q-L6: the scan stopped at the 20 000-file cap.
    if state.data.scan_phase == ScanPhase::LimitHit {
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(14.))
                        .text_color(theme.muted_foreground),
                )
                .child(tr(locale, "local.limit_hit")),
        );
    }

    if scanning {
        column = column.child(placeholder_line(tr(locale, "local.scanning"), cx));
    } else if tracks.is_empty() {
        column = column.child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    Icon::new(IconName::FolderOpen)
                        .size(px(32.))
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(tr(locale, "local.empty")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(locale, "local.empty_hint")),
                ),
        );
    } else {
        let view_entity = cx.entity();
        let row_sizes: Rc<Vec<Size<Pixels>>> = Rc::new(
            tracks
                .iter()
                .map(|_| Size {
                    width: px(0.),
                    height: px(LOCAL_ROW_HEIGHT),
                })
                .collect(),
        );
        column = column.child(div().flex_1().min_h(px(0.)).child(v_virtual_list(
            view_entity,
            "local-list",
            row_sizes,
            |root, range, _window, cx| {
                range
                    .filter_map(|index| {
                        root.snapshot
                            .data
                            .local_tracks
                            .get(index)
                            .map(|track| local_row(index, track, root, cx))
                    })
                    .collect::<Vec<_>>()
            },
        )));
    }

    column.into_any_element()
}

/// One row of the virtualized local track list (index-derived data, path
/// derived `ElementId`, trailing "Enqueue" button as the `EnqueueLocal` entry).
fn local_row(
    index: usize,
    track: &LocalTrack,
    root: &RootView,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    let theme = cx.theme();
    let locale = &root.snapshot.locale;
    let is_current = root.snapshot.data.queue_kind == QueueKind::Local
        && root.snapshot.data.local_index == index as i64;
    let play_command = Command::PlayLocal { index };
    let enqueue_command = Command::EnqueueLocal { index };
    // ElementId derived from the unique local path (architecture §7).
    let row_id = ElementId::from(SharedString::from(format!("local-row:{}", track.path)));

    div()
        .id(row_id)
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .rounded(theme.radius)
        .bg(if is_current {
            theme.list_active
        } else {
            theme.transparent
        })
        .hover(|style| style.bg(theme.list_hover))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| this.send(play_command.clone(), cx)))
        .child(
            div()
                .w(px(24.))
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(format!("{:02}", index + 1)),
        )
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
                        .text_color(if is_current {
                            theme.primary
                        } else {
                            theme.foreground
                        })
                        .child(track.display_title().to_string()),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(track.display_artist().to_string()),
                ),
        )
        .child(
            div()
                .w(px(56.))
                .text_right()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format_duration_or_placeholder(track.duration_ms)),
        )
        .child(
            Button::new(("local-enqueue", index))
                .icon(IconName::ListPlus)
                .tooltip(tr(locale, "local.enqueue"))
                .ghost()
                .xsmall()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(enqueue_command.clone(), cx);
                })),
        )
        .into_any_element()
}

/// Settings "Local Music" section: configured directory rows with Remove
/// buttons, a manual path `Input` with Add, and a Scan Now shortcut.
pub fn local_settings_section(
    state: &AppState,
    view: &RootView,
    cx: &mut Context<RootView>,
) -> gpui_kit::AnyElement {
    let theme = cx.theme();
    let locale = &state.locale;

    let mut column = div().flex_col().gap_2().child(
        div()
            .text_sm()
            .font_semibold()
            .text_color(theme.foreground)
            .child(tr(locale, "local.settings.title")),
    );

    if state.local_dirs.is_empty() {
        column = column.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(locale, "local.settings.dirs_empty")),
        );
    }
    for (index, dir) in state.local_dirs.iter().enumerate() {
        let path_text = dir.display().to_string();
        let command = Command::RemoveLocalDir { index };
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(IconName::FolderOpen)
                        .size(px(14.))
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(path_text),
                )
                .child(
                    Button::new(("local-dir-remove", index))
                        .label(tr(locale, "local.settings.remove"))
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send(command.clone(), cx);
                        })),
                ),
        );
    }

    // No native folder picker confirmed in gpui-kit 1.1 (LR2): manual path
    // entry via `Input`, validated by `Core::add_local_dir`.
    column = column.child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&view.local_dir_input).h(px(36.))),
            )
            .child(
                Button::new("local-dir-add")
                    .label(tr(locale, "local.settings.add"))
                    .secondary()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        let path = this.local_dir_input.read(cx).value().to_string();
                        this.send(Command::AddLocalDir { path }, cx);
                    })),
            )
            .child(
                Button::new("settings-local-scan")
                    .label(tr(locale, "local.scan"))
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send(Command::ScanLocal, cx);
                    })),
            ),
    );

    column = column.child(
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr(locale, "local.settings.path_hint")),
    );

    column.into_any_element()
}
