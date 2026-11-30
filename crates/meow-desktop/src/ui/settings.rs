//! Standalone settings window: service controls, subscription and rules.

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, Theme, TitleBar,
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    notification::Notification,
    spinner::Spinner,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meow_service::{ServiceState, SubscriptionStatus};

use crate::app::{MeowApp, short_error};

pub struct SettingsWindow {
    app: Entity<MeowApp>,
    subscription_input: Entity<InputState>,
    direct_rule_input: Entity<InputState>,
    _app_observer: Subscription,
}

struct SettingsData {
    state: ServiceState,
    installed: bool,
    busy: bool,
    error: Option<String>,
    installed_version: Option<String>,
    update_available: bool,
    rules: Vec<String>,
    last_update: Option<SubscriptionStatus>,
    summary: String,
}

impl SettingsWindow {
    fn new(app: Entity<MeowApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscription_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://… 订阅地址"));
        let direct_rule_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("DOMAIN-SUFFIX,example.test,DIRECT"));
        let _app_observer = cx.observe(&app, |_, _, cx| cx.notify());
        Self {
            app,
            subscription_input,
            direct_rule_input,
            _app_observer,
        }
    }

    fn data(&self, cx: &App) -> SettingsData {
        let app = self.app.read(cx);
        let error = app
            .setup_error
            .clone()
            .or_else(|| match &app.service_state {
                ServiceState::ManagedRunning { .. } | ServiceState::External { .. } => {
                    app.model.last_error.clone()
                }
                _ => None,
            });
        SettingsData {
            state: app.service_state.clone(),
            installed: app.service.managed_installed(),
            busy: app.setup_busy,
            error,
            installed_version: app
                .installed_manifest()
                .and_then(|manifest| manifest.core_version.clone()),
            update_available: app.core_update_available(),
            rules: app.settings.custom_direct_rules.clone(),
            last_update: app.last_update.clone(),
            summary: app.service_summary(),
        }
    }

    fn render_header(data: &SettingsData, theme: &Theme) -> AnyElement {
        let (icon, title, tone) = match &data.state {
            ServiceState::Checking => (IconName::HardDrive, "正在检查", theme.muted_foreground),
            ServiceState::External { .. } => (IconName::Network, "外部服务", theme.success),
            ServiceState::ManagedRunning { .. } => {
                (IconName::HardDrive, "代理已开启", theme.success)
            }
            ServiceState::ManagedStopped { .. } => {
                (IconName::TriangleAlert, "代理未开启", theme.warning)
            }
            ServiceState::NotInstalled => (IconName::HardDrive, "开始使用", theme.warning),
            ServiceState::Failed { .. } => (IconName::TriangleAlert, "检查失败", theme.danger),
        };

        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(Icon::new(icon).size_6().text_color(tone))
                    .child(div().text_xl().font_semibold().child(title)),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(relative(1.5))
                    .text_color(theme.muted_foreground)
                    .child(data.summary.clone()),
            )
            .when(data.error.is_some(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .line_height(relative(1.4))
                        .text_color(theme.danger)
                        .child(data.error.clone().unwrap_or_default()),
                )
            })
            .when(data.busy, |this| {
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
            .into_any_element()
    }

    fn render_proxy_section(&self, data: &SettingsData, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let version = data.installed_version.as_deref().unwrap_or("未知");
        let last_update_text = match &data.last_update {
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

        let mut version_row = h_flex().gap_2().items_center().child(
            div()
                .text_xs()
                .font_family(theme.mono_font_family.clone())
                .text_color(theme.muted_foreground)
                .child(format!("版本 {version}")),
        );
        if data.update_available {
            version_row = version_row.child(Tag::secondary().outline().small().child("可更新"));
        }

        let mut actions = h_flex().gap_2().items_center().flex_wrap().child(
            Button::new("start-managed")
                .outline()
                .small()
                .icon(IconName::RefreshCw)
                .label("重新开启")
                .loading(data.busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.app.update(cx, |app, cx| app.start_managed(window, cx));
                })),
        );
        if data.update_available {
            actions = actions.child(
                Button::new("upgrade-managed")
                    .primary()
                    .small()
                    .label("更新版本")
                    .loading(data.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.app
                            .update(cx, |app, cx| app.upgrade_managed(window, cx));
                    })),
            );
        }
        actions = actions
            .child(
                Button::new("update-subscription")
                    .outline()
                    .small()
                    .label("更新订阅")
                    .loading(data.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.app.update(cx, |app, cx| {
                            app.update_subscription_now(window, cx);
                        });
                    })),
            )
            .child(
                Button::new("open-logs")
                    .ghost()
                    .small()
                    .label("日志")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.app.update(cx, |app, cx| app.open_logs(window, cx));
                    })),
            );

        section_card(theme)
            .child(section_heading(theme, "代理", None))
            .child(version_row)
            .child(actions)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground.opacity(0.75))
                    .child(last_update_text),
            )
            .child(section_divider(theme))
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
                            .loading(data.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let url =
                                    this.subscription_input.read(cx).value().trim().to_string();
                                this.app.update(cx, |app, cx| {
                                    app.install_managed_with(url, window, cx);
                                });
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_subscription_section(
        &self,
        data: &SettingsData,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();

        section_card(theme)
            .child(section_heading(theme, "订阅", None))
            .child(Input::new(&self.subscription_input).h(px(34.)))
            .child(
                h_flex().gap_2().items_center().child(
                    Button::new("install-managed")
                        .primary()
                        .small()
                        .label("开启代理")
                        .loading(data.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            let url = this.subscription_input.read(cx).value().trim().to_string();
                            this.app.update(cx, |app, cx| {
                                app.install_managed_with(url, window, cx);
                            });
                        })),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground.opacity(0.75))
                    .child("首次开启需要输入一次 Mac 管理员密码；默认开启全局代理。"),
            )
            .into_any_element()
    }

    fn render_rules_section(&self, data: &SettingsData, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();

        let mut rules = v_flex().gap_1();
        if data.rules.is_empty() {
            rules = rules.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground.opacity(0.75))
                    .child("暂无规则"),
            );
        }
        for (index, rule) in data.rules.iter().enumerate() {
            rules = rules.child(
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
                                this.app
                                    .update(cx, |app, cx| app.remove_direct_rule(index, cx));
                            })),
                    ),
            );
        }

        section_card(theme)
            .child(section_heading(
                theme,
                "自定义 DIRECT 规则",
                Some("前置到 rules"),
            ))
            .child(rules)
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
                                let rule =
                                    this.direct_rule_input.read(cx).value().trim().to_string();
                                this.app
                                    .update(cx, |app, cx| app.push_direct_rule(rule, cx));
                                this.direct_rule_input.update(cx, |state, cx| {
                                    state.set_value("", window, cx);
                                });
                            })),
                    ),
            )
            .child(section_divider(theme))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("apply-rules")
                            .primary()
                            .small()
                            .label("保存并应用")
                            .loading(data.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.app.update(cx, |app, cx| {
                                    app.apply_direct_rules(window, cx);
                                });
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground.opacity(0.75))
                            .child("读取已保存的订阅地址并热加载"),
                    ),
            )
            .into_any_element()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.data(cx);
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
                        h_flex()
                            .h_full()
                            .w_full()
                            .px_3()
                            .items_center()
                            .child(div().text_sm().font_semibold().child("设置")),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .id("settings-scroll")
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(560.))
                            .mx_auto()
                            .gap_5()
                            .p_6()
                            .child(Self::render_header(&data, &theme))
                            .when(data.installed, |this| {
                                this.child(self.render_proxy_section(&data, cx))
                            })
                            .when(!data.installed, |this| {
                                this.child(self.render_subscription_section(&data, cx))
                            })
                            .when(data.installed, |this| {
                                this.child(self.render_rules_section(&data, cx))
                            }),
                    ),
            )
    }
}

