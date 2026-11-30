//! Region recognition for node names.
//!
//! Subscriptions encode the region in the node name (often behind a flag
//! emoji). The desktop UI and the agent-facing CLI share this table so a
//! `--region TW` lookup resolves exactly like the badges shown in the app.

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

/// A short, font-robust region code for a node or group name.
///
/// Emoji flags are not guaranteed to be present in every text fallback chain
/// (the offscreen renderer, in particular, draws tofu), so the UI uses these
/// two-letter codes instead of flag glyphs.
pub fn region_code(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    REGIONS
        .iter()
        .find(|(needle, _)| name.contains(needle) || lower.contains(needle))
        .map(|(_, code)| *code)
}

/// Whether a node belongs to the region named by `query`.
///
/// Accepts a two-letter code (`TW`, `hk`), a localized name (`台湾`, `香港`)
/// or its English spelling (`taiwan`, `hong kong`). A query that resolves to a
/// known region is matched by code, so `印度` never matches `印度尼西亚` and
/// `US` never matches `australia`; other text falls back to a name search.
pub fn region_matches(name: &str, query: &str) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return false;
    }

    if let Some(code) = query_region_code(query) {
        return region_code(name) == Some(code);
    }

    name.to_lowercase().contains(&query.to_lowercase())
}

fn query_region_code(query: &str) -> Option<&'static str> {
    if query.len() == 2 && query.chars().all(|c| c.is_ascii_alphabetic()) {
        let upper = query.to_ascii_uppercase();
        return REGIONS
            .iter()
            .find(|(_, code)| *code == upper)
            .map(|(_, code)| *code);
    }

    if let Some(code) = region_code(query) {
        return Some(code);
    }

    // Allow English prefixes such as `taiw`, `sing` or `hong` to resolve to
    // their region even when the node itself uses the localized name.
    let lower = query.to_lowercase();
    if lower.len() >= 3 && lower.chars().all(|c| c.is_ascii_alphabetic()) {
        return REGIONS
            .iter()
            .find(|(needle, _)| needle.is_ascii() && needle.starts_with(&lower))
            .map(|(_, code)| *code);
    }

    None
}

/// The display name of a node without its leading flag emoji.
pub fn display_name(name: &str) -> String {
    split_flag(name).1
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
        assert_eq!(region_code("DIRECT"), None);
        assert_eq!(region_code("🇮🇩|印度尼西亚-IEPL 01"), Some("ID"));
        assert_eq!(region_code("🇮🇳|印度-IEPL 01"), Some("IN"));
    }

    #[test]
    fn matches_codes_localized_and_english_names() {
        for query in ["HK", "hk", "香港", "hong kong"] {
            assert!(region_matches("🇭🇰|香港-IEPL 01", query), "query {query}");
        }
        assert!(region_matches("台湾-自动", "TW"));
        assert!(region_matches("🇹🇼|台湾-直连", "台湾"));
        assert!(region_matches("🇹🇼|台湾-直连", "taiw"));
        assert!(!region_matches("🇯🇵|日本-IEPL 01", "taiwan"));
        assert!(!region_matches("DIRECT", "TW"));
        assert!(!region_matches("香港-IEPL 01", ""));
    }

    #[test]
    fn codes_do_not_match_overlapping_names() {
        // "australia" contains the letters "us"; "印度尼西亚" contains "印度".
        assert!(!region_matches("🇦🇺|澳大利亚-IEPL 01", "US"));
        assert!(!region_matches("🇮🇩|印度尼西亚-IEPL 01", "印度"));
        assert!(region_matches("🇮🇳|印度-IEPL 01", "印度"));
        assert!(region_matches("🇦🇺|澳大利亚-IEPL 01", "AU"));
    }
}
