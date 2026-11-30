//! Custom title bar: connection state and settings entry point.

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _, TitleBar, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::MiaoApp;
use crate::ui::common::status_dot;

impl MiaoApp {
    pub(crate) fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let status_color = self.status_color(cx);

        TitleBar::new()
            .h(px(34.))
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.title_bar_border)
            .child(
                h_flex()
                    .h_full()
                    .w_full()
                    .px_3()
                    .gap_3()
                    .items_center()
                    .text_color(theme.foreground)
                    .child(div().flex_1())
                    .when(!self.showing_onboarding(), |this| {
                        this.child(
                            h_flex()
                                .id("connection-status")
                                .h_6()
                                .px_2()
                                .gap_2()
                                .items_center()
                                .rounded_full()
                                .border_1()
                                .border_color(status_color.opacity(0.25))
                                .bg(status_color.opacity(0.1))
                                // The status dialog is only actionable while
                                // connected, so only then does the pill react.
                                .when(self.model.connected, |this| {
                                    this.cursor_pointer()
                                        .hover(move |this| this.bg(status_color.opacity(0.18)))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_connection_dialog(window, cx);
                                        }))
                                })
                                .child(status_dot(status_color, 6.0))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(status_color)
                                        .child(self.connection_label()),
                                ),
                        )
                    })
                    .when(self.settings_available(), |this| {
                        this.child(
                            Button::new("service")
                                .ghost()
                                .small()
                                .icon(IconName::Settings)
                                .tooltip("设置")
                                .accessibility_label("设置")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings(window, cx);
                                })),
                        )
                    }),
            )
    }

    /// Explain the current connection and, when the managed proxy is running,
    /// offer to stop it from the status dialog.
    pub(crate) fn open_connection_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let status_color = self.status_color(cx);
        let label = self.connection_label().to_string();
        let mode = self.mode_label().to_string();
        let api = self.client.base_url().to_string();
        let chain = self.model.primary_chain();
        let exit = if chain.is_empty() {
            "尚未选择节点".to_string()
        } else {
            chain.join(" → ")
        };
        let version = self
            .model
            .version()
            .map(str::to_string)
            .unwrap_or_else(|| "未知".to_string());
        let can_stop = self.can_stop_proxy() && !self.setup_busy;
        let app = cx.entity();

        window.open_alert_dialog(cx, move |alert, _window, cx| {
            let theme = cx.theme();
            let row = |name: &'static str, value: String| {
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.muted_foreground.opacity(0.7))
                            .child(name),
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
            };

            let mut details = v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(status_dot(status_color, 7.0))
                        .child(div().text_sm().font_medium().child(label.clone())),
                )
                .child(
                    v_flex()
                        .mt_1()
                        .gap_1()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border.opacity(0.35))
                        .child(row("模式", mode.clone()))
                        .child(row("出口", exit.clone()))
                        .child(row("版本", version.clone()))
                        .child(row("API", api.clone())),
                );

            if can_stop {
                details = details.child(
                    div()
                        .mt_1()
                        .text_xs()
                        .line_height(relative(1.5))
                        .text_color(theme.muted_foreground.opacity(0.8))
                        .child("断开连接会停止内置内核并撤销 TUN 接管，所有 App 恢复直连；下次开启需要管理员授权。"),
                );
            }

            let app = app.clone();
            alert
                .title("连接状态")
                .description(details)
                .width(px(430.))
                .show_cancel(can_stop)
                .cancel_text("取消")
                .ok_text(if can_stop { "断开连接" } else { "关闭" })
                .ok_variant(if can_stop {
                    ButtonVariant::Danger
                } else {
                    ButtonVariant::Primary
                })
                .on_ok(move |_, window, cx| {
                    if can_stop {
                        app.update(cx, |app, cx| app.stop_managed(window, cx));
                    }
                    true
                })
        });
    }
}