impl MeowApp {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.settings_window
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        self.settings_window = None;

        let app = cx.entity();
        let weak_app = cx.weak_entity();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(620.), px(700.)), &*cx)),
            window_min_size: Some(size(px(560.), px(480.))),
            app_id: Some("meow-desktop".into()),
            ..TitleBar::window_options()
        };

        // Build the settings view only after this entity update unwinds: the
        // new window renders immediately and reads MeowApp.
        window.defer(cx, move |window, cx| {
            let result = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("设置");
                window.activate_window();
                cx.new(|cx| SettingsWindow::new(app.clone(), window, cx))
            });

            match result {
                Ok((handle, _)) => {
                    weak_app
                        .update(cx, |this, cx| {
                            this.settings_window = Some(handle);
                            cx.notify();
                        })
                        .ok();
                }
                Err(error) => {
                    window.push_notification(
                        Notification::error(short_error(&error.to_string())).title("无法打开设置"),
                        cx,
                    );
                }
            }
        });
    }
}

fn section_card(theme: &Theme) -> Div {
    v_flex()
        .w_full()
        .gap_3()
        .p_4()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border.opacity(0.5))
        .bg(theme.muted.opacity(0.55))
}

fn section_heading(theme: &Theme, title: &str, hint: Option<&str>) -> AnyElement {
    let mut row = h_flex()
        .items_baseline()
        .gap_2()
        .child(div().text_sm().font_semibold().child(title.to_string()));
    if let Some(hint) = hint {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground.opacity(0.65))
                .child(hint.to_string()),
        );
    }
    row.into_any_element()
}

fn section_divider(theme: &Theme) -> AnyElement {
    div()
        .w_full()
        .h(px(1.))
        .bg(theme.border.opacity(0.35))
        .into_any_element()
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
