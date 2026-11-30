//! Parsing of the quota information that Clash-style subscriptions encode as
//! extra proxy entries (for example `剩余流量：4.5 GB` and `套餐到期：长期有效`).
//!
//! The meow API exposes these entries as regular proxies. They must never be
//! shown as selectable nodes, so the same module owns the detection predicate.

use std::fmt;

use chrono::{Local, NaiveDate};

/// Keywords whose value is the remaining traffic amount. Order matters: the
/// more specific phrase has to win over its prefix.
const REMAINING_KEYS: &[&str] = &[
    "剩余流量",
    "流量剩余",
    "可用流量",
    "套餐剩余",
    "剩余额度",
    "剩余额",
    "remaining traffic",
    "traffic remaining",
    "remaining data",
    "remaining quota",
    "remaining balance",
    "remaining",
];

/// Keywords whose value is the expiration date.
const EXPIRY_KEYS: &[&str] = &[
    "套餐到期",
    "到期时间",
    "到期日期",
    "过期时间",
    "过期日期",
    "截止日期",
    "有效期至",
    "有效期",
    "到期",
    "过期",
    "expiration",
    "expires at",
    "expires",
    "expired",
    "expiry",
    "expire",
    "valid until",
];

const INFO_MARKERS_ZH: &[&str] = &[
    "剩余流量",
    "流量剩余",
    "可用流量",
    "套餐剩余",
    "剩余额度",
    "套餐到期",
    "到期时间",
    "到期日期",
    "到期",
    "过期时间",
    "过期日期",
    "过期",
    "剩余额",
    "截止日期",
    "已用流量",
    "总流量",
    "距离下次重置",
    "流量重置",
    "重置流量",
    "订阅到期",
    "订阅地址",
    "官方网站",
    "官网地址",
    "有效期",
];

const INFO_MARKERS_EN: &[&str] = &[
    "remaining traffic",
    "traffic remaining",
    "remaining data",
    "remaining quota",
    "remaining balance",
    "used traffic",
    "total traffic",
    "traffic reset",
    "data reset",
    "subscription expired",
    "subscription url",
    "expiration date",
    "expiry date",
    "expire date",
    "expires at",
    "expired",
    "valid until",
    "official website",
];

/// A parsed subscription quota. At least one field is present on a `Quota`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quota {
    pub remaining: Option<TrafficAmount>,
    pub expiry: Option<Expiry>,
    pub remaining_raw: Option<String>,
    pub expiry_raw: Option<String>,
}

impl Quota {
    pub fn is_empty(&self) -> bool {
        self.remaining.is_none()
            && self.expiry.is_none()
            && self.remaining_raw.is_none()
            && self.expiry_raw.is_none()
    }

    /// Build a quota from the `subscription-userinfo` header that Clash-style
    /// subscriptions send (`upload=…; download=…; total=…; expire=…`), for
    /// providers that do not embed quota info nodes in their configuration.
    pub fn from_subscription_usage(
        upload: u64,
        download: u64,
        total: u64,
        expire_unix: Option<i64>,
    ) -> Self {
        Self::from_subscription_usage_at(
            upload,
            download,
            total,
            expire_unix,
            Local::now().date_naive(),
        )
    }

    /// Date-injectable variant used by tests.
    pub fn from_subscription_usage_at(
        upload: u64,
        download: u64,
        total: u64,
        expire_unix: Option<i64>,
        today: NaiveDate,
    ) -> Self {
        let mut quota = Quota::default();

        if total == 0 {
            // Clash clients treat a zero total as unlimited.
            quota.remaining_raw = Some("不限".to_string());
        } else {
            let used = upload.saturating_add(download);
            quota.remaining = Some(amount_from_bytes(total.saturating_sub(used)));
        }

        match expire_unix {
            Some(timestamp) if timestamp > 0 => {
                if let Some(datetime) =
                    chrono::DateTime::<chrono::Utc>::from_timestamp(timestamp, 0)
                {
                    let date = datetime.with_timezone(&Local).date_naive();
                    let normalized = date.format("%Y-%m-%d").to_string();
                    quota.expiry = Some(Expiry::Date(ExpiryDate {
                        normalized: normalized.clone(),
                        days_left: (date - today).num_days(),
                    }));
                    quota.expiry_raw = Some(normalized);
                }
            }
            Some(_) => {
                quota.expiry = Some(Expiry::LongTerm);
                quota.expiry_raw = Some("长期有效".to_string());
            }
            None => {}
        }

        quota
    }
}

