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
        let installed_version = self
            .installed_manifest()
            .and_then(|manifest| manifest.core_version.clone());
        let bundled_version = self.bundled_core_version.clone();
        let update_available = self.core_update_available();
        let rules = self.settings.custom_direct_rules.clone();
        let last_update_text = match &self.last_update {
            Some(update) => {
                let status = if update.success {
                    if update.changed {
                        "成功 · 配置已更新"
                    } else {
                        "成功 · 无变化"
                    }
                } else {
                    "失败"
                };
                let detail = update
                    .error
                    .as_deref()
                    .map(|error| format!("：{}", short_text(error, 80)))
                    .unwrap_or_default();
                format!(
                    "上次订阅：{} · {}{}",
                    format_checked_at(update.checked_at_unix),
                    status,
                    detail
                )
            }
            None => "上次订阅：尚无记录".to_string(),
        };

        let mut rule_rows = v_flex().gap(px(2.));
        if rules.is_empty() {
            rule_rows = rule_rows.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground.opacity(0.75))
                    .child("暂无规则"),
            );
        }
        for (index, rule) in rules.iter().enumerate() {
            rule_rows = rule_rows.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.foreground.opacity(0.85))
                            .child(rule.clone()),
                    )
                    .child(
                        Button::new(format!("remove-rule-{index}"))
                            .ghost()
                            .small()
                            .label("删除")
                            .on_click(cx.listener(move |this, _, _window, cx| {
                                this.remove_direct_rule(index, cx);
                            })),
                    ),
            );
        }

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
                                .items_center()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_color(theme.muted_foreground)
                                        .child(format!(
                                            "内核 {} · 内置资源 {}",
                                            installed_version.as_deref().unwrap_or("未知"),
                                            bundled_version.as_deref().unwrap_or("未知"),
                                        )),
                                )
                                .when(update_available, |this| {
                                    this.child(Tag::secondary().outline().small().child("可更新"))
                                }),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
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
                                .when(update_available, |this| {
                                    this.child(
                                        Button::new("upgrade-managed")
                                            .primary()
                                            .small()
                                            .label("更新内核")
                                            .loading(self.setup_busy)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.upgrade_managed(window, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("update-subscription")
                                        .outline()
                                        .small()
                                        .label("立即更新订阅")
                                        .loading(self.setup_busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.update_subscription_now(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("open-logs")
                                        .ghost()
                                        .small()
                                        .label("日志")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_logs(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("uninstall-managed")
                                        .ghost()
                                        .small()
                                        .label("卸载内核")
                                        .loading(self.setup_busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.uninstall_managed(window, cx);
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground.opacity(0.75))
                                .child(last_update_text.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child("更换订阅（会重新生成配置）"),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .child(Input::new(&self.subscription_input).h(px(34.))),
                                )
                                .child(
                                    Button::new("replace-subscription")
                                        .outline()
                                        .small()
                                        .label("更换")
                                        .loading(self.setup_busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.install_managed(false, window, cx);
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
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(theme.muted_foreground)
                                    .child("自定义 DIRECT 规则"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground.opacity(0.65))
                                    .child("前置到 rules"),
                            ),
                    )
                    .child(rule_rows)
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.direct_rule_input).h(px(34.))),
                            )
                            .child(
                                Button::new("add-rule")
                                    .outline()
                                    .small()
                                    .label("添加")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_direct_rule(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("apply-rules")
                                    .primary()
                                    .small()
                                    .label("保存并应用")
                                    .loading(self.setup_busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_direct_rules(window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground.opacity(0.75))
                                    .child(if managed_installed {
                                        "读取已保存的订阅地址并热加载"
                                    } else {
                                        "安装内置内核时生效"
                                    }),
                            ),
                    ),
            )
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
                    .child(Input::new(&self.secret_input).h(px(34.)))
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

fn format_checked_at(unix: u64) -> String {
    if unix == 0 {
        return "—".to_string();
    }
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(unix);
    chrono::DateTime::<chrono::Local>::from(time)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

fn short_text(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}
