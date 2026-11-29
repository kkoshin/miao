//! First-run setup and the service panel shown when no snapshot is available.

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meow_service::ServiceState;

use crate::app::MeowApp;

impl MeowApp {
    pub(crate) fn render_onboarding(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .overflow_y_scrollbar()
            .p_8()
            .child(self.render_setup_card(cx))
            .into_any_element()
    }

    pub(crate) fn render_service_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .flex_1()
            .h_full()
            .min_h_0()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .px_5()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .border_b_1()
                    .border_color(theme.border.opacity(0.5))
                    .child(
                        Button::new("close-setup")
                            .ghost()
                            .small()
                            .icon(IconName::ChevronLeft)
                            .label("返回")
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.toggle_setup(cx);
                            })),
                    )
                    .child(div().text_lg().font_semibold().child("内核服务"))
                    .child(Tag::secondary().outline().small().child(self.mode_label())),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_6()
                    .child(self.render_setup_card(cx)),
            )
            .into_any_element()
    }

    fn render_setup_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let state = &self.service_state;
        let managed_installed = self.service.managed_installed();
        let old_headless = self.service.old_headless_installed();
        let error = self
            .setup_error
            .clone()
            .or_else(|| self.model.last_error.clone());

        let (icon, title, tone) = match state {
            ServiceState::Checking => (
                IconName::HardDrive,
                "正在检查内核服务",
                theme.muted_foreground,
            ),
            ServiceState::External { .. } => (IconName::Network, "已连接外部服务", theme.success),
            ServiceState::ManagedRunning { .. } => {
                (IconName::HardDrive, "内置内核运行中", theme.success)
            }
            ServiceState::ManagedStopped { .. } => {
                (IconName::TriangleAlert, "内置内核未运行", theme.warning)
            }
            ServiceState::NotInstalled => {
                (IconName::HardDrive, "未检测到 meow 内核", theme.warning)
            }
            ServiceState::OldHeadlessInstalled => (
                IconName::TriangleAlert,
                "检测到旧 meow-headless",
                theme.warning,
            ),
            ServiceState::Failed { .. } => (IconName::TriangleAlert, "服务检查失败", theme.danger),
        };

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
            .child(
                div()
                    .text_sm()
                    .line_height(relative(1.5))
                    .text_color(theme.muted_foreground)
                    .child(self.service_summary()),
            )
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
                                .child("正在等待管理员授权或服务操作…"),
                        ),
                )
            })
            .when(
                matches!(state, ServiceState::NotInstalled | ServiceState::OldHeadlessInstalled)
                    || !managed_installed,
                |this| {
                    this.child(
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(theme.muted_foreground)
                                    .child("安装内置内核"),
                            )
                            .child(Input::new(&self.subscription_input).h(px(34.)))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Button::new("install-managed")
                                            .primary()
                                            .small()
                                            .label("安装内置内核")
                                            .loading(self.setup_busy)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.install_managed(false, window, cx);
                                            })),
                                    )
                                    .when(old_headless, |this| {
                                        this.child(
                                            Button::new("takeover-install")
                                                .outline()
                                                .small()
                                                .label("接管旧 headless 并安装")
                                                .loading(self.setup_busy)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.install_managed(true, window, cx);
                                                })),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground.opacity(0.75))
                                    .child("首次安装需要管理员授权，会安装 root LaunchDaemon 并启用 TUN；接管会先停止旧 meow-headless。"),
                            ),
                    )
                },
            )
            .when(managed_installed, |this| {
                this.child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child("内置内核"),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("start-managed")
                                        .outline()
                                        .small()
                                        .icon(IconName::RefreshCw)
                                        .label("启动 / 重启")
                                        .loading(self.setup_busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.start_managed(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("uninstall-managed")
                                        .ghost()
                                        .small()
                                        .label("卸载内核")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.uninstall_managed(window, cx);
                                        })),
                                ),
                        ),
                )
            })
            .child(
                v_flex()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.border.opacity(0.35))
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(theme.muted_foreground)
                            .child("连接已有服务"),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.api_input).h(px(34.))))
                            .child(
                                Button::new("use-external")
                                    .outline()
                                    .small()
                                    .label("连接")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.use_external(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground.opacity(0.75))
                            .child("保留现有 meow-headless 或其他兼容 meow API 的服务，不安装内置内核。"),
                    ),
            )
            .into_any_element()
    }
}
