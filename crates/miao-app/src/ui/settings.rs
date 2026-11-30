//! Standalone settings window: service controls, subscription and rules.

use gpui_kit::base::FocusableExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, Theme, TitleBar,
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    notification::Notification,
    radio::{Radio, RadioGroup},
    spinner::Spinner,
    switch::Switch,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use miao_service::{
    AgentGrant, AgentScope, AuditEntry, ServiceState, SubscriptionStatus,
    normalize_subscription_url, now_unix_ms, read_audit_tail, user_data_dir,
};

use crate::app::{MiaoApp, short_error};

pub struct SettingsWindow {
    app: Entity<MiaoApp>,
    subscription_input: Entity<InputState>,
    replace_error: Option<String>,
    _app_observer: Subscription,
    _input_subscription: Subscription,
}

struct SettingsData {
    state: ServiceState,
    installed: bool,
    busy: bool,
    error: Option<String>,
    installed_version: Option<String>,
    update_available: bool,
    last_update: Option<SubscriptionStatus>,
    subscription_url: Option<String>,
    mode: Option<String>,
    agent: AgentGrant,
    agent_error: Option<String>,
    agent_path: std::path::PathBuf,
    agent_mcp_command: String,
    agent_mcp_config: String,
    audit: Vec<AuditEntry>,
}

