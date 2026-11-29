//! Application shell: owns the model, the API client, polling and all
//! foreground task handles. Rendering is split into the `ui` modules.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::Focusable as _;
use gpui_kit::component::{
    ActiveTheme as _, IconName, IndexPath, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    list::{ListEvent, ListState},
    notification::Notification,
    v_flex,
};
use gpui_kit::*;
use meow_core::{MeowClient, Model, Snapshot};

use crate::ui::node_list::{NodeListDelegate, split_pending};

pub(crate) const POLL_INTERVAL_SECS: u64 = 3;
const POLL_INTERVAL: Duration = Duration::from_secs(POLL_INTERVAL_SECS);

struct SwitchBusy;
struct TestBusy;

pub struct MeowApp {
    pub(crate) client: Arc<MeowClient>,
    pub(crate) model: Model,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) node_list: Entity<ListState<NodeListDelegate>>,
    pub(crate) fetching: bool,
    poll_task: Task<()>,
    refresh_tx: smol::channel::Sender<()>,
    switch_task: Option<Task<()>>,
    test_task: Option<Task<()>>,
    last_switch: Option<(String, String, Instant)>,
    _subscriptions: Vec<Subscription>,
}

impl MeowApp {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        client: Arc<MeowClient>,
        initial_snapshot: Option<Snapshot>,
    ) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索节点（名称或地区）"));
        let node_list = cx.new(|cx| {
            ListState::new(NodeListDelegate::default(), window, cx)
                .selectable(true)
                .searchable(false)
        });
        // Expose the virtualized node list to keyboard navigation.
        node_list.read(cx).focus_handle(cx).tab_stop(true);

        let _subscriptions = vec![
            cx.subscribe_in(&search_input, window, {
                move |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = this.search_input.read(cx).value().to_string();
                        this.model.search = value;
                        this.sync_list(cx);
                        this.reset_list_view(window, cx);
                    }
                }
            }),
            cx.subscribe_in(&node_list, window, {
                move |this, list, event: &ListEvent, window, cx| {
                    if let ListEvent::Confirm(ix) = event
                        && let Some(row) = list.read(cx).delegate().row(ix.row).cloned()
                    {
                        this.switch_node(row.name, window, cx);
                    }
                }
            }),
        ];

        let (refresh_tx, refresh_rx) = smol::channel::bounded::<()>(1);

        let mut app = Self {
            client,
            model: Model::default(),
            search_input,
            node_list,
            fetching: initial_snapshot.is_none(),
            poll_task: Task::ready(()),
            refresh_tx,
            switch_task: None,
            test_task: None,
            last_switch: None,
            _subscriptions,
        };

        if let Some(snapshot) = initial_snapshot {
            app.model.apply_snapshot(snapshot);
        }
        app.sync_list(cx);
        app.start_polling(cx, refresh_rx);
        app
    }

    fn start_polling(&mut self, cx: &mut Context<Self>, refresh_rx: smol::channel::Receiver<()>) {
        let client = self.client.clone();
        self.poll_task = cx.spawn(async move |this, cx| {
            loop {
                let alive = this
                    .update(cx, |this, cx| {
                        this.fetching = true;
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }

                let client = client.clone();
                let (snapshot, traffic) = cx
                    .background_spawn(async move {
                        let snapshot = client.fetch_snapshot();
                        let traffic = client.connections_totals();
                        (snapshot, traffic)
                    })
                    .await;

                let alive = this
                    .update(cx, |this, cx| {
                        this.apply_fetch(snapshot, traffic, cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }

                // Wait for the next scheduled poll, or wake immediately when
                // a user action (refresh/switch) asks for a new snapshot.
                let executor = cx.background_executor().clone();
                let rx = refresh_rx.clone();
                let _ = smol::future::or(
                    async move {
                        executor.timer(POLL_INTERVAL).await;
                        false
                    },
                    async move { rx.recv().await.is_ok() },
                )
                .await;
            }
        });
    }

    fn apply_fetch(
        &mut self,
        snapshot: Result<Snapshot, meow_core::ApiError>,
        traffic: Result<meow_core::TrafficTotals, meow_core::ApiError>,
        cx: &mut Context<Self>,
    ) {
        self.fetching = false;
        match snapshot {
            Ok(snapshot) => self.model.apply_snapshot(snapshot),
            Err(error) => self.model.mark_disconnected(error.to_string()),
        }
        self.reconcile_optimistic_selection();
        self.model
            .apply_traffic(traffic.map_err(|error| error.to_string()), Instant::now());
        self.sync_list(cx);
        cx.notify();
    }

    /// Request a snapshot now. Polling itself is sequential: the loop either
    /// finishes its current request or wakes from its wait and fetches again.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.fetching = true;
        // The channel holds one pending wake-up; a full queue already means
        // "refresh as soon as the current request finishes".
        let _ = self.refresh_tx.try_send(());
        cx.notify();
    }

    pub(crate) fn switch_node(
        &mut self,
        node: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.model.pending_switch.is_some() {
            self.clear_list_selection(window, cx);
            window.push_notification(
                Notification::info("正在切换节点，请稍候").id::<SwitchBusy>(),
                cx,
            );
            return;
        }
        let Some(group) = self.model.selected_group() else {
            return;
        };
        if !group.is_selector() {
            self.clear_list_selection(window, cx);
            window.push_notification(
                Notification::info("自动组由 meow 内核管理，请在手动选择组中切换")
                    .title("只读代理组"),
                cx,
            );
            return;
        }
        let group_name = group.name.clone();
        if meow_core::is_info_node(&node) || !group.members.iter().any(|member| member == &node) {
            self.clear_list_selection(window, cx);
            window.push_notification(
                Notification::error("该节点不在当前代理组中").title("无法切换"),
                cx,
            );
            return;
        }
        if group.now.as_deref() == Some(node.as_str()) {
            return;
        }

        self.model.pending_switch = Some(meow_core::SwitchRequest {
            group: group_name.clone(),
            node: node.clone(),
        });
        self.sync_list(cx);
        cx.notify();

        let client = self.client.clone();
        let request_group = group_name;
        let group_for_toast = request_group.clone();
        let request_node = node.clone();
        let toast_node = node.clone();

        self.switch_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { client.switch_proxy(&request_group, &request_node) })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                this.model.pending_switch = None;
                match result {
                    Ok(()) => {
                        this.model
                            .apply_optimistic_selection(&group_for_toast, &toast_node);
                        this.last_switch =
                            Some((group_for_toast.clone(), toast_node.clone(), Instant::now()));
                        window.push_notification(
                            Notification::success(format!(
                                "已切换至 {}",
                                crate::format::region_label(&toast_node)
                            ))
                            .title("节点已更新"),
                            cx,
                        );
                        this.refresh(cx);
                    }
                    Err(error) => {
                        this.clear_list_selection(window, cx);
                        window.push_notification(
                            Notification::error(short_error(&error.to_string())).title("切换失败"),
                            cx,
                        );
                    }
                }
                this.sync_list(cx);
                cx.notify();
            });
        }));
    }

    pub(crate) fn test_selected_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.testing_group.is_some() {
            window.push_notification(
                Notification::info("已有测速任务在进行，请稍候").id::<TestBusy>(),
                cx,
            );
            return;
        }
        let Some(group) = self.model.selected_group() else {
            return;
        };
        if !group.is_selector() {
            window.push_notification(
                Notification::info("自动组由内核负责测速，只读组不提供手动测速")
                    .title("只读代理组"),
                cx,
            );
            return;
        }
        let group_name = group.name.clone();
        let member_total = group.members.len();

        self.model.set_testing_group(Some(group_name.clone()));
        self.sync_list(cx);
        cx.notify();

        let client = self.client.clone();
        let request_group = group_name.clone();
        let result_group = group_name;

        self.test_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { client.group_delay(&request_group) })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                this.model.set_testing_group(None);
                match result {
                    Ok(results) => {
                        let count = results.len();
                        this.model.apply_latency_results(&result_group, &results);
                        window.push_notification(
                            Notification::success(format!(
                                "测速完成 · 成功 {count} / {member_total} 个节点"
                            ))
                            .title(result_group.clone()),
                            cx,
                        );
                    }
                    Err(error) => {
                        window.push_notification(
                            Notification::error(short_error(&error.to_string())).title("测速失败"),
                            cx,
                        );
                    }
                }
                this.sync_list(cx);
                cx.notify();
            });
        }));
    }

    pub(crate) fn select_group(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model.select_group(name);
        let search = self.search_input.clone();
        cx.defer_in(window, move |_this, window, cx| {
            search.update(cx, |state, cx| {
                state.set_value("", window, cx);
            });
        });
        self.sync_list(cx);
        self.reset_list_view(window, cx);
    }

    /// Preview helper for the offscreen snapshot example and UI tests.
    pub fn preview_group(&mut self, name: &str, cx: &mut Context<Self>) {
        self.model.select_group(name);
        self.sync_list(cx);
        cx.notify();
    }

    /// Seed a connection error for the offscreen snapshot example.
    pub fn preview_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.fetching = false;
        self.model.mark_disconnected(message);
        self.sync_list(cx);
        cx.notify();
    }

    /// Seed a traffic baseline for the offscreen snapshot example. Production
    /// code receives totals from the sequential poll loop instead.
    pub fn seed_traffic(&mut self, totals: meow_core::TrafficTotals, cx: &mut Context<Self>) {
        self.model
            .traffic
            .apply_totals(totals.download, totals.upload, Instant::now());
        cx.notify();
    }

    pub(crate) fn sync_list(&mut self, cx: &mut Context<Self>) {
        let rows = self.model.node_rows();
        let active = self
            .model
            .selected_group()
            .and_then(|group| group.now.clone());
        let pending = split_pending(&self.model);
        let testing = self
            .model
            .selected_group_name()
            .is_some_and(|group| self.model.is_testing_group(group));
        let searching = !self.model.search.trim().is_empty();

        self.node_list.update(cx, |state, cx| {
            state
                .delegate_mut()
                .set_rows(rows, active, pending, testing, searching);
            cx.notify();
        });
    }

    fn reconcile_optimistic_selection(&mut self) {
        let Some((group, node, at)) = self.last_switch.clone() else {
            return;
        };
        if at.elapsed() > Duration::from_secs(5) {
            self.last_switch = None;
            return;
        }
        let server_now = self
            .model
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.group(&group))
            .and_then(|group| group.now.clone());
        if server_now.as_deref() == Some(node.as_str()) {
            self.last_switch = None;
        } else {
            self.model.apply_optimistic_selection(&group, &node);
        }
    }

    fn clear_list_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.node_list.update(cx, |state, cx| {
            state.set_selected_index(None, window, cx);
            cx.notify();
        });
    }

    fn reset_list_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.node_list.update(cx, |state, cx| {
            state.set_selected_index(None, window, cx);
            state.scroll_to_item(IndexPath::default(), ScrollStrategy::Top, window, cx);
            cx.notify();
        });
    }
}

fn short_error(message: &str) -> String {
    let mut chars = message.chars();
    let truncated: String = chars.by_ref().take(180).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

impl Render for MeowApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .min_h_0()
                            .child(self.render_content(cx)),
                    ),
            )
            .child(self.render_status_bar(cx))
    }
}

// Small helpers shared by the render modules.
impl MeowApp {
    pub(crate) fn status_color(&self, cx: &Context<Self>) -> Hsla {
        if self.model.connected {
            cx.theme().success
        } else if self.model.snapshot.is_some() || self.model.last_error.is_none() {
            cx.theme().warning
        } else {
            cx.theme().danger
        }
    }

    pub(crate) fn connection_label(&self) -> &'static str {
        if self.model.connected {
            "已连接"
        } else if self.model.snapshot.is_some() {
            "连接中断"
        } else if self.fetching {
            "连接中"
        } else {
            "未连接"
        }
    }

    pub(crate) fn refresh_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("refresh")
            .ghost()
            .small()
            .icon(IconName::RefreshCw)
            .loading(self.fetching)
            .tooltip("刷新 meow API")
            .accessibility_label("刷新 meow API")
            .on_click(cx.listener(|this, _, _window, cx| {
                this.refresh(cx);
            }))
    }
}
