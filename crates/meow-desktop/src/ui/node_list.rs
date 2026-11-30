//! The virtualized node list and its delegate.

use gpui_kit::component::list::{List, ListDelegate, ListItem, ListState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, IndexPath, Sizable as _, StyledExt as _, spinner::Spinner,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use meow_core::{Model, NodeRow};

use crate::app::MeowApp;
use crate::format::{display_name, kind_label, region_code};
use crate::ui::common::latency_pill;

#[derive(Default)]
pub struct NodeListDelegate {
    rows: Vec<NodeRow>,
    active: Option<String>,
    pending: Option<String>,
    testing: bool,
    searching: bool,
    selected_index: Option<IndexPath>,
}

impl NodeListDelegate {
    pub fn set_rows(
        &mut self,
        rows: Vec<NodeRow>,
        active: Option<String>,
        pending: Option<String>,
        testing: bool,
        searching: bool,
    ) {
        if self
            .selected_index
            .is_some_and(|index| index.row >= rows.len())
        {
            self.selected_index = None;
        }
        self.rows = rows;
        self.active = active;
        self.pending = pending;
        self.testing = testing;
        self.searching = searching;
    }

    pub fn row(&self, index: usize) -> Option<&NodeRow> {
        self.rows.get(index)
    }
}

impl ListDelegate for NodeListDelegate {
    type Item = ListItem;

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.rows.len()
    }

    fn render_item(
        &mut self,
        index: IndexPath,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let row = self.rows.get(index.row)?;
        let theme = cx.theme();
        let pending = self.pending.as_deref() == Some(row.name.as_str());
        let testing = self.testing;
        let active = self.active.as_deref() == Some(row.name.as_str()) || row.selected;

        let clean_name = display_name(&row.name);
        let muted = theme.muted_foreground;
        let accent = theme.primary;
        let unavailable = row.alive == Some(false);

        // Every row reserves the same leading slot so names line up whether
        // the marker is a region badge, a group icon or a warning icon.
        let leading: AnyElement = {
            let marker: AnyElement = if unavailable {
                Icon::new(IconName::TriangleAlert)
                    .size_4()
                    .flex_shrink_0()
                    .text_color(theme.danger)
                    .into_any_element()
            } else {
                match region_code(&row.name) {
                    Some(code) => div()
                        .w(px(30.))
                        .h(px(18.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .bg(muted.opacity(0.12))
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(muted)
                        .child(code)
                        .into_any_element(),
                    None => {
                        let icon = if row.is_group() {
                            IconName::Globe
                        } else {
                            IconName::Network
                        };
                        Icon::new(icon)
                            .size_4()
                            .flex_shrink_0()
                            .text_color(if row.is_group() { accent } else { muted })
                            .into_any_element()
                    }
                }
            };

            div()
                .w(px(30.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(marker)
                .into_any_element()
        };

        let subtitle = if unavailable {
            format!("不可用 · {}", kind_label(&row.kind))
        } else if row.is_group() {
            format!(
                "{} · 代理组",
                row.group_kind
                    .as_ref()
                    .map(|kind| kind.label())
                    .unwrap_or("自动")
            )
        } else if row.builtin {
            "内置策略".to_string()
        } else {
            kind_label(&row.kind)
        };

        let trailing = if pending {
            Spinner::new().small().color(accent).into_any_element()
        } else {
            latency_pill(row.latency, testing, theme)
        };

        let item = ListItem::new(format!("node-{}", row.name))
            .h(px(48.))
            .px_3()
            .rounded(px(4.))
            .bg(if active {
                theme.list_active
            } else {
                theme.transparent
            })
            .accessibility_label(row.name.clone())
            .check_icon(IconName::Check)
            .confirmed(active)
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(leading)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .text_color(if active {
                                        theme.foreground
                                    } else {
                                        theme.foreground.opacity(0.92)
                                    })
                                    .child(clean_name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(if unavailable {
                                        theme.danger.opacity(0.9)
                                    } else {
                                        muted.opacity(0.85)
                                    })
                                    .child(subtitle),
                            ),
                    )
                    .child(trailing),
            );

        Some(item)
    }

    fn set_selected_index(
        &mut self,
        index: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected_index = index;
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .py_12()
            .child(
                Icon::new(IconName::Search)
                    .size_8()
                    .text_color(muted.opacity(0.5)),
            )
            .child(div().text_sm().text_color(muted).child(if self.searching {
                "没有匹配的节点"
            } else {
                "该代理组没有节点"
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(muted.opacity(0.7))
                    .child(if self.searching {
                        "换一个关键词，或选择其他代理组"
                    } else {
                        "订阅可能没有为这个组提供节点"
                    }),
            )
    }
}

pub fn split_pending(model: &Model) -> Option<String> {
    let pending = model.pending_switch.as_ref()?;
    (model.selected_group_name() == Some(pending.group.as_str())).then(|| pending.node.clone())
}

impl MeowApp {
    pub(crate) fn render_node_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().flex_1().min_h_0().px_5().pb_4().child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(cx.theme().border.opacity(0.8))
                .bg(cx.theme().tokens.background)
                .child(
                    List::new(&self.node_list)
                        .flex_1()
                        .p(px(6.))
                        .scrollbar_visible(true),
                ),
        )
    }
}
