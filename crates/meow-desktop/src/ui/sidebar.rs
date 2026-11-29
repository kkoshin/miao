//! Left sidebar: quota card, proxy-group navigation and API status.

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex, tag::Tag, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meow_core::{Expiry, Quota, format_bytes};

use crate::app::MeowApp;
use chrono::{Local, NaiveDate};

use crate::app::POLL_INTERVAL_SECS;
use crate::format::mode_label;
use crate::ui::common::status_dot;

impl MeowApp {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        v_flex()
            .w(px(240.))
            .h_full()
            .flex_shrink_0()
            .min_h_0()
            .bg(theme.tokens.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(self.render_quota_card(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .id("sidebar-groups-scroll")
                    .overflow_y_scroll()
                    .px_2()
                    .pb_3()
                    .child(self.render_group_navigation(cx)),
            )
            .child(self.render_sidebar_footer(cx))
    }

    fn render_quota_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let waiting = self.model.snapshot.is_none();
        let quota = self.model.quota();
        let remaining = quota
            .and_then(|quota| quota.remaining.as_ref())
            .map(|amount| amount.to_string());
        let remaining_raw = quota.and_then(|quota| quota.remaining_raw.clone());
        let (expiry_text, expiry_color) = expiry_display(quota, theme, waiting);

        let traffic_text = if self.model.traffic.available {
            format!(
                "本次 ↓ {}  ↑ {}",
                format_bytes(self.model.traffic.down_total),
                format_bytes(self.model.traffic.up_total)
            )
        } else if self.model.traffic_error.is_some() {
            "流量统计暂不可用".to_string()
        } else {
            "流量统计中…".to_string()
        };

        v_flex()
            .m_3()
            .p_3()
            .gap_2()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border.opacity(0.55))
            .bg(theme.background)
            .overflow_hidden()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::HardDrive)
                            .size_4()
                            .text_color(theme.primary),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .font_medium()
                            .text_color(theme.muted_foreground)
                            .child("剩余流量"),
                    )
                    .child(Tag::secondary().outline().small().child("订阅")),
            )
            .child(match remaining.as_deref() {
                Some(remaining) => {
                    let (number, unit) = remaining.rsplit_once(' ').unwrap_or((remaining, ""));
                    h_flex()
                        .items_baseline()
                        .gap_1()
                        .child(
                            div()
                                .text_2xl()
                                .font_semibold()
                                .font_family(theme.mono_font_family.clone())
                                .child(number.to_string()),
                        )
                        .child(
                            div()
                                .pb(px(2.))
                                .text_xs()
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child(unit.to_string()),
                        )
                }
                .into_any_element(),
                None => match remaining_raw {
                    Some(raw) => div()
                        .text_lg()
                        .font_semibold()
                        .truncate()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .child(raw)
                        .into_any_element(),
                    None => div()
                        .text_xl()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child("—")
                        .into_any_element(),
                },
            })
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::Calendar)
                            .size_3()
                            .flex_shrink_0()
                            .text_color(expiry_color),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(expiry_color)
                            .child(expiry_text),
                    ),
            )
            .when(quota.is_none() && !waiting, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground.opacity(0.7))
                        .child("订阅未提供额度节点"),
                )
            })
            .child(
                div()
                    .mt_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border.opacity(0.35))
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(theme.muted_foreground.opacity(0.8))
                    .child(traffic_text),
            )
    }

    fn render_group_navigation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let sections = self.model.sidebar_sections();

        if sections.is_empty() {
            return div()
                .p_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground.opacity(0.7))
                        .child(if self.model.snapshot.is_some() {
                            "没有可用的代理组"
                        } else {
                            "正在读取代理组…"
                        }),
                )
                .into_any_element();
        }

        let mut nav = v_flex().gap(px(1.));
        for section in sections {
            nav = nav.child(
                div()
                    .px_2()
                    .pt_3()
                    .pb_1()
                    .text_xs()
                    .font_medium()
                    .text_color(theme.muted_foreground.opacity(0.75))
                    .child(section.title),
            );

            for group in section.groups {
                let name = group.name.clone();
                let selected = self.model.selected_group_name() == Some(group.name.as_str());
                let automatic = group
                    .group_kind
                    .as_ref()
                    .is_some_and(|kind| kind.is_automatic());
                let hover = theme.sidebar_accent.opacity(0.55);
                let muted = theme.muted_foreground;

                nav = nav.child(
                    h_flex()
                        .id(format!("group-row-{}", group.name))
                        .h(px(34.))
                        .px_2()
                        .gap_2()
                        .items_center()
                        .rounded(px(5.))
                        .bg(if selected {
                            theme.sidebar_accent
                        } else {
                            theme.transparent
                        })
                        .text_color(if selected {
                            theme.sidebar_accent_foreground
                        } else {
                            theme.sidebar_foreground.opacity(0.9)
                        })
                        .hover(move |this| this.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_group(name.clone(), window, cx);
                        }))
                        .child(
                            Icon::new(group_icon(&group.name))
                                .size_4()
                                .text_color(if selected { theme.primary } else { muted }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .truncate()
                                .child(group.name.clone()),
                        )
                        .when(automatic, |this| {
                            this.child(Tag::secondary().outline().small().child("自动"))
                        })
                        .when(!automatic, |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .font_family(theme.mono_font_family.clone())
                                    .text_color(muted.opacity(0.6))
                                    .child(group.members.len().to_string()),
                            )
                        }),
                );
            }
        }

        nav.into_any_element()
    }

    fn render_sidebar_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let status_color = self.status_color(cx);

        v_flex()
            .p_3()
            .gap_2()
            .border_t_1()
            .border_color(theme.sidebar_border)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(status_dot(status_color, 7.0))
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(self.connection_label()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground.opacity(0.7))
                            .child(mode_label(self.model.mode())),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(theme.muted_foreground.opacity(0.65))
                    .truncate()
                    .child(self.client.base_url().to_string()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground.opacity(0.55))
                    .child(match self.model.version() {
                        Some(version) => {
                            format!("meow {version} · 每 {POLL_INTERVAL_SECS} 秒刷新")
                        }
                        None => {
                            format!("meow-headless · 每 {POLL_INTERVAL_SECS} 秒刷新")
                        }
                    }),
            )
    }
}

