//! Standalone About window: logo, version and build provenance.

use chrono::{DateTime, Local};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, Theme, TitleBar, h_flex, v_flex};
use gpui_kit::*;

use crate::app_menu::APP_NAME;
use crate::assets::APP_ICON_PATH;

/// Tracks the open About window so repeated menu clicks focus it instead of
/// opening another copy.
struct AboutWindowHandle(AnyWindowHandle);

impl Global for AboutWindowHandle {}

/// Open the About window, or bring the existing one to the front.
pub(crate) fn open_about_window(cx: &mut App) {
    if let Some(handle) = cx
        .try_global::<AboutWindowHandle>()
        .map(|registry| registry.0)
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }

    let title = format!("关于{APP_NAME}");
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(360.), px(340.)), cx)),
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("io.github.kkoshin.miao".into()),
        ..TitleBar::window_options()
    };

    let result = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(&title);
        window.activate_window();
        cx.new(|_| AboutWindow)
    });

    match result {
        Ok((handle, _)) => cx.set_global(AboutWindowHandle(handle)),
        Err(error) => tracing::warn!("could not open the About window: {error:#}"),
    }
}

struct AboutWindow;

impl Render for AboutWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                TitleBar::new()
                    .h(px(34.))
                    .bg(theme.title_bar)
                    .border_b_1()
                    .border_color(theme.title_bar_border)
                    .child(
                        h_flex().h_full().w_full().px_3().items_center().child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(format!("关于{APP_NAME}")),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .p_6()
                    .child(img(APP_ICON_PATH).w(px(88.)).h(px(88.)).flex_shrink_0())
                    .child(
                        v_flex()
                            .items_center()
                            .gap_1()
                            .child(div().text_xl().font_semibold().child(APP_NAME))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("版本 {}", env!("CARGO_PKG_VERSION"))),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground.opacity(0.75))
                                    .child("macOS 代理客户端 · 内置 meow 内核"),
                            ),
                    )
                    .child(facts(&theme)),
            )
    }
}

fn facts(theme: &Theme) -> AnyElement {
    let mut rows = v_flex()
        .w(px(220.))
        .gap_1()
        .pt_2()
        .border_t_1()
        .border_color(theme.border.opacity(0.35));
    if let Some(build_time) = build_time() {
        rows = rows.child(fact_row(theme, "构建", build_time));
    }
    if let Some(commit) = git_commit() {
        rows = rows.child(fact_row(theme, "提交", commit.to_string()));
    }
    rows.into_any_element()
}

fn fact_row(theme: &Theme, label: &'static str, value: String) -> AnyElement {
    h_flex()
        .gap_3()
        .items_baseline()
        .child(
            div()
                .w(px(32.))
                .flex_shrink_0()
                .text_xs()
                .text_color(theme.muted_foreground.opacity(0.7))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_family(theme.mono_font_family.clone())
                .text_color(theme.foreground.opacity(0.85))
                .child(value),
        )
        .into_any_element()
}

/// The build time recorded by `build.rs`, formatted in local time.
fn build_time() -> Option<String> {
    let seconds: u64 = option_env!("MIAO_BUILD_UNIX")?.parse().ok()?;
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
    Some(
        DateTime::<Local>::from(stamp)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    )
}

/// The git commit recorded by `build.rs`; absent outside a git checkout.
fn git_commit() -> Option<&'static str> {
    option_env!("MIAO_GIT_COMMIT").filter(|hash| !hash.is_empty())
}
