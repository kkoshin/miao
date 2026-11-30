//! First-run and stopped-proxy state shown in the main window. Full service,
//! subscription and rule management lives in the standalone settings window.

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use miao_service::ServiceState;

use crate::app::MiaoApp;

impl MiaoApp {
    pub(crate) fn render_onboarding(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .overflow_y_scrollbar()
            .p_8()
            .child(self.render_welcome_card(cx))
            .into_any_element()
    }

    fn render_welcome_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let state = &self.service_state;
        let managed_installed = self.service.managed_installed();
        let error = self
            .setup_error
            .clone()
            .or_else(|| match &self.service_state {
                ServiceState::ManagedRunning { .. } | ServiceState::External { .. } => {
                    self.model.last_error.clone()
                }
                _ => None,
            });

        let (icon, title, tone) = match state {
            ServiceState::Checking => (IconName::HardDrive, "正在检查", theme.muted_foreground),
            ServiceState::External { .. } => (IconName::Network, "外部服务", theme.success),
            ServiceState::ManagedRunning { .. } => {
                (IconName::HardDrive, "代理已开启", theme.success)
            }
            ServiceState::ManagedStopped { .. } => {
                (IconName::TriangleAlert, "代理未开启", theme.warning)
            }
            ServiceState::NotInstalled => (IconName::HardDrive, "开始使用", theme.primary),
            ServiceState::Failed { .. } => (IconName::TriangleAlert, "检查失败", theme.danger),
        };

        let summary = self.service_summary();
        let has_summary = !summary.is_empty();

        v_flex()
            .w_full()
            .max_w(px(560.))
            .gap_4()
            .p_6()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border.opacity(0.6))
            .bg(theme.muted)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(Icon::new(icon).size_6().text_color(tone))
                    .child(div().text_lg().font_semibold().child(title)),
            )
            .when(has_summary, move |this| {
                this.child(
                    div()
                        .text_sm()
                        .line_height(relative(1.5))
                        .text_color(theme.muted_foreground)
                        .child(summary),
                )
            })
            .when(error.is_some(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .line_height(relative(1.4))
                        .text_color(theme.danger)
                        .child(error.clone().unwrap_or_default()),
                )
            })
            .when(self.setup_busy, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Spinner::new().color(theme.primary))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("正在等待管理员授权或处理…"),
                        ),
                )
            })
            .when(!managed_installed, |this| {
                let has_value = !self.subscription_input.read(cx).value().trim().is_empty();
                let mut input = Input::new(&self.subscription_input)
                    .h(px(34.))
                    .cleanable(true)
                    .aria_label("订阅地址")
                    .prefix(
                        Icon::new(IconName::Globe)
                            .size_4()
                            .text_color(theme.muted_foreground),
                    );
                if !has_value {
                    input = input.suffix(
                        Button::new("paste-subscription")
                            .ghost()
                            .small()
                            .h(px(26.))
                            .label("粘贴")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.paste_subscription(window, cx);
                            })),
                    );
                }
                this.child(
                    v_flex()
                        .gap_2()
                        .child(input)
                        .child(
                            div()
                                .text_xs()
                                .line_height(relative(1.5))
                                .text_color(theme.muted_foreground)
                                .child("支持 Clash 订阅格式，Clash Verge / ClashX 的链接可直接粘贴；地址只保存在本机，每 24 小时自动更新。"),
                        )
                        .child(
                            Button::new("install-managed")
                                .primary()
                                .w_full()
                                .label("安装并开启")
                                .loading(self.setup_busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.install_managed(window, cx);
                                })),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .line_height(relative(1.5))
                                        .text_color(theme.muted_foreground.opacity(0.75))
                                        .child("首次开启会安装后台服务，需要一次 Mac 管理员授权。"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .line_height(relative(1.5))
                                        .text_color(theme.muted_foreground.opacity(0.75))
                                        .child("开启后 TUN 接管流量，按规则分流，无需设置系统代理。"),
                                ),
                        ),
                )
            })
            .when(managed_installed, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Button::new("start-managed")
                                .primary()
                                .small()
                                .label("重新开启")
                                .loading(self.setup_busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_managed(window, cx);
                                })),
                        )
                        .child(
                            Button::new("open-settings")
                                .outline()
                                .small()
                                .label("打开设置")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings(window, cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }
}
