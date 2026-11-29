//! Main content header: group identity, current chain, search and connection
//! states.

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    spinner::Spinner,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{MeowApp, POLL_INTERVAL_SECS};
use crate::ui::common::{chain_arrow, chain_chip, latency_pill, small_divider};

impl MeowApp {
    pub(crate) fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.model.snapshot.is_none() {
            return self.render_connection_state(cx);
        }

        let mut content = v_flex()
            .flex_1()
            .h_full()
            .min_h_0()
            .child(self.render_group_header(cx));

        if self.model.has_stale_data() {
            content = content.child(self.render_stale_banner(cx));
        }

        content.child(self.render_node_panel(cx)).into_any_element()
    }

    fn render_group_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(group) = self.model.selected_group() else {
            return v_flex()
                .px_5()
                .pt_4()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("没有可用的代理组"),
                )
                .into_any_element();
        };

        let group_kind = group
            .group_kind
            .as_ref()
            .map(|kind| kind.label())
            .unwrap_or("代理组");
        let testing = self.model.is_testing_group(&group.name);
        let read_only = !group.is_selector();
        let chain = self.model.selected_chain();
        let leaf_latency = chain.last().and_then(|leaf| self.model.latency_for(leaf));
        let pending = self
            .model
            .pending_switch
            .as_ref()
            .is_some_and(|pending| pending.group == group.name);

        let mut chain_view = h_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .items_center()
            .overflow_hidden();
        if chain.is_empty() {
            chain_view = chain_view.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("尚未选择节点"),
            );
        } else {
            let last_index = chain.len().saturating_sub(1);
            for (index, name) in chain.iter().enumerate() {
                if index > 0 {
                    chain_view = chain_view.child(chain_arrow(theme));
                }
                let label = if name == "DIRECT" {
                    "直连".to_string()
                } else {
                    crate::format::region_label(name)
                };
                chain_view = chain_view.child(chain_chip(label, index == last_index, theme));
            }
        }

        let visible = self.model.visible_node_count();
        let total = group.members.len();
        let count_label = if self.model.search.trim().is_empty() {
            format!("{total} 个节点")
        } else {
            format!("{visible} / {total} 个节点")
        };

        v_flex()
            .flex_shrink_0()
            .px_5()
            .pt_4()
            .pb_3()
            .gap_3()
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1()
                    .items_center()
                    .text_xs()
                    .text_color(theme.muted_foreground.opacity(0.8))
                    .child("代理组")
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .size_3()
                            .text_color(theme.muted_foreground.opacity(0.4)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(group.name.clone()),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_2xl()
                            .font_semibold()
                            .child(group.name.clone()),
                    )
                    .child(
                        Tag::secondary()
                            .outline()
                            .small()
                            .flex_shrink_0()
                            .child(group_kind),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(count_label.clone()),
                    )
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .when(read_only, |this| {
                                this.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(
                                            Icon::new(IconName::Info)
                                                .size_3()
                                                .text_color(theme.muted_foreground.opacity(0.7)),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground.opacity(0.75))
                                                .child("内核自动选择 · 只读"),
                                        ),
                                )
                            })
                            .when(!read_only, |this| {
                                this.child(
                                    Button::new("test-group")
                                        .small()
                                        .outline()
                                        .icon(IconName::RefreshCw)
                                        .label(if testing { "测速中" } else { "延迟测试" })
                                        .loading(testing)
                                        .tooltip("通过 meow 内核测试该组所有节点")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.test_selected_group(window, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_h(px(36.))
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border.opacity(0.45))
                    .bg(theme.muted)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("当前出口"),
                    )
                    .child(small_divider(theme))
                    .child(chain_view)
                    .when(pending, |this| {
                        this.child(div().text_xs().text_color(theme.primary).child("切换中…"))
                    })
                    .child(latency_pill(leaf_latency, testing, theme)),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.search_input)
                                .h(px(34.))
                                .prefix(Icon::new(IconName::Search).small())
                                .cleanable(true),
                        ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.muted_foreground.opacity(0.75))
                            .child(count_label),
                    ),
            )
            .into_any_element()
    }

    fn render_stale_banner(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let error = self.model.last_error.clone().unwrap_or_default();

        h_flex()
            .mx_5()
            .mb_3()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.warning.opacity(0.35))
            .bg(theme.warning.opacity(0.08))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size_4()
                    .text_color(theme.warning),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.warning)
                            .child("连接中断，正在显示上次数据"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(error),
                    ),
            )
            .child(
                Button::new("retry-connection")
                    .small()
                    .outline()
                    .label("重试")
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.refresh(cx);
                    })),
            )
            .into_any_element()
    }

    fn render_connection_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let endpoint = self.client.base_url().to_string();

        if self.model.last_error.is_none() {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .p_8()
                .child(div().text_2xl().child(Spinner::new().color(theme.primary)))
                .child(div().text_sm().font_medium().child("正在连接 meow API"))
                .child(
                    div()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .child(endpoint),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground.opacity(0.65))
                        .child(format!("每 {POLL_INTERVAL_SECS} 秒自动重试")),
                )
                .into_any_element();
        }

        let error = self.model.last_error.clone().unwrap_or_default();
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .p_8()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(480.))
                    .gap_3()
                    .p_6()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.danger.opacity(0.3))
                    .bg(theme.muted)
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size_8()
                            .text_color(theme.danger),
                    )
                    .child(div().text_lg().font_semibold().child("无法连接 meow API"))
                    .child(
                        div()
                            .text_sm()
                            .line_height(relative(1.5))
                            .text_color(theme.muted_foreground)
                            .child(error),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.muted_foreground.opacity(0.8))
                            .child(endpoint),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                Button::new("retry")
                                    .primary()
                                    .small()
                                    .label("重试")
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.refresh(cx);
                                    })),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground.opacity(0.65))
                                    .child("请确认 local.meow.headless 正在运行"),
                            ),
                    ),
            )
            .into_any_element()
    }
}
