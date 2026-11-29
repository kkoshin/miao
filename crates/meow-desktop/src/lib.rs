//! meow-desktop: a Zed-flavoured macOS proxy client with a built-in meow core.
//!
//! The library target exists so the offscreen `snapshot` example can render the
//! real application view without duplicating it.

pub mod app;
mod format;
pub mod theme;
mod ui;

pub use app::{AppBootstrap, MeowApp};
