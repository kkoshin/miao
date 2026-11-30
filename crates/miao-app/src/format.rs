//! Small formatting helpers shared by the UI modules.

pub use miao_core::{display_name, region_code};

pub fn mode_label(mode: Option<&str>) -> &'static str {
    match mode {
        Some("rule") => "规则模式",
        Some("global") => "全局模式",
        Some("direct") => "直连模式",
        Some(_) => "自定义模式",
        None => "模式未知",
    }
}

pub fn kind_label(kind: &str) -> String {
    match kind.to_ascii_lowercase().as_str() {
        "direct" => "直连".into(),
        "reject" | "rejectdrop" => "拒绝".into(),
        "pass" => "直通".into(),
        "trojan" => "Trojan".into(),
        "shadowsocks" => "Shadowsocks".into(),
        "vmess" => "VMess".into(),
        "vless" => "VLESS".into(),
        "hysteria2" => "Hysteria2".into(),
        "tuic" => "TUIC".into(),
        _ => kind.to_string(),
    }
}

/// A compact label for chain chips and status text: `TW 台湾-IEPL 01`.
pub fn region_label(name: &str) -> String {
    let display = display_name(name);
    match region_code(name) {
        Some(code) => format!("{code} {display}"),
        None => display,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_regional_flags() {
        assert_eq!(
            miao_core::split_flag("🇭🇰|香港-IEPL 01"),
            (Some("🇭🇰".into()), "香港-IEPL 01".into())
        );
        assert_eq!(
            miao_core::split_flag("台湾-自动"),
            (None, "台湾-自动".into())
        );
        assert_eq!(miao_core::split_flag("DIRECT"), (None, "DIRECT".into()));
    }

    #[test]
    fn extracts_region_codes_and_display_names() {
        assert_eq!(region_code("🇭🇰|香港-IEPL 01"), Some("HK"));
        assert_eq!(display_name("🇭🇰|香港-IEPL 01"), "香港-IEPL 01");
        assert_eq!(region_label("🇹🇼|台湾-直连"), "TW 台湾-直连");
        assert_eq!(region_code("DIRECT"), None);
        assert_eq!(region_code("🇮🇩|印度尼西亚-IEPL 01"), Some("ID"));
        assert_eq!(region_code("🇮🇳|印度-IEPL 01"), Some("IN"));
    }

    #[test]
    fn maps_known_modes() {
        assert_eq!(mode_label(Some("rule")), "规则模式");
        assert_eq!(mode_label(None), "模式未知");
        assert_eq!(mode_label(Some("global")), "全局模式");
    }
}
