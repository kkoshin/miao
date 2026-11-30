//! Native macOS menu bar: app-level actions such as About, hide and quit.

use gpui_kit::*;

use crate::ui::about;

/// The user-visible app name, matching the bundle display name.
pub const APP_NAME: &str = "喵～";

gpui_kit::actions!(miao_app, [About, Hide, HideOthers, ShowAll, Quit]);

/// Bind the app-level shortcuts and handlers behind the menu bar items.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-q", Quit, None),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("alt-f4", Quit, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-h", Hide, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-alt-h", HideOthers, None),
    ]);

    cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
    cx.on_action(|_: &Hide, cx: &mut App| cx.hide());
    cx.on_action(|_: &HideOthers, cx: &mut App| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx: &mut App| cx.unhide_other_apps());
    cx.on_action(|_: &About, cx: &mut App| {
        // Menu actions dispatch from inside the target window's update; defer
        // so the About window opens after that update unwinds.
        cx.defer(about::open_about_window);
    });
}

/// The app menu shown under the application name in the macOS menu bar.
pub fn menus() -> Vec<Menu> {
    vec![Menu::new(APP_NAME).items([
        MenuItem::action("关于喵～", About),
        MenuItem::separator(),
        MenuItem::os_submenu("服务", SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action(format!("隐藏{APP_NAME}"), Hide),
        MenuItem::action("隐藏其他", HideOthers),
        MenuItem::action("显示全部", ShowAll),
        MenuItem::separator(),
        MenuItem::action(format!("退出{APP_NAME}"), Quit),
    ])]
}

#[cfg(test)]
mod tests {
    use gpui_kit::MenuItem;

    use super::{APP_NAME, menus};

    #[test]
    fn app_menu_has_about_and_quit() {
        let menus = menus();
        assert_eq!(menus.len(), 1);
        assert_eq!(menus[0].name.as_ref(), APP_NAME);
        let names: Vec<&str> = menus[0]
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action { name, .. } => Some(name.as_ref()),
                _ => None,
            })
            .collect();
        assert_eq!(names.first(), Some(&"关于喵～"));
        assert_eq!(names.last(), Some(&"退出喵～"));
    }
}
