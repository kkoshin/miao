//! Render the real meow-desktop view offscreen and save it as a PNG.
//!
//! This example uses GPUI's Metal headless renderer, so it works without
//! Screen Recording permission and is useful for visual review.
//!
//! Usage:
//!   cargo run -p meow-desktop --features snapshot --example snapshot \
//!       -- http://127.0.0.1:9090 snapshot.png

use std::sync::Arc;

use gpui_kit::assets::Assets;
use gpui_kit::component::TitleBar;
use gpui_kit::test::TestWindowExt;
use gpui_kit::*;
use meow_core::MeowClient;
use meow_desktop::{MeowApp, theme};

fn main() {
    let mut args = std::env::args().skip(1);
    let api_url = args
        .next()
        .unwrap_or_else(|| "http://127.0.0.1:9090".to_string());
    let output = args.next().unwrap_or_else(|| "snapshot.png".to_string());
    let preview_group = args.next();

    let client = Arc::new(MeowClient::new(api_url.clone()).expect("valid meow API URL"));
    let (initial, initial_error) = match client.fetch_snapshot() {
        Ok(snapshot) => {
            println!("loaded live snapshot from {api_url}");
            (Some(snapshot), None)
        }
        Err(error) => {
            eprintln!("could not load live snapshot ({error}); rendering the error state");
            (None, Some(error.to_string()))
        }
    };
    let traffic = client.connections_totals().ok();

    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(Assets),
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

    let (handle, app) = cx.update(move |cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("meow desktop");
            cx.new(move |cx| MeowApp::new(window, cx, client, initial))
        })
        .expect("failed to open headless window")
    });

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

    for _ in 0..2 {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("failed to render headless frame");
    }

    let image = cx
        .capture_screenshot(handle)
        .expect("headless screenshot is unavailable");
    image.save(&output).expect("failed to save screenshot");
    println!("saved {output} ({}x{})", image.width(), image.height());
}