impl SettingsWindow {
    fn new(app: Entity<MiaoApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscription_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("粘贴 Clash / Clash Verge 订阅链接"));
        let input_subscription = cx.subscribe_in(&subscription_input, window, {
            move |this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) && this.replace_error.is_some() {
                    this.replace_error = None;
                    cx.notify();
                }
            }
        });
        let _app_observer = cx.observe(&app, |_, _, cx| cx.notify());
        Self {
            app,
            subscription_input,
            replace_error: None,
            _app_observer,
            _input_subscription: input_subscription,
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
        let agent_path = AgentGrant::default_path();
        let (agent, agent_error) = match AgentGrant::load(&agent_path) {
            Ok(grant) => (grant, None),
            Err(error) => (AgentGrant::default(), Some(error.to_string())),
        };
        let miaoctl = app.service.paths.miaoctl_path();
        let mcp_config = serde_json::json!({
            "mcpServers": {
                "miao": {
                    "command": miaoctl.display().to_string(),
                    "args": ["mcp"]
                }
            }
        });
        let audit = read_audit_tail(&user_data_dir().join(miao_service::AUDIT_FILE_NAME), 3);

        SettingsData {
            state: app.service_state.clone(),
            installed: app.service.managed_installed(),
            busy: app.setup_busy,
            error,
            installed_version: app
                .installed_manifest()
                .and_then(|manifest| manifest.core_version.clone()),
            update_available: app.core_update_available(),
            last_update: app.last_update.clone(),
            subscription_url: app.subscription_url(),
            mode: app
                .model
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.mode.clone()),
            agent,
            agent_error,
            agent_path,
            agent_mcp_command: format!("{} mcp", miaoctl.display()),
            agent_mcp_config: serde_json::to_string_pretty(&mcp_config)
                .unwrap_or_else(|_| mcp_config.to_string()),
            audit,
        }
    }

    fn render_status_section(&self, data: &SettingsData, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (icon, title, tone) = match &data.state {
            ServiceState::Checking => (IconName::HardDrive, "正在检查", theme.muted_foreground),
            ServiceState::External { .. } => (IconName::Network, "外部服务", theme.success),
            ServiceState::ManagedRunning { .. } => {
                (IconName::CircleCheck, "代理已开启", theme.success)
            }
            ServiceState::ManagedStopped { .. } => {
                (IconName::TriangleAlert, "代理未开启", theme.warning)
            }
            ServiceState::NotInstalled => (IconName::HardDrive, "开始使用", theme.primary),
            ServiceState::Failed { .. } => (IconName::TriangleAlert, "检查失败", theme.danger),
        };
        let subtitle = status_subtitle(data);
        let stopped = matches!(data.state, ServiceState::ManagedStopped { .. });

        let mut actions = h_flex().gap_2().items_center().flex_wrap().child(
            Button::new("restart-service")
                .outline()
                .small()
                .icon(IconName::RefreshCw)
                .label(if stopped {
                    "启动服务"
                } else {
                    "重启服务"
                })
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
                    .icon(IconName::ArrowDown)
                    .label("更新内核")
                    .loading(data.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.app
                            .update(cx, |app, cx| app.upgrade_managed(window, cx));
                    })),
            );
        }
        actions = actions.child(
            Button::new("open-logs")
                .ghost()
                .small()
                .icon(IconName::FolderOpen)
                .label("打开日志")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.app.update(cx, |app, cx| app.open_logs(window, cx));
                })),
        );

        let action_hint = if stopped {
            "启动会把后台服务重新拉起来，不会重新下载订阅；需要管理员授权。打开日志可查看订阅和内核输出。"
        } else if data.update_available {
            "重启只重启后台服务，不会重新下载订阅；重启和更新内核都需要管理员授权。打开日志可查看订阅和内核输出。"
        } else {
            "重启只重启后台服务，不会重新下载订阅；重启需要管理员授权。打开日志可查看订阅和内核输出。"
        };

        section_card(theme)
            .gap_4()
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(Icon::new(icon).size_6().text_color(tone))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().text_lg().font_semibold().child(title))
                                    .when(data.update_available, |row| {
                                        row.child(Tag::warning().outline().small().child("可更新"))
                                    }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .line_height(relative(1.5))
                                    .text_color(theme.muted_foreground)
                                    .child(subtitle),
                            ),
                    ),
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
            .child(section_divider(theme))
            .child(actions)
            .child(
                div()
                    .text_xs()
                    .line_height(relative(1.5))
                    .text_color(theme.muted_foreground.opacity(0.7))
                    .child(action_hint),
            )
            .into_any_element()
    }

    fn render_subscription_section(
        &self,
        data: &SettingsData,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (last_text, last_color) = last_update_summary(data.last_update.as_ref(), theme);

        let current = match &data.subscription_url {
            Some(url) => {
                let copy = url.clone();
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border.opacity(0.45))
                    .bg(theme.background.opacity(0.35))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.foreground.opacity(0.85))
                            .child(url.clone()),
                    )
                    .child(
                        Button::new("copy-subscription")
                            .ghost()
                            .small()
                            .icon(IconName::Copy)
                            .label("复制")
                            .on_click(cx.listener(move |_this, _, window, cx| {
                                match copy_to_clipboard(&copy) {
                                    Ok(()) => window.push_notification(
                                        Notification::success("订阅地址已复制").title("订阅"),
                                        cx,
                                    ),
                                    Err(error) => window.push_notification(
                                        Notification::error(short_error(&error)).title("复制失败"),
                                        cx,
                                    ),
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            None => h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border.opacity(0.45))
                .bg(theme.background.opacity(0.35))
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("未记录当前订阅地址"),
                )
                .child(
                    Button::new("read-subscription")
                        .outline()
                        .small()
                        .icon(IconName::Eye)
                        .label("读取地址")
                        .loading(data.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.app.update(cx, |app, cx| {
                                app.read_installed_subscription_url(window, cx);
                            });
                        })),
                )
                .into_any_element(),
        };

        section_card(theme)
            .gap_4()
            .child(section_heading(theme, "订阅", Some("每 24 小时自动更新")))
            .child(
                v_flex()
                    .gap_2()
                    .child(field_label(theme, "当前订阅"))
                    .child(current),
            )
            .when(data.subscription_url.is_none(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .line_height(relative(1.5))
                        .text_color(theme.muted_foreground.opacity(0.7))
                        .child("旧版本只把地址保存在系统目录；读取需要一次管理员授权。"),
                )
            })
            .child(
                div()
                    .text_xs()
                    .line_height(relative(1.5))
                    .text_color(last_color)
                    .child(last_text),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex().gap_2().items_center().child(
                            Button::new("update-subscription")
                                .outline()
                                .small()
                                .icon(IconName::RotateCw)
                                .label("更新订阅")
                                .loading(data.busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.app.update(cx, |app, cx| {
                                        app.update_subscription_now(window, cx);
                                    });
                                })),
                        ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_height(relative(1.5))
                            .text_color(theme.muted_foreground.opacity(0.7))
                            .child("重新下载当前订阅并热加载配置，需要管理员授权。"),
                    ),
            )
            .child(section_divider(theme))
            .child(
                v_flex()
                    .gap_3()
                    .child(field_label(theme, "更换订阅"))
                    .child(
                        div()
                            .text_xs()
                            .line_height(relative(1.5))
                            .text_color(theme.muted_foreground.opacity(0.7))
                            .child("输入新的订阅链接并应用后，会重新下载订阅、生成配置并重启后台内核。"),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    Input::new(&self.subscription_input)
                                        .h(px(34.))
                                        .cleanable(true)
                                        .aria_label("订阅地址"),
                                ),
                            )
                            .child(
                                Button::new("replace-subscription")
                                    .outline()
                                    .small()
                                    .label("更换并应用")
                                    .loading(data.busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let url = this
                                            .subscription_input
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .to_string();
                                        let url = if url.is_empty() {
                                            this.replace_error =
                                                Some("请先粘贴 Clash 订阅链接".to_string());
                                            cx.notify();
                                            return;
                                        } else {
                                            match normalize_subscription_url(&url) {
                                                Ok(url) => url,
                                                Err(error) => {
                                                    this.replace_error =
                                                        Some(short_error(&error.to_string()));
                                                    cx.notify();
                                                    return;
                                                }
                                            }
                                        };
                                        this.replace_error = None;
                                        this.app.update(cx, |app, cx| {
                                            app.install_managed_with(url, window, cx);
                                        });
                                    })),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .when(self.replace_error.is_some(), |this| {
                                this.child(
                                    div()
                                        .text_xs()
                                        .line_height(relative(1.4))
                                        .text_color(theme.danger)
                                        .child(self.replace_error.clone().unwrap_or_default()),
                                )
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .line_height(relative(1.5))
                                    .text_color(theme.muted_foreground.opacity(0.7))
                                    .child("支持 Clash / Clash Verge / ClashX 链接；地址只保存在本机。"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_setup_section(&self, data: &SettingsData, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let mut section = section_card(theme)
            .gap_4()
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        Icon::new(IconName::HardDrive)
                            .size_6()
                            .text_color(theme.primary),
                    )
                    .child(div().text_lg().font_semibold().child("开始使用")),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(relative(1.5))
                    .text_color(theme.muted_foreground)
                    .child("粘贴 Clash 订阅链接即可安装内置内核并开启。"),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        Input::new(&self.subscription_input)
                            .h(px(34.))
                            .cleanable(true)
                            .aria_label("订阅地址"),
                    )
                    .child(
                        Button::new("install-managed")
                            .primary()
                            .w_full()
                            .label("安装并开启")
                            .loading(data.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let url =
                                    this.subscription_input.read(cx).value().trim().to_string();
                                this.app.update(cx, |app, cx| {
                                    app.install_managed_with(url, window, cx);
                                });
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_height(relative(1.5))
                            .text_color(theme.muted_foreground.opacity(0.75))
                            .child("支持 Clash 订阅格式；首次开启会安装后台服务，需要一次 Mac 管理员授权。"),
                    ),
            );

        if let Some(error) = &data.error {
            section = section.child(
                div()
                    .text_xs()
                    .line_height(relative(1.4))
                    .text_color(theme.danger)
                    .child(error.clone()),
            );
        }
        if data.busy {
            section = section.child(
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
            );
        }

        section.into_any_element()
    }

    fn render_agent_section(&self, data: &SettingsData, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let now = now_unix_ms();
        let active = data.agent.is_active_at(now);
        let expired = data.agent.enabled && !active;
        let config = data.agent_mcp_config.clone();

        let status = if active {
            format!(
                "已开启 · {} · {}",
                format_agent_scopes(&data.agent.scopes),
                match data.agent.remaining_ms(now) {
                    None => "长期有效".to_string(),
                    Some(remaining) => format_remaining_ms(remaining),
                }
            )
        } else if expired {
            "授权已过期，重新开启即可恢复".to_string()
        } else {
            "未授权。开启后，Agent 只能执行下方勾选的权限。".to_string()
        };
        let status_color = if active {
            theme.success
        } else if expired {
            theme.warning
        } else {
            theme.muted_foreground
        };

        let switch = Switch::new("agent-enabled")
            .checked(active)
            .focus_ring(active)
            .accessibility_label("允许 Agent 接入")
            .tooltip("允许本机 Agent 通过 MCP 操作代理")
            .on_click(cx.listener(|this, checked, window, cx| {
                this.set_agent_enabled(*checked, window, cx);
            }));

        let scopes_section = v_flex()
            .gap_3()
            .child(field_label(&theme, "权限"))
            .child(self.scope_checkbox(
                AgentScope::Read,
                data.agent.has_scope(AgentScope::Read),
                active,
                cx,
            ))
            .child(self.scope_checkbox(
                AgentScope::Test,
                data.agent.has_scope(AgentScope::Test),
                active,
                cx,
            ))
            .child(self.scope_checkbox(
                AgentScope::Switch,
                data.agent.has_scope(AgentScope::Switch),
                active,
                cx,
            ))
            .child(self.scope_checkbox(
                AgentScope::Rules,
                data.agent.has_scope(AgentScope::Rules),
                active,
                cx,
            ));

        let expiry_index = usize::from(data.agent.expires_at_unix_ms.is_some());
        let expiry_section = if active {
            v_flex()
                .gap_2()
                .child(field_label(&theme, "有效期"))
                .child(
                    RadioGroup::horizontal("agent-expiry")
                        .selected_index(Some(expiry_index))
                        .child(Radio::new("agent-expiry-forever").label("长期有效"))
                        .child(Radio::new("agent-expiry-hour").label("限时自动关闭"))
                        .on_click(cx.listener(|this, index, window, cx| {
                            this.set_agent_expiry(*index == 1, window, cx);
                        })),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground.opacity(0.7))
                        .child("选择限时会把有效期重置为 1 小时；更长时长可用 miaoctl agent enable --duration 设置。"),
                )
        } else {
            v_flex().gap_2().child(field_label(&theme, "有效期")).child(
                h_flex()
                    .gap_5()
                    .items_center()
                    .child(static_radio(expiry_index == 0, "长期有效", &theme))
                    .child(static_radio(expiry_index == 1, "限时自动关闭", &theme)),
            )
        };

        let mut section = section_card(&theme)
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(section_heading(&theme, "Agent 接入", Some("MCP")))
                    .child(switch),
            )
            .child(
                div()
                    .text_xs()
                    .line_height(relative(1.5))
                    .text_color(status_color)
                    .child(status),
            )
            .child(section_divider(&theme))
            .child(scopes_section)
            .child(expiry_section)
            .child(section_divider(&theme))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(value_label(&theme, "MCP 命令"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.foreground.opacity(0.8))
                            .child(data.agent_mcp_command.clone()),
                    )
                    .child(
                        Button::new("agent-copy")
                            .outline()
                            .small()
                            .label("复制配置")
                            .on_click(cx.listener(move |_this, _, window, cx| {
                                match copy_to_clipboard(&config) {
                                    Ok(()) => window.push_notification(
                                        Notification::success("已复制，粘贴到 Agent 的 MCP 配置即可")
                                            .title("MCP 配置"),
                                        cx,
                                    ),
                                    Err(error) => window.push_notification(
                                        Notification::error(short_error(&error)).title("复制失败"),
                                        cx,
                                    ),
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(value_label(&theme, "授权文件"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.muted_foreground.opacity(0.8))
                            .child(data.agent_path.display().to_string()),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .line_height(relative(1.5))
                    .text_color(theme.muted_foreground.opacity(0.7))
                    .child(
                        "在 Agent 的 MCP 配置里加入上面的命令。修改权限或有效期会立即生效，无需重启 App。",
                    ),
            );

        if let Some(error) = &data.agent_error {
            section = section.child(
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(format!("授权文件无效：{error}")),
            );
        }

        section = section.child(section_divider(&theme)).child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(field_label(&theme, "最近 Agent 操作"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground.opacity(0.55))
                        .child("审计记录"),
                ),
        );

        if data.audit.is_empty() {
            section = section.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground.opacity(0.55))
                    .child("暂无记录"),
            );
        } else {
            let mut rows = v_flex().gap_1();
            for entry in data.audit.iter().rev() {
                let color = match entry.result.as_str() {
                    "ok" => theme.success,
                    "error" => theme.danger,
                    _ => theme.muted_foreground,
                };
                rows = rows.child(
                    div()
                        .text_xs()
                        .line_height(relative(1.4))
                        .text_color(color.opacity(0.9))
                        .child(describe_audit(entry)),
                );
            }
            section = section.child(rows);
        }

        section.into_any_element()
    }

    fn scope_checkbox(
        &self,
        scope: AgentScope,
        checked: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, title, description) = match scope {
            AgentScope::Read => (
                "agent-scope-read",
                "读取状态",
                "查看服务状态、代理组、节点、额度和审计",
            ),
            AgentScope::Test => ("agent-scope-test", "延迟测试", "对 Selector 组执行测速"),
            AgentScope::Switch => (
                "agent-scope-switch",
                "切换节点",
                "切换 Selector 组中的节点；自动组仍然只读",
            ),
            AgentScope::Rules => (
                "agent-scope-rules",
                "自定义规则",
                "添加或删除 DIRECT 规则；应用时可能请求管理员授权",
            ),
        };
        let theme = cx.theme().clone();
        if enabled {
            v_flex()
                .gap_1()
                .child(
                    Checkbox::new(id)
                        .label(title)
                        .checked(checked)
                        .on_click(cx.listener(move |this, checked, window, cx| {
                            this.toggle_agent_scope(scope, *checked, window, cx);
                        })),
                )
                .child(
                    div()
                        .pl(px(26.))
                        .text_xs()
                        .line_height(relative(1.4))
                        .text_color(theme.muted_foreground.opacity(0.7))
                        .child(description),
                )
                .into_any_element()
        } else {
            h_flex()
                .gap_2()
                .items_start()
                .child(disabled_check_indicator(checked, &theme))
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .line_height(relative(1.4))
                                .text_color(theme.muted_foreground.opacity(0.6))
                                .child(description),
                        ),
                )
                .into_any_element()
        }
    }

    fn set_agent_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut grant = AgentGrant::load(&AgentGrant::default_path()).unwrap_or_default();
        if enabled {
            let scopes = if grant.scopes.is_empty() {
                all_agent_scopes()
            } else {
                grant.scopes.clone()
            };
            let expires_at = grant
                .expires_at_unix_ms
                .filter(|expires| *expires > now_unix_ms());
            grant = AgentGrant::enable(scopes, expires_at);
        } else {
            grant.disable();
        }
        self.save_agent_grant(grant, window, cx);
    }

    fn toggle_agent_scope(
        &mut self,
        scope: AgentScope,
        checked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut grant = AgentGrant::load(&AgentGrant::default_path()).unwrap_or_default();
        if !grant.is_active_at(now_unix_ms()) {
            return;
        }
        let mut scopes: Vec<AgentScope> = grant
            .scopes
            .iter()
            .filter_map(|stored| AgentScope::parse(stored))
            .collect();
        if checked {
            if !scopes.contains(&scope) {
                scopes.push(scope);
            }
        } else {
            scopes.retain(|stored| *stored != scope);
        }
        grant.scopes = AgentScope::ALL
            .iter()
            .filter(|scope| scopes.contains(scope))
            .map(|scope| scope.as_str().to_string())
            .collect();
        grant.updated_at_unix_ms = Some(now_unix_ms());
        self.save_agent_grant(grant, window, cx);
    }

    fn set_agent_expiry(&mut self, limited: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut grant = AgentGrant::load(&AgentGrant::default_path()).unwrap_or_default();
        if !grant.is_active_at(now_unix_ms()) {
            return;
        }
        grant.expires_at_unix_ms = limited.then(|| now_unix_ms().saturating_add(3_600_000));
        grant.updated_at_unix_ms = Some(now_unix_ms());
        self.save_agent_grant(grant, window, cx);
    }

    fn save_agent_grant(&mut self, grant: AgentGrant, window: &mut Window, cx: &mut Context<Self>) {
        match grant.save(&AgentGrant::default_path()) {
            Ok(()) => window.push_notification(
                Notification::success("Agent 权限已更新").title("Agent 接入"),
                cx,
            ),
            Err(error) => window.push_notification(
                Notification::error(error.to_string()).title("Agent 授权失败"),
                cx,
            ),
        }
        cx.notify();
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
                            .child(if data.installed {
                                self.render_status_section(&data, cx)
                            } else {
                                self.render_setup_section(&data, cx)
                            })
                            .when(data.installed, |this| {
                                this.child(self.render_subscription_section(&data, cx))
                            })
                            .when(data.installed, |this| {
                                this.child(self.render_agent_section(&data, cx))
                            }),
                    ),
            )
    }
}

