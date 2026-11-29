//! Bottom status bar: connection, exit node, live traffic and kernel info.

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, status_bar::StatusBar};
use gpui_kit::*;
use meow_core::{format_bytes, format_speed, relative_time};

use crate::app::MeowApp;
use crate::format::{mode_label, region_label};
use crate::ui::common::status_dot;
use crate::ui::common::{latency_pill, small_divider};

impl MeowApp {
    pub(crate) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let status_color = self.status_color(cx);
        let chain = self.model.primary_chain();
        let leaf = chain.last().cloned();
        let leaf_latency = leaf
            .as_deref()
            .and_then(|name| self.model.latency_for(name));
        let pending = self.model.pending_switch.is_some();

        let mut left = h_flex()
            .gap_2()
            .items_center()
            .child(status_dot(status_color, 6.0))
            .child(self.connection_label())
            .child(small_divider(theme));

        if let Some(leaf) = leaf {
            left = left
                .child(
                    div()
                        .text_color(theme.muted_foreground.opacity(0.7))
                        .child("出口"),
                )
                .child(
                    div()
                        .flex_1()
                        .max_w(px(320.))
                        .min_w_0()
                        .truncate()
                        .text_color(theme.foreground.opacity(0.85))
                        .child(region_label(&leaf)),
                )
                .child(latency_pill(leaf_latency, false, theme));
        } else {
            left = left.child("等待数据");
        }

        if pending {
            left = left.child(div().text_color(theme.primary).child("切换中…"));
        }

        let mut right = h_flex().gap_3().items_center();

        if self.model.traffic.available {
            right = right
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            Icon::new(IconName::ArrowDown)
                                .size_3()
                                .text_color(theme.primary),
                        )
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_color(theme.foreground.opacity(0.8))
                                .child(format_speed(self.model.traffic.down_speed)),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            Icon::new(IconName::ArrowUp)
                                .size_3()
                                .text_color(theme.green),
                        )
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_color(theme.foreground.opacity(0.8))
                                .child(format_speed(self.model.traffic.up_speed)),
                        ),
                )
                .child(small_divider(theme))
                .child(
                    div()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground.opacity(0.75))
                        .child(format!(
                            "本次 ↓ {} ↑ {}",
                            format_bytes(self.model.traffic.down_total),
                            format_bytes(self.model.traffic.up_total)
                        )),
                )
                .child(small_divider(theme));
        }

        right = right
            .child(div().child(self.mode_label()))
            .child(small_divider(theme))
            .child(div().child(mode_label(self.model.mode())))
            .child(small_divider(theme))
            .child(div().child(match self.model.version() {
                Some(version) => format!("meow {version}"),
                None => self.mode_label().to_string(),
            }))
            .child(small_divider(theme))
            .child(
                div()
                    .font_family(theme.mono_font_family.clone())
                    .child(if self.fetching {
                        "刷新中…".to_string()
                    } else {
                        match self.model.last_updated {
                            Some(updated) => relative_time(updated.elapsed().unwrap_or_default()),
                            None => "—".to_string(),
                        }
                    }),
            );

        StatusBar::new().h(px(28.)).px_3().left(left).right(right)
    }
}
