//! Application shell: owns the model, the API client, polling and all
//! foreground task handles. Rendering is split into the `ui` modules.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::Focusable as _;
use gpui_kit::component::{
    ActiveTheme as _, IndexPath, WindowExt as _, h_flex,
    input::{InputEvent, InputState},
    list::{ListEvent, ListState},
    notification::Notification,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use miao_core::{MiaoClient, Model, Snapshot};
use miao_service::{
    AppSettings, ConnectionMode, InstallRequest, InstalledManifest, ServiceController,
    ServiceState, SubscriptionQuota, SubscriptionStatus, core_version, normalize_subscription_url,
    read_subscription_url, run_as_admin, validate_subscription_url, write_install_request,
};

use crate::ui::node_list::{NodeListDelegate, split_pending};

pub(crate) const POLL_INTERVAL_SECS: u64 = 3;
const POLL_INTERVAL: Duration = Duration::from_secs(POLL_INTERVAL_SECS);

struct SwitchBusy;
struct TestBusy;

pub struct AppBootstrap {
    pub client: Arc<MiaoClient>,
    pub settings: AppSettings,
    pub service: ServiceController,
    pub mode: ConnectionMode,
    pub external_url: String,
    pub external_secret: Option<String>,
}

pub struct MiaoApp {
    pub(crate) client: Arc<MiaoClient>,
    pub(crate) model: Model,
    pub(crate) settings: AppSettings,
    pub(crate) service: ServiceController,
    pub(crate) service_state: ServiceState,
    pub(crate) mode: ConnectionMode,
    pub(crate) external_url: String,
    pub(crate) external_secret: Option<String>,
    pub(crate) settings_window: Option<AnyWindowHandle>,
    pub(crate) subscription_input: Entity<InputState>,
    pub(crate) last_update: Option<SubscriptionStatus>,
    /// Usage from the subscription's `subscription-userinfo` header, for
    /// providers that do not embed quota info nodes in their config.
    pub(crate) service_quota: Option<SubscriptionQuota>,
    pub(crate) bundled_core_version: Option<String>,
    pub(crate) setup_busy: bool,
    pub(crate) setup_error: Option<String>,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) node_list: Entity<ListState<NodeListDelegate>>,
    pub(crate) fetching: bool,
    poll_task: Task<()>,
    refresh_tx: smol::channel::Sender<()>,
    switch_task: Option<Task<()>>,
    test_task: Option<Task<()>>,
    install_task: Option<Task<()>>,
    status_task: Task<()>,
    last_switch: Option<(String, String, Instant)>,
    _subscriptions: Vec<Subscription>,
}