impl MiaoApp {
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
            app_id: Some("io.github.kkoshin.miao".into()),
            ..TitleBar::window_options()
        };

        // Build the settings view only after this entity update unwinds: the
        // new window renders immediately and reads MiaoApp.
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

fn status_subtitle(data: &SettingsData) -> String {
    match &data.state {
        ServiceState::Checking => "正在读取后台服务状态…".to_string(),
        ServiceState::External { url, version } => format!(
            "连接到 {url}{}",
            version
                .as_deref()
                .map(|version| format!(" · {}", display_version(version)))
                .unwrap_or_default()
        ),
        ServiceState::ManagedRunning { version, .. } => {
            let version = version
                .as_deref()
                .or(data.installed_version.as_deref())
                .map(display_version)
                .unwrap_or_else(|| "未知版本".to_string());
            let mode = data
                .mode
                .as_deref()
                .filter(|mode| !mode.trim().is_empty())
                .map(mode_label);
            match mode {
                Some(mode) => format!("内置内核 {version} · TUN · {mode}"),
                None => format!("内置内核 {version} · TUN"),
            }
        }
        ServiceState::ManagedStopped { .. } => format!(
            "内置内核 {} · 后台服务当前未运行",
            data.installed_version
                .as_deref()
                .map(display_version)
                .unwrap_or_else(|| "未知版本".to_string())
        ),
        ServiceState::NotInstalled => "粘贴订阅链接，一键安装并开启".to_string(),
        ServiceState::Failed { message } => message.clone(),
    }
}

