//! miao: a Zed-flavoured macOS proxy client with a built-in meow core.
//!
//! The library target exists so the offscreen `snapshot` example can render the
//! real application view without duplicating it.

pub mod app;
pub mod app_menu;
pub mod assets;
mod format;
pub mod theme;
mod ui;

pub use app::{AppBootstrap, MiaoApp};
pub use assets::MiaoAssets;

/// Open the About window. The offscreen snapshot example uses this because it
/// never goes through the menu bar.
pub fn preview_about(cx: &mut gpui_kit::App) {
    ui::about::open_about_window(cx);
}
