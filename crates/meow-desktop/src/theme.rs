//! Installs the embedded Zed-inspired theme before the first window opens.

use gpui_kit::App;
use gpui_kit::component::ThemeMode;
use gpui_kit::component::theme::{Theme, ThemeRegistry};

pub const THEME_NAME: &str = "Meow Zed Dark";
const THEME_JSON: &str = include_str!("../../../assets/themes/meow-zed.json");

pub fn install(cx: &mut App) {
    if let Err(error) = ThemeRegistry::global_mut(cx).load_themes_from_str(THEME_JSON) {
        tracing::error!("failed to load embedded theme: {error:#}");
        Theme::change(ThemeMode::Dark, None, cx);
        return;
    }

    let Some(config) = ThemeRegistry::global(cx).themes().get(THEME_NAME).cloned() else {
        tracing::warn!("theme {THEME_NAME} was not registered; falling back to dark");
        Theme::change(ThemeMode::Dark, None, cx);
        return;
    };

    Theme::update(cx, |theme| theme.apply_config(&config));
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::theme::ThemeSet;

    #[test]
    fn embedded_theme_parses_and_matches_name() {
        let set: ThemeSet = serde_json::from_str(THEME_JSON).expect("valid theme JSON");
        let theme = set
            .themes
            .iter()
            .find(|theme| theme.name == THEME_NAME)
            .expect("embedded theme name");
        assert!(theme.mode.is_dark());
        assert!(theme.colors.background.is_some());
        assert_eq!(theme.colors.title_bar.as_deref(), Some("#3b414d"));
    }
}