fn expiry_days_left(date: &meow_core::ExpiryDate) -> i64 {
    NaiveDate::parse_from_str(&date.normalized, "%Y-%m-%d")
        .map(|date| (date - Local::now().date_naive()).num_days())
        .unwrap_or(date.days_left)
}

fn expiry_display(
    quota: Option<&Quota>,
    theme: &gpui_kit::component::Theme,
    waiting: bool,
) -> (String, Hsla) {
    if waiting {
        return ("等待数据".to_string(), theme.muted_foreground.opacity(0.7));
    }
    match quota.and_then(|quota| quota.expiry.as_ref()) {
        Some(Expiry::LongTerm) => ("长期有效".to_string(), theme.success),
        Some(Expiry::Date(date)) => {
            let days = expiry_days_left(date);
            if days < 0 {
                (format!("已过期 · {}", date.normalized), theme.danger)
            } else if days <= 7 {
                (
                    format!("{} · 剩 {} 天", date.normalized, days),
                    theme.warning,
                )
            } else {
                (
                    format!("{} · 剩 {} 天", date.normalized, days),
                    theme.muted_foreground,
                )
            }
        }
        Some(Expiry::Other(value)) => (value.clone(), theme.muted_foreground),
        None => (
            "未提供到期时间".to_string(),
            theme.muted_foreground.opacity(0.7),
        ),
    }
}

fn group_icon(name: &str) -> IconName {
    if name.contains("节点选择") {
        IconName::Network
    } else if name.contains("媒体") || name.contains("番剧") {
        IconName::ChartPie
    } else if name.contains("蒸汽") {
        IconName::Play
    } else if name.contains("电报") || name == "GLOBAL" {
        IconName::Globe
    } else {
        IconName::Folder
    }
}
