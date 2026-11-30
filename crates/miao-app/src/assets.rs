//! Application asset source: gpui-kit's icon catalog plus miao's own artwork.

use std::borrow::Cow;

use gpui_kit::assets::Assets;
use gpui_kit::{AssetSource, Result, SharedString};

/// Embedded path of the app icon, served to the About dialog and any other
/// view that wants the product mark.
pub(crate) const APP_ICON_PATH: &str = "miao/AppIcon.png";

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/AppIcon.png");

/// Serves the whole gpui-kit asset catalog and miao's embedded artwork.
pub struct MiaoAssets;

impl AssetSource for MiaoAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == APP_ICON_PATH {
            return Ok(Some(Cow::Borrowed(APP_ICON_PNG)));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut entries = Assets.list(path)?;
        if APP_ICON_PATH.starts_with(path) {
            entries.push(APP_ICON_PATH.into());
        }
        entries.sort();
        entries.dedup();
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_the_app_icon_and_kit_icons() {
        let assets = MiaoAssets;
        let icon = assets
            .load(APP_ICON_PATH)
            .expect("load app icon")
            .expect("app icon is present");
        assert!(icon.starts_with(b"\x89PNG"));
        let kit_icon = assets
            .load("icons/search.svg")
            .expect("load kit icon")
            .expect("kit icon is present");
        assert!(!kit_icon.is_empty());
    }
}