impl MiaoApp {
    /// Convenience constructor for the offscreen example and UI tests.
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        client: Arc<MiaoClient>,
        initial_snapshot: Option<Snapshot>,
    ) -> Self {
        let external_url = client.base_url().to_string();
        Self::with_bootstrap(
            window,
            cx,
            AppBootstrap {
                client,
                settings: AppSettings::default(),
                service: ServiceController::external_only(),
                mode: ConnectionMode::External,
                external_url,
                external_secret: None,
            },
            initial_snapshot,
        )
    }

    pub fn with_bootstrap(
        window: &mut Window,
        cx: &mut Context<Self>,
        bootstrap: AppBootstrap,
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

        let subscription_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("粘贴 Clash / Clash Verge 订阅链接"));

        let managed_installed = bootstrap.service.managed_installed();

        let bundled_core_version = bootstrap
            .service
            .bundle
            .as_ref()
            .and_then(|bundle| core_version(&bundle.core()));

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
            cx.subscribe_in(&subscription_input, window, {
                move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        if this.setup_error.is_some() {
                            this.setup_error = None;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. }
                        if !this.subscription_input.read(cx).value().trim().is_empty() =>
                    {
                        this.install_managed(window, cx);
                    }
                    _ => {}
                }
            }),
        ];

        let (refresh_tx, _refresh_rx) = smol::channel::bounded::<()>(1);

        let mut app = Self {
            client: bootstrap.client,
            model: Model::default(),
            settings: bootstrap.settings,
            service: bootstrap.service,
            service_state: ServiceState::Checking,
            mode: bootstrap.mode,
            external_url: bootstrap.external_url,
            external_secret: bootstrap.external_secret,
            settings_window: None,
            subscription_input,
            last_update: None,
            service_quota: None,
            bundled_core_version,
            setup_busy: false,
            setup_error: None,
            search_input,
            node_list,
            fetching: initial_snapshot.is_none(),
            poll_task: Task::ready(()),
            refresh_tx,
            switch_task: None,
            test_task: None,
            install_task: None,
            status_task: Task::ready(()),
            last_switch: None,
            _subscriptions,
        };

        if let Some(snapshot) = initial_snapshot {
            app.model.apply_snapshot(snapshot);
        }
        app.sync_list(cx);
        app.restart_polling(cx);
        app.start_status_polling(cx);
        if !managed_installed {
            window.focus(&app.subscription_input.read(cx).focus_handle(cx), cx);
        }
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

    fn restart_polling(&mut self, cx: &mut Context<Self>) {
        let (refresh_tx, refresh_rx) = smol::channel::bounded(1);
        self.refresh_tx = refresh_tx;
        self.fetching = true;
        self.start_polling(cx, refresh_rx);
    }

    fn start_status_polling(&mut self, cx: &mut Context<Self>) {
        let service = self.service.clone();
        let external_url = self.external_url.clone();
        let external_secret = self.external_secret.clone();
        let check_external = self.mode == ConnectionMode::External;

        self.status_task = cx.spawn(async move |this, cx| {
            loop {
                let service = service.clone();
                let external_url = external_url.clone();
                let external_secret = external_secret.clone();
                let paths = service.paths.clone();
                let (state, last_update, quota) = cx
                    .background_spawn(async move {
                        let external = if check_external {
                            Some((external_url, external_secret))
                        } else {
                            None
                        };
                        let state = service.status(
                            external
                                .as_ref()
                                .map(|(url, secret)| (url.as_str(), secret.as_deref())),
                        );
                        let last_update = SubscriptionStatus::read(&paths.last_update_path());
                        let quota = SubscriptionQuota::read(&paths.quota_path());
                        (state, last_update, quota)
                    })
                    .await;

                let alive = this
                    .update(cx, |this, cx| {
                        this.service_state = state;
                        this.last_update = last_update;
                        this.service_quota = quota;
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }

                let executor = cx.background_executor().clone();
                executor.timer(Duration::from_secs(8)).await;
            }
        });
    }

    fn switch_client(
        &mut self,
        client: Arc<MiaoClient>,
        mode: ConnectionMode,
        cx: &mut Context<Self>,
    ) {
        self.client = client;
        self.mode = mode;
        self.model = Model::default();
        self.last_switch = None;
        self.fetching = true;
        self.sync_list(cx);
        self.restart_polling(cx);
        self.start_status_polling(cx);
        cx.notify();
    }

    pub(crate) fn install_managed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subscription = self.subscription_input.read(cx).value().trim().to_string();
        self.install_managed_with(subscription, window, cx);
    }

    pub(crate) fn paste_subscription(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        let text = text.trim();
        if text.is_empty() {
            window.push_notification(
                Notification::info("剪贴板里没有文字").title("粘贴订阅链接"),
                cx,
            );
            return;
        }

        // Providers often hand out `clash://install-config?url=...` links for
        // one-click import; show the plain URL in the field.
        let value = normalize_subscription_url(text).unwrap_or_else(|_| text.to_string());
        self.subscription_input.update(cx, |input, cx| {
            input.set_value(value, window, cx);
        });
        self.setup_error = None;
        cx.notify();
    }

    pub(crate) fn install_managed_with(
        &mut self,
        subscription: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.setup_busy {
            return;
        }

        if subscription.trim().is_empty() {
            self.setup_error = Some("请先粘贴 Clash 订阅链接".to_string());
            cx.notify();
            return;
        }

        let subscription = match normalize_subscription_url(&subscription) {
            Ok(url) => url,
            Err(error) => {
                self.setup_error = Some(short_error(&error.to_string()));
                cx.notify();
                return;
            }
        };

        let Some(bundle) = self.service.bundle.clone() else {
            window.push_notification(
                Notification::error("App 缺少内置内核资源，请重新安装 App").title("无法开启代理"),
                cx,
            );
            return;
        };

        // Rules can be edited through MCP while this window is open; reload
        // before an install so a stale in-memory copy cannot overwrite them.
        self.settings = AppSettings::load();
        let subscription_for_mirror = subscription.clone();
        let request = InstallRequest {
            subscription_url: Some(subscription),
            direct_rules: self.settings.custom_direct_rules.clone(),
            // Third-party subscriptions often name their selector group
            // differently; keep their own groups instead of failing.
            allow_missing_groups: true,
            ..InstallRequest::default()
        };
        let request_path = match write_install_request(&request) {
            Ok(path) => path,
            Err(error) => {
                window.push_notification(
                    Notification::error(short_error(&error.to_string())).title("无法安装"),
                    cx,
                );
                return;
            }
        };

        let miaoctl = bundle.miaoctl();
        self.setup_busy = true;
        self.setup_error = None;
        cx.notify();

        self.install_task = Some(cx.spawn_in(window, async move |this, cx| {
            let args = vec![
                "install".to_string(),
                "--request".to_string(),
                request_path.to_string_lossy().to_string(),
            ];
            let result = cx
                .background_spawn(async move { run_as_admin(&miaoctl, &args) })
                .await;
            let _ = std::fs::remove_file(&request_path);

            let _ = this.update_in(cx, |this, window, cx| {
                this.setup_busy = false;
                match result {
                    Ok(_) => {
                        this.setup_error = None;
                        this.remember_subscription_url(&subscription_for_mirror);
                        match MiaoClient::new(this.service.managed_api_url()) {
                            Ok(client) => {
                                this.switch_client(Arc::new(client), ConnectionMode::Managed, cx);
                                window.push_notification(
                                    Notification::success("代理已开启，正在连接").title("已就绪"),
                                    cx,
                                );
                            }
                            Err(error) => {
                                this.setup_error = Some(error.to_string());
                                window.push_notification(
                                    Notification::error(short_error(&error.to_string()))
                                        .title("连接失败"),
                                    cx,
                                );
                            }
                        }
                    }
                    Err(error) => {
                        let message = short_error(&error.to_string());
                        this.setup_error = Some(message.clone());
                        window
                            .push_notification(Notification::error(message).title("开启失败"), cx);
                        this.start_status_polling(cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// The address shown in settings. The root-owned file is canonical; when
    /// the user session cannot read it, fall back to the last address the app
    /// installed. A stale mirror cannot override a readable canonical file.
    pub(crate) fn subscription_url(&self) -> Option<String> {
        read_subscription_url(&self.service.paths.subscription_url_path())
            .ok()
            .or_else(|| self.settings.subscription_url.clone())
    }

    /// Remember the address for display without clobbering rules an agent may
    /// have changed since this window loaded.
    fn remember_subscription_url(&mut self, url: &str) {
        let mut settings = AppSettings::load();
        settings.subscription_url = Some(url.to_string());
        if let Err(error) = settings.save() {
            tracing::warn!("failed to remember subscription URL: {error}");
        }
        self.settings = settings;
    }

    /// Read the root-owned address through one administrator prompt. Older
    /// installs kept the URL only in the system directory, so this is the
    /// one-time migration path for showing it in settings.
    pub(crate) fn read_installed_subscription_url(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.setup_busy {
            return;
        }
        let path = self.service.paths.subscription_url_path();
        self.setup_busy = true;
        cx.notify();

        self.install_task = Some(cx.spawn_in(window, async move |this, cx| {
            let cat = std::path::PathBuf::from("/bin/cat");
            let result = cx
                .background_spawn(async move {
                    run_as_admin(&cat, &[path.to_string_lossy().to_string()])
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.setup_busy = false;
                match result {
                    Ok(text) => {
                        let url = text.trim().to_string();
                        match validate_subscription_url(&url) {
                            Ok(()) => {
                                this.remember_subscription_url(&url);
                                window.push_notification(
                                    Notification::success("已读取当前订阅地址").title("订阅"),
                                    cx,
                                );
                            }
                            Err(error) => window.push_notification(
                                Notification::error(short_error(&error.to_string()))
                                    .title("读取失败"),
                                cx,
                            ),
                        }
                    }
                    Err(error) => {
                        let message = short_error(&error.to_string());
                        window.push_notification(
                            Notification::error(message).title("读取订阅地址失败"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn stop_managed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup_busy {
            return;
        }
        let Some(bundle) = self.service.bundle.clone() else {
            window.push_notification(
                Notification::error("找不到内置内核资源").title("无法停止"),
                cx,
            );
            return;
        };

        let miaoctl = bundle.miaoctl();
        self.setup_busy = true;
        cx.notify();

        self.install_task = Some(cx.spawn_in(window, async move |this, cx| {
            let args = vec!["stop".to_string()];
            let result = cx
                .background_spawn(async move { run_as_admin(&miaoctl, &args) })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                this.setup_busy = false;
                match result {
                    Ok(_) => {
                        this.setup_error = None;
                        this.service_state = ServiceState::ManagedStopped {
                            manifest: this.service.manifest(),
                        };
                        let url = this.service.managed_api_url();
                        match MiaoClient::new(url) {
                            Ok(client) => {
                                this.switch_client(Arc::new(client), ConnectionMode::Managed, cx);
                            }
                            Err(error) => {
                                this.model = Model::default();
                                this.sync_list(cx);
                                this.setup_error = Some(error.to_string());
                            }
                        }
                        window.push_notification(
                            Notification::success("代理已停止").title("已停止"),
                            cx,
                        );
                    }
                    Err(error) => {
                        let message = short_error(&error.to_string());
                        this.setup_error = Some(message.clone());
                        window
                            .push_notification(Notification::error(message).title("停止失败"), cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn start_managed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup_busy {
            return;
        }
        let Some(bundle) = self.service.bundle.clone() else {
            window.push_notification(
                Notification::error("找不到内置内核资源").title("无法启动"),
                cx,
            );
            return;
        };

        let miaoctl = bundle.miaoctl();
        self.setup_busy = true;
        cx.notify();

        self.install_task = Some(cx.spawn_in(window, async move |this, cx| {
            let args = vec!["start".to_string()];
            let result = cx
                .background_spawn(async move { run_as_admin(&miaoctl, &args) })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                this.setup_busy = false;
                match result {
                    Ok(_) => {
                        window.push_notification(
                            Notification::success("正在启动内置内核").title("服务启动"),
                            cx,
                        );
                        this.start_status_polling(cx);
                    }
                    Err(error) => {
                        let message = short_error(&error.to_string());
                        this.setup_error = Some(message.clone());
                        window
                            .push_notification(Notification::error(message).title("启动失败"), cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn installed_manifest(&self) -> Option<&InstalledManifest> {
        match &self.service_state {
            ServiceState::ManagedRunning { manifest, .. } => manifest.as_ref(),
            ServiceState::ManagedStopped { manifest } => manifest.as_ref(),
            _ => None,
        }
    }

    pub(crate) fn core_update_available(&self) -> bool {
        let Some(bundled) = self.bundled_core_version.as_deref() else {
            return false;
        };
        match self.installed_manifest() {
            Some(manifest) => manifest.core_version.as_deref() != Some(bundled),
            None => false,
        }
    }

    pub(crate) fn requires_setup(&self) -> bool {
        self.mode == ConnectionMode::Managed && !self.service.managed_installed()
    }

    /// Whether the first-run setup card is the main view. There is no proxy
    /// data to navigate yet, so the sidebar is hidden in this state.
    pub(crate) fn showing_onboarding(&self) -> bool {
        self.requires_setup() || self.model.snapshot.is_none()
    }

    /// The settings window only has real content once the managed core is
    /// installed; before that it repeats the onboarding card, so its entry
    /// point stays hidden.
    pub(crate) fn settings_available(&self) -> bool {
        self.service.managed_installed()
    }

    /// The stop action is only offered while the managed proxy is running.
    pub(crate) fn can_stop_proxy(&self) -> bool {
        self.mode == ConnectionMode::Managed
            && matches!(self.service_state, ServiceState::ManagedRunning { .. })
    }

    /// The sidebar is part of the proxy browsing view: without a snapshot it
    /// would only show placeholders, so it stays hidden until data arrives.
    pub(crate) fn sidebar_visible(&self) -> bool {
        !self.requires_setup() && self.model.snapshot.is_some()
    }

    pub(crate) fn update_subscription_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup_busy {
            return;
        }
        if !self.service.managed_installed() {
            window.push_notification(
                Notification::info("内置内核尚未安装").title("无法更新订阅"),
                cx,
            );
            return;
        }
        let Some(bundle) = self.service.bundle.clone() else {
            window.push_notification(
                Notification::error("找不到内置内核资源").title("无法更新订阅"),
                cx,
            );
            return;
        };

        let miaoctl = bundle.miaoctl();
        let paths = self.service.paths.clone();
        let api = self.service.managed_api_url();
        self.setup_busy = true;
        cx.notify();

        self.install_task = Some(cx.spawn_in(window, async move |this, cx| {
            let args = vec![
                "update".to_string(),
                "--run-dir".to_string(),
                paths.root.to_string_lossy().to_string(),
                "--core".to_string(),
                paths.core_path().to_string_lossy().to_string(),
                "--api".to_string(),
                api,
            ];
            let result = cx
                .background_spawn(async move { run_as_admin(&miaoctl, &args) })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                this.setup_busy = false;
                match result {
                    Ok(_) => {
                        this.setup_error = None;
                        this.start_status_polling(cx);
                        window.push_notification(
                            Notification::success("订阅已更新").title("配置已刷新"),
                            cx,
                        );
                    }
                    Err(error) => {
                        let message = short_error(&error.to_string());
                        this.setup_error = Some(message.clone());
                        window.push_notification(
                            Notification::error(message).title("订阅更新失败"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn upgrade_managed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup_busy {
            return;
        }
        let Some(bundle) = self.service.bundle.clone() else {
            window.push_notification(
                Notification::error("找不到内置内核资源").title("无法更新"),
                cx,
            );
            return;
        };

        let miaoctl = bundle.miaoctl();
        self.setup_busy = true;
        cx.notify();

        self.install_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { run_as_admin(&miaoctl, &["upgrade".to_string()]) })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                this.setup_busy = false;
                match result {
                    Ok(_) => {
                        this.setup_error = None;
                        this.start_status_polling(cx);
                        window.push_notification(
                            Notification::success("内核已更新").title("更新完成"),
                            cx,
                        );
                    }
                    Err(error) => {
                        let message = short_error(&error.to_string());
                        this.setup_error = Some(message.clone());
                        window
                            .push_notification(Notification::error(message).title("更新失败"), cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn open_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.service.paths.log_dir();
        if let Err(error) = std::process::Command::new("/usr/bin/open")
            .arg(&path)
            .spawn()
        {
            window.push_notification(
                Notification::error(short_error(&error.to_string())).title("无法打开日志"),
                cx,
            );
        }
    }

    pub(crate) fn mode_label(&self) -> &'static str {
        match self.mode {
            ConnectionMode::Managed => "代理",
            ConnectionMode::External => "外部",
        }
    }

    pub(crate) fn service_summary(&self) -> String {
        match &self.service_state {
            ServiceState::Checking => "正在读取后台服务状态…".to_string(),
            ServiceState::External { url, version } => format!(
                "外部服务 {url}{}",
                version
                    .as_deref()
                    .map(|version| format!(" · {version}"))
                    .unwrap_or_default()
            ),
            ServiceState::ManagedRunning { .. } => "等待代理数据".to_string(),
            ServiceState::ManagedStopped { .. } => String::new(),
            ServiceState::NotInstalled => "粘贴订阅链接，一键安装并开启".to_string(),
            ServiceState::Failed { message } => message.clone(),
        }
    }

    fn apply_fetch(
        &mut self,
        snapshot: Result<Snapshot, miao_core::ApiError>,
        traffic: Result<miao_core::TrafficTotals, miao_core::ApiError>,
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
        let Some(snapshot) = self.model.snapshot.as_ref() else {
            return;
        };
        let group_name = group.name.clone();
        if let Err(error) = miao_core::validate_switch(snapshot, &group_name, &node) {
            self.clear_list_selection(window, cx);
            match error {
                miao_core::SwitchError::ReadOnlyGroup { .. } => {
                    window.push_notification(
                        Notification::info("自动组由 meow 内核管理，请在手动选择组中切换")
                            .title("只读代理组"),
                        cx,
                    );
                }
                _ => {
                    window.push_notification(
                        Notification::error("该节点不在当前代理组中").title("无法切换"),
                        cx,
                    );
                }
            }
            return;
        }
        if group.now.as_deref() == Some(node.as_str()) {
            return;
        }

        self.model.pending_switch = Some(miao_core::SwitchRequest {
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

    /// Open the settings window for the offscreen snapshot example.
    pub fn preview_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(window, cx);
    }

    /// Seed a stopped managed service for the offscreen snapshot example.
    pub fn preview_stopped(&mut self, manifest: Option<InstalledManifest>, cx: &mut Context<Self>) {
        self.poll_task = Task::ready(());
        self.status_task = Task::ready(());
        self.service_state = ServiceState::ManagedStopped { manifest };
        self.model = Model::default();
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

    /// Seed the subscription field for the offscreen snapshot example.
    pub fn preview_subscription(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.subscription_input.update(cx, |input, cx| {
            input.set_value(url, window, cx);
        });
        cx.notify();
    }

    /// Seed a traffic baseline for the offscreen snapshot example. Production
    /// code receives totals from the sequential poll loop instead.
    pub fn seed_traffic(&mut self, totals: miao_core::TrafficTotals, cx: &mut Context<Self>) {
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

pub(crate) fn short_error(message: &str) -> String {
    let mut chars = message.chars();
    let truncated: String = chars.by_ref().take(180).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

impl Render for MiaoApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let show_sidebar = self.sidebar_visible();

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(show_sidebar, |this| this.child(self.render_sidebar(cx)))
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .min_h_0()
                            .child(self.render_content(cx)),
                    ),
            )
            .when(!self.showing_onboarding(), |this| {
                this.child(self.render_status_bar(cx))
            })
    }
}

// Small helpers shared by the render modules.
impl MiaoApp {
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
        } else if matches!(self.service_state, ServiceState::NotInstalled) {
            "未开启"
        } else {
            "未连接"
        }
    }
}
