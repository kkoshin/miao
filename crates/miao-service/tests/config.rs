//! Golden tests for the Rust port of meow-headless' `build-config.rb`.

use miao_service::{ConfigError, ConfigOptions, RegionRule, build_config};
use serde_json::Value;

const INPUT: &str = include_str!("fixtures/subscription.sanitized.yaml");
const EXPECTED: &str = include_str!("fixtures/expected-meow.yaml");

fn options() -> ConfigOptions {
    ConfigOptions {
        direct_rules: vec!["DOMAIN-SUFFIX,example.test,DIRECT".to_string()],
        ..ConfigOptions::default()
    }
}

fn parse(yaml: &str) -> Value {
    serde_saphyr::from_str(yaml).expect("fixture must be valid YAML")
}

fn build_value(options: &ConfigOptions) -> Value {
    let output = build_config(INPUT.as_bytes(), options).expect("config builder must succeed");
    parse(std::str::from_utf8(&output).expect("builder must return UTF-8"))
}

fn group<'a>(config: &'a Value, name: &str) -> &'a Value {
    config["proxy-groups"]
        .as_array()
        .expect("proxy-groups array")
        .iter()
        .find(|group| group["name"] == name)
        .unwrap_or_else(|| panic!("missing group {name}"))
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("array")
        .iter()
        .filter_map(Value::as_str)
        .collect()
}

#[test]
fn matches_the_reference_ruby_builder() {
    assert_eq!(build_value(&options()), parse(EXPECTED));
}

#[test]
fn applies_runtime_defaults_and_keeps_unknown_keys() {
    let config = build_value(&options());

    assert_eq!(config["mode"].as_str(), Some("rule"));
    assert_eq!(config["mixed-port"].as_u64(), Some(7890));
    assert_eq!(config["allow-lan"].as_bool(), Some(false));
    assert_eq!(config["bind-address"].as_str(), Some("*"));
    assert_eq!(config["log-level"].as_str(), Some("warning"));
    assert_eq!(config["ipv6"].as_bool(), Some(true));
    assert_eq!(
        config["external-controller"].as_str(),
        Some("127.0.0.1:9090")
    );
    assert_eq!(config["secret"].as_str(), Some(""));
    assert_eq!(config["unified-delay"].as_bool(), Some(true));
    assert_eq!(config["profile"]["store-selected"].as_bool(), Some(true));
    assert_eq!(config["profile"]["store-fake-ip"].as_bool(), Some(true));
    assert_eq!(config["custom-key"]["nested"].as_str(), Some("keep-me"));

    for key in [
        "port",
        "socks-port",
        "redir-port",
        "tproxy-port",
        "external-controller-unix",
        "external-controller-cors",
    ] {
        assert!(config.get(key).is_none(), "{key} should be removed");
    }
}

#[test]
fn applies_the_meow_profile() {
    let config = build_value(&options());

    assert_eq!(config["tun"]["stack"].as_str(), Some("lwip"));
    assert_eq!(config["tun"]["mtu"].as_u64(), Some(1500));
    assert_eq!(
        config["tun"]["inet6-address"].as_str(),
        Some("fdfe:dcba:9876::1/126")
    );
    assert_eq!(config["dns"]["listen"].as_str(), Some("127.0.0.1:1053"));
    assert!(config["dns"].get("ipv6").is_none());
    assert_eq!(config["max-connections"].as_u64(), Some(4096));
}

#[test]
fn moves_custom_direct_rules_to_the_front_and_deduplicates() {
    let config = build_value(&options());
    let rules = strings(&config["rules"]);

    assert_eq!(rules[0], "DOMAIN-SUFFIX,example.test,DIRECT");
    assert_eq!(
        rules
            .iter()
            .filter(|rule| **rule == "DOMAIN-SUFFIX,example.test,DIRECT")
            .count(),
        1
    );
    assert!(rules.contains(&"DOMAIN-SUFFIX,example.com,DIRECT"));
    assert!(rules.contains(&"GEOIP,CN,DIRECT"));
    assert!(rules.contains(&"MATCH,自动选择"));
}

#[test]
fn injects_only_regions_with_at_least_two_members() {
    let config = build_value(&options());
    let names: Vec<&str> = config["proxy-groups"]
        .as_array()
        .expect("proxy-groups array")
        .iter()
        .filter_map(|group| group["name"].as_str())
        .collect();

    assert_eq!(
        &names[..4],
        &["香港-自动", "台湾-自动", "新加坡-自动", "美国-自动"]
    );
    assert!(!names.contains(&"日本-自动"));
    assert!(!names.contains(&"韩国-自动"));

    let hong_kong = strings(&group(&config, "香港-自动")["proxies"]);
    assert_eq!(hong_kong.len(), 3);
    assert!(hong_kong.contains(&"HK-Hong Kong 03"));

    let primary = strings(&group(&config, "节点选择")["proxies"]);
    assert_eq!(
        &primary[..4],
        &["香港-自动", "台湾-自动", "新加坡-自动", "美国-自动"]
    );
    assert!(primary.contains(&"🇭🇰|香港-IEPL 01"));
}

