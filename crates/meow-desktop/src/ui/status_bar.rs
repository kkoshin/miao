//! Bottom status bar: exit node, live traffic and kernel info.

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, StyledExt as _, h_flex, hover_card::HoverCard,
    status_bar::StatusBar, v_flex,
};
use gpui_kit::*;
use meow_core::{format_speed, relative_time};
use meow_service::ConnectionMode;

use crate::app::MeowApp;
use crate::format::{mode_label, region_label};
use crate::ui::common::{latency_pill, small_divider};

impl MeowApp {
    pub(crate) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let chain = self.model.primary_chain();
        let leaf = chain.last().cloned();
        let leaf_latency = leaf
            .as_deref()
            .and_then(|name| self.model.latency_for(name));
        let pending = self.model.pending_switch.is_some();
        let refresh_label = if self.fetching {
            "刷新中…".to_string()
        } else {
            match self.model.last_updated {
                Some(updated) => relative_time(updated.elapsed().unwrap_or_default()),
                None => "—".to_string(),
            }
        };

        let mut left = h_flex().gap_2().items_center();

        if let Some(leaf) = leaf {
            left = left
                .child(
                    div()
                        .flex_1()
                        .max_w(px(320.))
                        .min_w_0()
                        .truncate()
                        .text_color(theme.foreground.opacity(0.85))
                        .child(region_label(&leaf)),
                )
                .child(latency_pill(leaf_latency, false, theme))
                .child(
                    div()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground.opacity(0.65))
                        .child(refresh_label),
                );
        } else {
            left = left.child("等待数据");
        }

        if pending {
            left = left.child(div().text_color(theme.primary).child("切换中…"));
        }

        let (mode_title, mode_desc) = match self.mode {
            ConnectionMode::Managed => (
                "代理 · 内置内核",
                "由 meow-desktop 安装并管理内置 meow 内核；订阅、系统代理和内核更新都在应用内完成。",
            ),
            ConnectionMode::External => (
                "外部 · 开发模式",
                "连接外部 meow API，仅用于开发调试；本应用不会安装或管理系统内核。",
            ),
        };
        let mode_help = HoverCard::new("connection-mode-help")
            .anchor(Anchor::TopRight)
            .open_delay(std::time::Duration::from_millis(250))
            .trigger(div().child(self.mode_label()))
            .content(move |_, _, cx| {
                let theme = cx.theme();
                v_flex()
                    .gap_1()
                    .max_w(px(300.))
                    .child(div().text_sm().font_medium().child(mode_title))
                    .child(
                        div()
                            .text_xs()
                            .line_height(relative(1.5))
                            .text_color(theme.muted_foreground)
                            .child(mode_desc),
                    )
            });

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
                .child(small_divider(theme));
        }

        right = right.child(mode_help);

        // Rule mode is the default; only surface the mode when it changes.
        if self.model.mode() != Some("rule") {
            right = right
                .child(small_divider(theme))
                .child(div().child(mode_label(self.model.mode())));
        }

        right = right
            .child(small_divider(theme))
            .child(div().child(match self.model.version() {
                Some(version) => format!("meow {version}"),
                None => self.mode_label().to_string(),
            }));

        StatusBar::new().h(px(28.)).px_3().left(left).right(right)
    }
}