fn display_version(version: &str) -> String {
    let version = version.trim();
    if version.is_empty() || version == "未知" {
        "未知版本".to_string()
    } else {
        format!("v{}", version.trim_start_matches('v'))
    }
}

fn mode_label(mode: &str) -> String {
    match mode.trim().to_ascii_lowercase().as_str() {
        "rule" => "规则模式".to_string(),
        "global" => "全局模式".to_string(),
        "direct" => "直连模式".to_string(),
        other if !other.is_empty() => format!("{other} 模式"),
        _ => "未知模式".to_string(),
    }
}

fn last_update_summary(update: Option<&SubscriptionStatus>, theme: &Theme) -> (String, Hsla) {
    match update {
        Some(update) => {
            let (status, color) = if update.success {
                if update.changed {
                    ("成功 · 配置已更新", theme.success)
                } else {
                    ("成功 · 无变化", theme.success)
                }
            } else {
                ("失败", theme.danger)
            };
            let detail = update
                .error
                .as_deref()
                .map(|error| format!("：{}", short_text(error, 80)))
                .unwrap_or_default();
            (
                format!(
                    "上次检查：{} · {}{}",
                    format_checked_at(update.checked_at_unix),
                    status,
                    detail
                ),
                color.opacity(0.9),
            )
        }
        None => (
            "尚无订阅更新记录".to_string(),
            theme.muted_foreground.opacity(0.75),
        ),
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

fn all_agent_scopes() -> Vec<String> {
    AgentScope::ALL
        .iter()
        .map(|scope| scope.as_str().to_string())
        .collect()
}

fn disabled_check_indicator(checked: bool, theme: &Theme) -> AnyElement {
    let border = theme.border.opacity(0.9);
    div()
        .mt(px(1.))
        .flex_shrink_0()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(if checked { border } else { border.opacity(0.6) })
        .bg(if checked {
            theme.muted
        } else {
            theme.background
        })
        .when(checked, |this| {
            this.child(
                Icon::new(IconName::Check)
                    .with_size(px(11.))
                    .text_color(theme.muted_foreground),
            )
        })
        .into_any_element()
}

fn static_radio(checked: bool, label: &str, theme: &Theme) -> AnyElement {
    h_flex()
        .gap_2()
        .items_center()
        .child(
            div()
                .flex_shrink_0()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(theme.border.opacity(if checked { 0.9 } else { 0.6 }))
                .bg(if checked {
                    theme.muted
                } else {
                    theme.background
                })
                .when(checked, |this| {
                    this.child(div().size(px(7.)).rounded_full().bg(theme.muted_foreground))
                }),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .into_any_element()
}

fn format_agent_scopes(scopes: &[String]) -> String {
    if scopes.is_empty() {
        return "未选择权限".to_string();
    }
    let labels: Vec<&str> = scopes
        .iter()
        .map(|scope| match scope.as_str() {
            "read" => "读取",
            "test" => "测速",
            "switch" => "切换",
            "rules" => "规则",
            other => other,
        })
        .collect();
    labels.join("、")
}

fn field_label(theme: &Theme, text: &str) -> AnyElement {
    div()
        .text_xs()
        .font_medium()
        .text_color(theme.muted_foreground)
        .child(text.to_string())
        .into_any_element()
}

fn value_label(theme: &Theme, text: &str) -> AnyElement {
    div()
        .w(px(64.))
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text.to_string())
        .into_any_element()
}

fn format_remaining_ms(remaining: u64) -> String {
    let seconds = remaining / 1000;
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    if days > 0 {
        format!("剩余 {days} 天")
    } else if hours > 0 {
        format!("剩余 {hours} 小时")
    } else if minutes > 0 {
        format!("剩余 {minutes} 分钟")
    } else {
        format!("剩余 {seconds} 秒")
    }
}

fn describe_audit(entry: &AuditEntry) -> String {
    let action = match entry.action.as_str() {
        "switch" => "切换",
        "test" => "测速",
        "rules_add" => "添加规则",
        "rules_remove" => "删除规则",
        "rules_apply" => "应用规则",
        other => other,
    };
    let summary = entry
        .summary
        .as_deref()
        .map(|summary| format!(" {summary}"))
        .unwrap_or_default();
    let group = entry
        .group
        .as_deref()
        .map(|group| format!(" [{group}]"))
        .unwrap_or_default();
    let node = entry
        .node
        .as_deref()
        .map(|node| format!(" -> {node}"))
        .unwrap_or_default();
    let result = match entry.result.as_str() {
        "ok" => "成功",
        "unchanged" => "未变更",
        "dry_run" => "预演",
        "error" => "失败",
        other => other,
    };
    let error = entry
        .error
        .as_deref()
        .map(|error| format!(" · {}", short_text(error, 60)))
        .unwrap_or_default();
    short_text(
        &format!(
            "{} · {}{group}{node}{summary} · {result}{error}",
            format_audit_time(entry.at_unix_ms),
            action
        ),
        110,
    )
}

fn format_audit_time(unix_ms: u64) -> String {
    chrono::DateTime::<chrono::Local>::from(
        std::time::UNIX_EPOCH + std::time::Duration::from_millis(unix_ms),
    )
    .format("%m-%d %H:%M")
    .to_string()
}

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write as _;

    let mut child = std::process::Command::new("pbcopy")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    child.wait().map_err(|error| error.to_string())?;
    Ok(())
}
