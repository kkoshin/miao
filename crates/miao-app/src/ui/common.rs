//! Small visual primitives shared by the shell views.

use gpui_kit::component::{Icon, IconName, Sizable as _, Theme, spinner::Spinner};
use gpui_kit::*;

pub fn status_dot(color: Hsla, size: f32) -> AnyElement {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded_full()
        .bg(color)
        .into_any_element()
}

pub fn latency_color(latency: Option<u32>, theme: &Theme) -> Hsla {
    match latency {
        Some(ms) if ms < 150 => theme.green,
        Some(ms) if ms < 400 => theme.yellow,
        Some(_ms) => theme.red,
        None => theme.muted_foreground,
    }
}

pub fn latency_pill(latency: Option<u32>, testing: bool, theme: &Theme) -> AnyElement {
    if testing && latency.is_none() {
        return div()
            .min_w(px(62.))
            .flex()
            .items_center()
            .justify_center()
            .child(Spinner::new().small().color(theme.primary))
            .into_any_element();
    }

    let color = latency_color(latency, theme);
    let label = latency
        .map(|ms| format!("{ms} ms"))
        .unwrap_or_else(|| "—".to_string());

    div()
        .min_w(px(62.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .px_2()
        .py(px(2.))
        .rounded(px(4.))
        .bg(color.opacity(if latency.is_some() { 0.12 } else { 0.06 }))
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .text_color(color.opacity(if latency.is_some() { 1.0 } else { 0.7 }))
        .child(label)
        .into_any_element()
}

pub fn small_divider(theme: &Theme) -> AnyElement {
    div()
        .w(px(1.))
        .h_3()
        .flex_shrink_0()
        .bg(theme.border.opacity(0.55))
        .into_any_element()
}

pub fn chain_chip(label: String, leaf: bool, theme: &Theme) -> AnyElement {
    div()
        .px_2()
        .py(px(1.))
        .rounded(px(4.))
        .bg(if leaf {
            theme.primary.opacity(0.14)
        } else {
            theme.background.opacity(0.55)
        })
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .text_color(if leaf {
            theme.primary
        } else {
            theme.foreground.opacity(0.85)
        })
        .child(label)
        .into_any_element()
}

pub fn chain_arrow(theme: &Theme) -> AnyElement {
    Icon::new(IconName::ChevronRight)
        .size_3()
        .text_color(theme.muted_foreground.opacity(0.5))
        .into_any_element()
}
