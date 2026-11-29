//! Small formatting helpers shared by the UI modules.

/// Split a leading flag emoji from a node name.
///
/// Subscriptions commonly use `🇭🇰|香港-IEPL 01`. The flag is rendered as its
/// own glyph so the text starts with the meaningful part of the name.
pub fn split_flag(name: &str) -> (Option<String>, String) {
    let mut chars = name.char_indices();
    let Some((_, first)) = chars.next() else {
        return (None, name.to_string());
    };
    let Some((second_index, second)) = chars.next() else {
        return (None, name.to_string());
    };

    if is_regional_indicator(first) && is_regional_indicator(second) {
        let flag_end = second_index + second.len_utf8();
        let flag = name[..flag_end].to_string();
        let rest = name[flag_end..]
            .trim_start_matches(['|', '｜', ' ', '-', '·', '/'])
            .trim();
        (Some(flag), rest.to_string())
    } else {
        (None, name.to_string())
    }
}

fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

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

/// A short, font-robust region code for a node or group name.
///
/// Emoji flags are not guaranteed to be present in every text fallback chain
/// (the offscreen renderer, in particular, draws tofu), so the UI uses these
/// two-letter codes instead of flag glyphs.
pub fn region_code(name: &str) -> Option<&'static str> {
    const REGIONS: &[(&str, &str)] = &[
        ("香港", "HK"),
        ("hong kong", "HK"),
        ("台湾", "TW"),
        ("台灣", "TW"),
        ("taiwan", "TW"),
        ("日本", "JP"),
        ("japan", "JP"),
        ("新加坡", "SG"),
        ("singapore", "SG"),
        ("美国", "US"),
        ("united states", "US"),
        ("韩国", "KR"),
        ("韓國", "KR"),
        ("korea", "KR"),
        ("澳门", "MO"),
        ("澳門", "MO"),
        ("macau", "MO"),
        ("英国", "UK"),
        ("united kingdom", "UK"),
        ("德国", "DE"),
        ("germany", "DE"),
        ("法国", "FR"),
        ("france", "FR"),
        ("加拿大", "CA"),
        ("canada", "CA"),
        ("澳大利亚", "AU"),
        ("australia", "AU"),
        ("乌克兰", "UA"),
        ("ukraine", "UA"),
        ("阿联酋", "AE"),
        ("italy", "IT"),
        ("意大利", "IT"),
        ("荷兰", "NL"),
        ("netherlands", "NL"),
        ("土耳其", "TR"),
        ("turkey", "TR"),
        ("印度尼西亚", "ID"),
        ("印尼", "ID"),
        ("indonesia", "ID"),
        ("马来西亚", "MY"),
        ("malaysia", "MY"),
        ("泰国", "TH"),
        ("thailand", "TH"),
        ("越南", "VN"),
        ("vietnam", "VN"),
        ("菲律宾", "PH"),
        ("philippines", "PH"),
        ("阿根廷", "AR"),
        ("argentina", "AR"),
        ("印度", "IN"),
        ("india", "IN"),
        ("巴西", "BR"),
        ("brazil", "BR"),
    ];
    let lower = name.to_lowercase();
    REGIONS
        .iter()
        .find(|(needle, _)| name.contains(needle) || lower.contains(needle))
        .map(|(_, code)| *code)
}

/// The display name of a node without its leading flag emoji.
pub fn display_name(name: &str) -> String {
    split_flag(name).1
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
            split_flag("🇭🇰|香港-IEPL 01"),
            (Some("🇭🇰".into()), "香港-IEPL 01".into())
        );
        assert_eq!(split_flag("台湾-自动"), (None, "台湾-自动".into()));
        assert_eq!(split_flag("DIRECT"), (None, "DIRECT".into()));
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