#[test]
fn tunes_the_global_auto_group_and_removes_info_nodes() {
    let config = build_value(&options());
    let auto = group(&config, "自动选择");
    let proxies = strings(&auto["proxies"]);

    assert_eq!(
        auto["url"].as_str(),
        Some("https://www.gstatic.com/generate_204")
    );
    assert_eq!(auto["interval"].as_u64(), Some(600));
    assert_eq!(auto["tolerance"].as_u64(), Some(50));
    assert_eq!(auto["lazy"].as_bool(), Some(true));
    assert!(
        !proxies
            .iter()
            .any(|name| name.contains("剩余流量") || name.contains("套餐到期"))
    );

    // Info pseudo-nodes stay in the proxy list; only the auto group drops them.
    let proxy_names: Vec<&str> = config["proxies"]
        .as_array()
        .expect("proxies array")
        .iter()
        .filter_map(|proxy| proxy["name"].as_str())
        .collect();
    assert!(proxy_names.contains(&"剩余流量：4.5 GB"));
    assert!(proxy_names.contains(&"套餐到期：2026-12-31"));
}

#[test]
fn is_idempotent() {
    let first = build_config(INPUT.as_bytes(), &options()).expect("first build");
    let second = build_config(&first, &options()).expect("second build");
    assert_eq!(
        parse(std::str::from_utf8(&first).expect("utf8")),
        parse(std::str::from_utf8(&second).expect("utf8"))
    );
}

#[test]
fn missing_primary_group_is_an_error_by_default() {
    let mut source = parse(INPUT);
    source["proxy-groups"]
        .as_array_mut()
        .expect("proxy-groups array")
        .retain(|group| group["name"] != "节点选择");
    let yaml = serde_saphyr::to_string(&source).expect("serialize fixture");

    let error = build_config(yaml.as_bytes(), &options()).unwrap_err();
    assert!(matches!(error, ConfigError::MissingGroup(name) if name == "节点选择"));
}

#[test]
fn allow_missing_groups_skips_region_injection() {
    let mut source = parse(INPUT);
    source["proxy-groups"]
        .as_array_mut()
        .expect("proxy-groups array")
        .retain(|group| group["name"] != "节点选择");
    let yaml = serde_saphyr::to_string(&source).expect("serialize fixture");

    let options = ConfigOptions {
        allow_missing_groups: true,
        ..options()
    };
    let config = parse(
        std::str::from_utf8(&build_config(yaml.as_bytes(), &options).expect("build"))
            .expect("utf8"),
    );
    let names: Vec<&str> = config["proxy-groups"]
        .as_array()
        .expect("proxy-groups array")
        .iter()
        .filter_map(|group| group["name"].as_str())
        .collect();
    assert_eq!(names, vec!["自动选择", "国际媒体"]);
}

#[test]
fn rejects_invalid_sources() {
    assert!(matches!(
        build_config(b"- one\n- two\n", &options()).unwrap_err(),
        ConfigError::NotMapping
    ));

    assert!(matches!(
        build_config(
            b"proxies:\n  - name: x\nproxy-groups:\n  - name: y\n",
            &options()
        )
        .unwrap_err(),
        ConfigError::NoRules
    ));

    assert!(matches!(
        build_config(
            b"rules:\n  - MATCH,DIRECT\nproxies: []\nproxy-groups:\n  - name: x\n",
            &options()
        )
        .unwrap_err(),
        ConfigError::NoProxies
    ));
}

#[test]
fn rejects_invalid_region_patterns() {
    let options = ConfigOptions {
        regions: vec![RegionRule::new("坏正则", "[")],
        ..options()
    };
    assert!(matches!(
        build_config(INPUT.as_bytes(), &options).unwrap_err(),
        ConfigError::InvalidRegionPattern { .. }
    ));
}

#[test]
fn options_json_fills_missing_fields_from_defaults() {
    let options: ConfigOptions =
        serde_json::from_str(r#"{"mixed_port": 7891}"#).expect("partial options JSON");
    assert_eq!(options.mixed_port, 7891);
    assert_eq!(options.api_port, 9090);
    assert_eq!(options.regions.len(), 6);
    assert!(options.direct_rules.is_empty());
}
