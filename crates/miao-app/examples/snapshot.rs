//! Render the real miao view offscreen and save it as a PNG.
//!
//! This example uses GPUI's Metal headless renderer, so it works without
//! Screen Recording permission and is useful for visual review.
//!
//! Usage:
//!   cargo run -p miao-app --features snapshot --example snapshot \
//!       -- http://127.0.0.1:9090 snapshot.png
//!   cargo run -p miao-app --features snapshot --example snapshot \
//!       -- http://127.0.0.1:9090 settings.png settings
//!   cargo run -p miao-app --features snapshot --example snapshot \
//!       -- http://127.0.0.1:9090 onboarding.png onboarding
//!   cargo run -p miao-app --features snapshot --example snapshot \
//!       -- http://127.0.0.1:9090 stopped.png stopped
//!   cargo run -p miao-app --features snapshot --example snapshot \
//!       -- http://127.0.0.1:9090 about.png about

use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::test::TestWindowExt;
use gpui_kit::*;
use miao_app::{AppBootstrap, MiaoApp, MiaoAssets, theme};
use miao_core::MiaoClient;
use miao_service::{
    AppSettings, ConnectionMode, InstalledManifest, ServiceController, ServicePaths,
};

/// Stage a managed-looking install so the capture shows the same chrome a
/// normal user sees ("代理" instead of the developer-only "外部" badge).
fn preview_service(api_url: &str) -> ServiceController {
    let prefix = std::env::temp_dir().join("miao-snapshot-preview");
    let paths = ServicePaths::with_prefix(&prefix);
    let api_port = api_url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .and_then(|authority| authority.rsplit(':').next())
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or(9090);
    let manifest = InstalledManifest {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        core_version: Some("0.30.0".to_string()),
        installed_at_unix: 0,
        api_port,
        mixed_port: 7890,
    };
    if let Err(error) = std::fs::create_dir_all(&paths.root) {
        eprintln!(
            "could not create preview prefix ({}): {error}",
            paths.root.display()
        );
    } else if let Err(error) = std::fs::write(
        paths.manifest_path(),
        serde_json::to_vec_pretty(&manifest).expect("serialize preview manifest"),
    ) {
        eprintln!(
            "could not write preview manifest ({}): {error}",
            paths.manifest_path().display()
        );
    }
    ServiceController::new(paths, None)
}

/// A fresh prefix with no manifest or launchd plists, so the first-run card
/// renders exactly as it does on a new machine.
fn preview_fresh_service() -> ServiceController {
    let prefix = std::env::temp_dir().join("miao-snapshot-onboarding");
    let _ = std::fs::remove_dir_all(&prefix);
    ServiceController::new(ServicePaths::with_prefix(&prefix), None)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let api_url = args
        .next()
        .unwrap_or_else(|| "http://127.0.0.1:9090".to_string());
    let output = args.next().unwrap_or_else(|| "snapshot.png".to_string());
    let mut preview_group = None;
    let mut settings_mode = false;
    let mut onboarding_mode = false;
    let mut filled_mode = false;
    let mut stopped_mode = false;
    let mut about_mode = false;
    for arg in args {
        match arg.as_str() {
            "settings" => settings_mode = true,
            "onboarding" => onboarding_mode = true,
            "filled" => filled_mode = true,
            "stopped" => stopped_mode = true,
            "about" => about_mode = true,
            _ => preview_group = Some(arg),
        }
    }

    let client = Arc::new(MiaoClient::new(api_url.clone()).expect("valid meow API URL"));
    let (initial, initial_error) = if stopped_mode || onboarding_mode {
        (None, None)
    } else {
        match client.fetch_snapshot() {
            Ok(snapshot) => {
                println!("loaded live snapshot from {api_url}");
                (Some(snapshot), None)
            }
            Err(error) => {
                eprintln!("could not load live snapshot ({error}); rendering the error state");
                (None, Some(error.to_string()))
            }
        }
    };
    let traffic = if stopped_mode || onboarding_mode {
        None
    } else {
        client.connections_totals().ok()
    };

    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(MiaoAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::install(cx);
    });

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(1080.), px(720.)),
        })),
        focus: false,
        show: false,
        ..TitleBar::window_options()
    };

    let service = if onboarding_mode {
        preview_fresh_service()
    } else {
        preview_service(&api_url)
    };
    let (handle, app) = cx.update(move |cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("喵～");
            if settings_mode {
                let bootstrap = AppBootstrap {
                    client: client.clone(),
                    settings: AppSettings {
                        subscription_url: Some(
                            "https://example.test/api/v1/client/subscribe?token=preview"
                                .to_string(),
                        ),
                        ..AppSettings::default()
                    },
                    service: service.clone(),
                    mode: ConnectionMode::Managed,
                    external_url: api_url.clone(),
                    external_secret: None,
                };
                cx.new(move |cx| MiaoApp::with_bootstrap(window, cx, bootstrap, initial))
            } else {
                let bootstrap = AppBootstrap {
                    client: client.clone(),
                    settings: AppSettings::default(),
                    service: service.clone(),
                    mode: ConnectionMode::Managed,
                    external_url: api_url.clone(),
                    external_secret: None,
                };
                cx.new(move |cx| MiaoApp::with_bootstrap(window, cx, bootstrap, initial))
            }
        })
        .expect("failed to open headless window")
    });

    if stopped_mode {
        let manifest = InstalledManifest {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            core_version: Some("0.30.0".to_string()),
            installed_at_unix: 0,
            api_port: 9090,
            mixed_port: 7890,
        };
        cx.update(|cx| {
            app.update(cx, |app, cx| app.preview_stopped(Some(manifest), cx));
        });
    }

    if onboarding_mode && filled_mode {
        cx.update_window(handle, |_, window, cx| {
            app.update(cx, |app, cx| {
                app.preview_subscription(
                    "https://example.test/api/v1/client/subscribe?token=preview",
                    window,
                    cx,
                );
            });
        })
        .expect("failed to seed the subscription field");
    }

    if let Some(message) = initial_error {
        cx.update(|cx| {
            app.update(cx, |app, cx| app.preview_error(message, cx));
        });
    }
    if let Some(group) = preview_group.as_deref() {
        cx.update(|cx| {
            app.update(cx, |app, cx| app.preview_group(group, cx));
        });
    }
    if let Some(totals) = traffic {
        cx.update(|cx| {
            app.update(cx, |app, cx| app.seed_traffic(totals, cx));
        });
    }

    // Let the initial poll finish so the status bar shows a settled timestamp
    // instead of the transient "刷新中…" state.
    if !stopped_mode {
        cx.run_until_parked();
    }

    if settings_mode {
        cx.update_window(handle, |_, window, cx| {
            app.update(cx, |app, cx| app.preview_settings(window, cx));
        })
        .expect("failed to open settings window");
        // The settings window is created by a deferred task; render the main
        // window once more so the deferred open runs before capture.
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("failed to render headless frame");
        // Let the first status poll and subscription read finish so the
        // settings capture shows the same state a person would see.
        cx.run_until_parked();
    }

    if about_mode {
        cx.update(miao_app::preview_about);
        cx.run_until_parked();
    }

    let capture = if settings_mode || about_mode {
        cx.update(|cx| cx.windows().into_iter().find(|window| *window != handle))
            .expect("secondary window was not created")
    } else {
        handle
    };

    for _ in 0..2 {
        cx.update_window(capture, |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("failed to render headless frame");
    }

    let image = cx
        .capture_screenshot(capture)
        .expect("headless screenshot is unavailable");
    image.save(&output).expect("failed to save screenshot");
    println!("saved {output} ({}x{})", image.width(), image.height());
}