fn amount_from_bytes(bytes: u64) -> TrafficAmount {
    const UNITS: &[(&str, f64)] = &[
        ("TB", 1_099_511_627_776.0),
        ("GB", 1_073_741_824.0),
        ("MB", 1_048_576.0),
        ("KB", 1024.0),
    ];
    for (unit, divisor) in UNITS {
        let value = bytes as f64 / divisor;
        if value >= 0.995 {
            return TrafficAmount {
                value: (value * 100.0).round() / 100.0,
                unit: unit.to_string(),
            };
        }
    }
    TrafficAmount {
        value: bytes as f64,
        unit: "B".to_string(),
    }
}

/// A traffic amount as printed by the subscription, e.g. `4.5 GB`.
#[derive(Debug, Clone, PartialEq)]
pub struct TrafficAmount {
    pub value: f64,
    pub unit: String,
}

impl fmt::Display for TrafficAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = format_number(self.value);
        write!(f, "{value} {}", self.unit)
    }
}

fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    if value > 0.0 && value < 0.01 {
        let mut text = format!("{value:.4}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        return text;
    }

    let rounded = (value * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < f64::EPSILON {
        format!("{:.0}", rounded)
    } else {
        let mut text = format!("{rounded:.2}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expiry {
    /// `长期有效`, `永久有效`, `lifetime`, ...
    LongTerm,
    Date(ExpiryDate),
    /// A provider-specific value the app cannot interpret. Preserve it so the
    /// UI can still show what the subscription said.
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpiryDate {
    /// Normalized `YYYY-MM-DD`.
    pub normalized: String,
    /// Days from today. Negative values mean the subscription already expired.
    pub days_left: i64,
}

/// Parse quota information from all proxy names.
pub fn parse_quota<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Quota> {
    parse_quota_at(names, Local::now().date_naive())
}

/// Date-injectable variant used by tests.
pub fn parse_quota_at<'a>(
    names: impl IntoIterator<Item = &'a str>,
    today: NaiveDate,
) -> Option<Quota> {
    let mut quota = Quota::default();

    for name in names {
        if quota.remaining.is_none()
            && let Some(value) = remaining_value(name)
        {
            if let Some(amount) = parse_amount(value) {
                quota.remaining = Some(amount);
            }
            // Keep the provider's text even when the amount is not numeric
            // (unlimited, percentage, negative, ...) so the card can show it.
            quota.remaining_raw = Some(value.to_string());
        }

        if quota.expiry.is_none()
            && let Some(value) = value_after(name, EXPIRY_KEYS)
            && !value.is_empty()
        {
            quota.expiry = Some(parse_expiry_value(value, today));
            quota.expiry_raw = Some(value.to_string());
        }
    }

    (!quota.is_empty()).then_some(quota)
}

/// Whether a proxy name is subscription metadata rather than a selectable node.
pub fn is_info_node(name: &str) -> bool {
    if INFO_MARKERS_ZH.iter().any(|marker| name.contains(marker)) {
        return true;
    }

    if name.starts_with("官网") {
        let rest = name.trim_start_matches("官网");
        if rest.is_empty()
            || rest.starts_with([':', '：', ' ', '|', '｜', '-', '—', '（', '('])
            || rest.starts_with("地址")
            || rest.starts_with("网站")
        {
            return true;
        }
    }

    let lower = name.to_lowercase();
    INFO_MARKERS_EN.iter().any(|marker| lower.contains(marker))
        || lower.starts_with("traffic:")
        || lower.starts_with("traffic：")
        || lower.starts_with("remaining:")
        || lower.starts_with("remaining：")
        || lower.starts_with("流量:")
        || lower.starts_with("流量：")
        || lower.starts_with("expire:")
        || lower.starts_with("expires:")
        || lower.starts_with("website:")
}

fn remaining_value(name: &str) -> Option<&str> {
    if let Some(value) = value_after(name, REMAINING_KEYS) {
        return Some(value);
    }
    // A bare `Traffic:` prefix is a remaining amount, but `Used Traffic:` and
    // `Total Traffic:` must not fall into this branch.
    let trimmed = name.trim_start();
    for prefix in ["traffic:", "traffic：", "流量:", "流量："] {
        if find_ignore_ascii_case(trimmed, prefix) == Some(0)
            && let Some(rest) = trimmed.get(prefix.len()..)
        {
            let value = trim_value(rest);
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

fn value_after<'a>(name: &'a str, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(position) = find_ignore_ascii_case(name, key) {
            let start = position + key.len();
            if let Some(value) = name.get(start..) {
                let value = trim_value(value);
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }
    None
}

/// Find `needle` in `haystack` without allocating a lowercased copy, so the
/// returned byte offset is always a boundary in the original string. Only
/// ASCII case is folded; Chinese keywords compare exactly. This matters for
/// names containing characters such as `İ` whose lowercase form has a
/// different byte length.
fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }

    for (index, _) in haystack.char_indices() {
        let mut rest = haystack[index..].chars();
        let mut matched = true;
        for expected in needle.chars() {
            let Some(actual) = rest.next() else {
                matched = false;
                break;
            };
            if !actual.eq_ignore_ascii_case(&expected) {
                matched = false;
                break;
            }
        }
        if matched {
            return Some(index);
        }
    }
    None
}

fn trim_value(value: &str) -> &str {
    value
        .trim_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    ':' | '：' | '=' | '|' | '｜' | '(' | ')' | '（' | '）' | ',' | '，' | '、'
                )
        })
        .trim()
}

fn parse_amount(value: &str) -> Option<TrafficAmount> {
    for (start, c) in value.char_indices() {
        if !c.is_ascii_digit() {
            continue;
        }
        // Only start at the first digit of a numeric token. This avoids
        // re-reading the tail of a negative or percent-prefixed number.
        let prefix = value[..start].trim_end();
        if prefix.chars().next_back().is_some_and(|previous| {
            previous.is_ascii_digit() || matches!(previous, '.' | ',' | '-' | '−')
        }) || prefix.ends_with(['-', '−', '–', '—'])
        {
            continue;
        }
        if let Some(amount) = parse_amount_at(&value[start..]) {
            return Some(amount);
        }
    }
    None
}

fn parse_amount_at(rest: &str) -> Option<TrafficAmount> {
    let mut number_end = 0;
    for (index, c) in rest.char_indices() {
        if c.is_ascii_digit() || c == '.' || c == ',' {
            number_end = index + c.len_utf8();
        } else {
            break;
        }
    }

    let raw_number = rest.get(..number_end)?.trim_end_matches([',', '.']);
    let number: f64 = normalize_decimal(raw_number)?.parse().ok()?;
    if !number.is_finite() || number < 0.0 {
        return None;
    }

    let unit_text: String = rest[number_end..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    let unit = normalize_unit(&unit_text)?;

    Some(TrafficAmount {
        value: number,
        unit,
    })
}

fn normalize_decimal(raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    if raw.contains('.') {
        // A dot is the decimal separator, so commas are thousands separators.
        return Some(raw.replace(',', ""));
    }
    if let Some(position) = raw.find(',') {
        let after = &raw[position + 1..];
        if !after.contains(',') && after.len() <= 2 {
            // Decimal comma: 4,5 GB.
            return Some(raw.replace(',', "."));
        }
        // Thousands separators: 1,024 GB.
        return Some(raw.replace(',', ""));
    }
    Some(raw.to_string())
}

fn normalize_unit(unit: &str) -> Option<String> {
    let unit = unit.to_ascii_uppercase();
    let normalized = match unit.as_str() {
        "B" => "B",
        "K" | "KB" => "KB",
        "M" | "MB" => "MB",
        "G" | "GB" => "GB",
        "T" | "TB" => "TB",
        "P" | "PB" => "PB",
        "KIB" => "KiB",
        "MIB" => "MiB",
        "GIB" => "GiB",
        "TIB" => "TiB",
        _ => return None,
    };
    Some(normalized.to_string())
}

fn parse_expiry_value(value: &str, today: NaiveDate) -> Expiry {
    let value = trim_expiry_label(value);
    let lower = value.to_lowercase();

    if [
        "长期",
        "永久",
        "终身",
        "不限时",
        "无限期",
        "lifetime",
        "long-term",
        "long term",
        "permanent",
        "unlimited",
        "never",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        return Expiry::LongTerm;
    }

    if let Some(date) = parse_date(value) {
        return Expiry::Date(ExpiryDate {
            normalized: date.format("%Y-%m-%d").to_string(),
            days_left: (date - today).num_days(),
        });
    }

    Expiry::Other(value.to_string())
}

fn trim_expiry_label(value: &str) -> &str {
    let value = value
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：' | '-' | '—' | '–'));
    let lower = value.to_ascii_lowercase();
    for label in ["date", "日期"] {
        if lower.starts_with(label) {
            return value[label.len()..].trim_matches(|c: char| {
                c.is_whitespace() || matches!(c, ':' | '：' | '-' | '—' | '–')
            });
        }
    }
    value
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    let value = value.trim();

    // Subscription panels sometimes expose the expiry as a Unix timestamp.
    if value.chars().all(|c| c.is_ascii_digit()) && (value.len() == 10 || value.len() == 13) {
        let raw: i64 = value.parse().ok()?;
        let seconds = if value.len() == 13 { raw / 1000 } else { raw };
        let parsed = chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0)?;
        return Some(parsed.with_timezone(&Local).date_naive());
    }

    for format in ["%Y-%m-%d", "%Y/%m/%d", "%Y.%m.%d"] {
        if let Some(prefix) = take_chars(value, 10)
            && let Ok(date) = NaiveDate::parse_from_str(prefix, format)
        {
            return Some(date);
        }
        if let Some(token) = value.split_whitespace().next()
            && let Ok(date) = NaiveDate::parse_from_str(token, format)
        {
            return Some(date);
        }
    }

    if value.len() == 8
        && value.chars().all(|c| c.is_ascii_digit())
        && let Ok(date) = NaiveDate::parse_from_str(value, "%Y%m%d")
    {
        return Some(date);
    }

    let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(end) = compact.find('日') {
        let end = end + '日'.len_utf8();
        if let Some(prefix) = compact.get(..end)
            && let Ok(date) = NaiveDate::parse_from_str(prefix, "%Y年%m月%d日")
        {
            return Some(date);
        }
    }
    if let Some(end) = value.find('日') {
        let end = end + '日'.len_utf8();
        if let Some(prefix) = value.get(..end)
            && let Ok(date) = NaiveDate::parse_from_str(prefix, "%Y年%m月%d日")
        {
            return Some(date);
        }
    }

    None
}

fn take_chars(value: &str, count: usize) -> Option<&str> {
    let end = value.char_indices().nth(count).map(|(index, _)| index)?;
    // `nth(count)` is the boundary after `count` characters only when the
    // string is long enough; otherwise fall back to the whole string.
    value.get(..end).or_else(|| value.get(..))
}

/// Parse a subscription quota from raw JSON that has not been turned into a
/// `Snapshot` yet. Shared by the client and tests.
pub fn quota_from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Quota> {
    parse_quota(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn parses_chinese_quota_nodes() {
        let quota = parse_quota_at(
            ["剩余流量：4.5 GB", "套餐到期：长期有效", "🇭🇰|香港-IEPL 01"],
            date(2026, 11, 29),
        )
        .unwrap();

        assert_eq!(quota.remaining.unwrap().to_string(), "4.5 GB");
        assert_eq!(quota.expiry, Some(Expiry::LongTerm));
    }

    #[test]
    fn accepts_ascii_colons_and_missing_spaces() {
        let quota = parse_quota_at(
            ["Traffic: 1024MB", "Expires: 2026/12/31"],
            date(2026, 11, 29),
        )
        .unwrap();

        let remaining = quota.remaining.unwrap();
        assert_eq!(remaining.value, 1024.0);
        assert_eq!(remaining.unit, "MB");
        assert_eq!(
            quota.expiry,
            Some(Expiry::Date(ExpiryDate {
                normalized: "2026-12-31".into(),
                days_left: 32
            }))
        );
    }

    #[test]
    fn parses_chinese_date_and_time_suffix() {
        let quota =
            parse_quota_at(["到期时间：2027年1月5日 12:00:00"], date(2026, 11, 29)).unwrap();
        assert_eq!(
            quota.expiry,
            Some(Expiry::Date(ExpiryDate {
                normalized: "2027-01-05".into(),
                days_left: 37
            }))
        );
    }

    #[test]
    fn accepts_more_panel_variants() {
        let quota = parse_quota_at(
            ["可用流量：1,024.5 GiB", "到期日期：2027-01-31"],
            date(2026, 11, 29),
        )
        .unwrap();
        let remaining = quota.remaining.unwrap();
        assert_eq!(remaining.value, 1024.5);
        assert_eq!(remaining.unit, "GiB");
        assert!(matches!(quota.expiry, Some(Expiry::Date(_))));
    }

    #[test]
    fn accepts_decimal_comma() {
        let amount = parse_amount("4,5 GB").unwrap();
        assert_eq!(amount.value, 4.5);
        assert_eq!(amount.unit, "GB");
        assert_eq!(parse_amount("1,024 GB").unwrap().value, 1024.0);
    }

    #[test]
    fn accepts_unix_expiry() {
        // 2026-12-31 00:00:00 UTC
        let quota = parse_quota_at(["Expires: 1798675200"], date(2026, 11, 29)).unwrap();
        assert!(matches!(quota.expiry, Some(Expiry::Date(_))));
    }

    #[test]
    fn unicode_case_mapping_never_panics() {
        let quota = parse_quota_at(["İ剩余流量：4.5 GB"], date(2026, 11, 29)).unwrap();
        assert_eq!(quota.remaining.unwrap().to_string(), "4.5 GB");

        let quota = parse_quota_at(["ẞ套餐到期：长期有效"], date(2026, 11, 29)).unwrap();
        assert_eq!(quota.expiry, Some(Expiry::LongTerm));
    }

    #[test]
    fn keeps_raw_remaining_when_not_numeric() {
        let quota = parse_quota_at(["剩余流量：不限"], date(2026, 11, 29)).unwrap();
        assert!(quota.remaining.is_none());
        assert_eq!(quota.remaining_raw.as_deref(), Some("不限"));
        assert!(!quota.is_empty());

        let quota = parse_quota_at(["剩余流量：-4.5 GB"], date(2026, 11, 29)).unwrap();
        assert!(quota.remaining.is_none());
        assert_eq!(quota.remaining_raw.as_deref(), Some("-4.5 GB"));
    }

    #[test]
    fn used_and_total_traffic_are_not_remaining_quota() {
        let quota = parse_quota_at(
            [
                "Used Traffic: 20 GB",
                "Total Traffic: 100 GB",
                "剩余流量：4.5 GB",
            ],
            date(2026, 11, 29),
        )
        .unwrap();
        assert_eq!(quota.remaining.unwrap().to_string(), "4.5 GB");

        let only_metadata = parse_quota_at(
            [
                "Used Traffic: 20 GB",
                "Total Traffic: 100 GB",
                "Traffic Reset: 2026-12-01",
            ],
            date(2026, 11, 29),
        );
        assert!(only_metadata.is_none());
    }

    #[test]
    fn skips_percentage_and_finds_the_unit_amount() {
        let quota = parse_quota_at(["剩余流量：20% (4.5 GB)"], date(2026, 11, 29)).unwrap();
        assert_eq!(quota.remaining.unwrap().to_string(), "4.5 GB");
    }

    #[test]
    fn tiny_nonzero_amount_does_not_render_as_zero() {
        assert_eq!(
            TrafficAmount {
                value: 0.004,
                unit: "GB".into()
            }
            .to_string(),
            "0.004 GB"
        );
    }

    #[test]
    fn parses_label_and_compact_expiry_forms() {
        for name in [
            "Expiration Date: 2027-01-05",
            "Expire Date: 2027-01-05",
            "到期时间：20270105",
            "到期时间：2027 年 1 月 5 日",
            "Expires At: 2027-01-05",
            "Expired: 2027-01-05",
        ] {
            let quota = parse_quota_at([name], date(2026, 11, 29)).unwrap();
            assert_eq!(
                quota.expiry,
                Some(Expiry::Date(ExpiryDate {
                    normalized: "2027-01-05".into(),
                    days_left: 37
                })),
                "failed for {name}"
            );
        }
    }

    #[test]
    fn metadata_predicate_does_not_overmatch_real_names() {
        assert!(is_info_node("已用流量：20 GB"));
        assert!(is_info_node("总流量：100 GB"));
        assert!(is_info_node("距离下次重置：3天"));
        assert!(is_info_node("Traffic Reset: 2026-12-01"));
        assert!(is_info_node("官网：example.com"));
        assert!(is_info_node("Expire Date: 2027-01-05"));
        assert!(is_info_node("到期：2027-01-05"));
        assert!(is_info_node("剩余额：4.5 GB"));
        assert!(is_info_node("Expired: 2026-12-31"));
        assert!(!is_info_node("官网专线 01"));
        assert!(!is_info_node("Subscription Auto"));
        assert!(!is_info_node("🇭🇰|香港-IEPL 01"));
    }

    #[test]
    fn preserves_unknown_expiry() {
        let quota = parse_quota_at(["套餐到期：待续费"], date(2026, 11, 29)).unwrap();
        assert_eq!(quota.expiry, Some(Expiry::Other("待续费".into())));
    }

    #[test]
    fn does_not_guess_a_missing_unit() {
        assert!(parse_amount("4.5").is_none());
        assert!(parse_amount("--").is_none());
        assert!(parse_amount("4.5 XB").is_none());
    }

    #[test]
    fn number_formatting_is_stable() {
        assert_eq!(
            TrafficAmount {
                value: 4.5,
                unit: "GB".into()
            }
            .to_string(),
            "4.5 GB"
        );
        assert_eq!(
            TrafficAmount {
                value: 4.0,
                unit: "GB".into()
            }
            .to_string(),
            "4 GB"
        );
    }

    #[test]
    fn builds_quota_from_subscription_userinfo() {
        // 300 GiB total, ~1.48 GiB used; one-month expiry header.
        let quota = Quota::from_subscription_usage_at(
            842_603_532,
            741_656_272,
            322_122_547_200,
            Some(1_798_518_391),
            date(2026, 11, 30),
        );
        let remaining = quota.remaining.expect("remaining amount");
        assert_eq!(remaining.unit, "GB");
        assert!((remaining.value - 298.52).abs() < 0.01);
        assert!(matches!(quota.expiry, Some(Expiry::Date(_))));
    }

    #[test]
    fn zero_total_and_expiry_header_mean_unlimited() {
        let quota = Quota::from_subscription_usage_at(0, 0, 0, Some(0), date(2026, 11, 30));
        assert!(quota.remaining.is_none());
        assert_eq!(quota.remaining_raw.as_deref(), Some("不限"));
        assert_eq!(quota.expiry, Some(Expiry::LongTerm));
    }

    #[test]
    fn detects_info_nodes_but_not_real_nodes() {
        assert!(is_info_node("剩余流量：4.5 GB"));
        assert!(is_info_node("套餐到期：长期有效"));
        assert!(is_info_node("Traffic: 10 GB"));
        assert!(is_info_node("官方网站：example.com"));
        assert!(!is_info_node("🇭🇰|香港-IEPL 01"));
        assert!(!is_info_node("DIRECT"));
        assert!(!is_info_node("🇺🇸|美国-进阶IEPL 02"));
    }
}
