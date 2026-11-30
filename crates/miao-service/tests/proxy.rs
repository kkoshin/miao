//! Integration tests for agent-facing proxy operations against a mock core.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use miao_core::{MiaoClient, SwitchTarget};
use miao_service::proxy::{AuditEntry, ProxyControl};
use miao_service::{ServicePaths, ServiceState, SwitchCommand};
use tiny_http::{Header, Response, Server};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn json_header() -> Header {
    Header::from_bytes("Content-Type", "application/json").unwrap()
}

fn serve<F>(requests: usize, mut handler: F) -> (String, thread::JoinHandle<()>)
where
    F: FnMut(&str, &str, tiny_http::Request) + Send + 'static,
{
    let server = Server::http("127.0.0.1:0").expect("test server");
    let port = server.server_addr().to_ip().expect("ip addr").port();
    let base = format!("http://127.0.0.1:{port}");

    let handle = thread::spawn(move || {
        for request in server.incoming_requests().take(requests) {
            let method = request.method().as_str().to_string();
            let url = request.url().to_string();
            handler(&method, &url, request);
        }
    });

    (base, handle)
}

fn proxies_json(now: &str) -> String {
    serde_json::json!({
        "proxies": {
            "节点选择": {
                "name": "节点选择", "type": "Selector", "now": now,
                "all": [
                    "香港-IEPL 01", "香港-IEPL 02", "台湾-自动",
                    "剩余流量：4.5 GB"
                ]
            },
            "台湾-自动": {
                "name": "台湾-自动", "type": "URLTest", "now": "台湾-IEPL 01",
                "all": ["台湾-IEPL 01"]
            },
            "香港-IEPL 01": {
                "name": "香港-IEPL 01", "type": "Trojan",
                "history": [{"delay": 40}]
            },
            "香港-IEPL 02": {
                "name": "香港-IEPL 02", "type": "Trojan",
                "history": [{"delay": 20}]
            },
            "台湾-IEPL 01": {
                "name": "台湾-IEPL 01", "type": "Trojan",
                "history": [{"delay": 88}]
            },
            "剩余流量：4.5 GB": {
                "name": "剩余流量：4.5 GB", "type": "Trojan"
            }
        }
    })
    .to_string()
}

fn respond(request: tiny_http::Request, body: String) {
    request
        .respond(Response::from_string(body).with_header(json_header()))
        .unwrap();
}

fn temp_dir(label: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "miao-proxy-{}-{nanos}-{unique}-{label}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn control(base: &str, dir: &std::path::Path) -> ProxyControl {
    let paths = ServicePaths::from_root(dir.join("run"));
    let audit = dir.join("agent-audit.jsonl");
    ProxyControl::new(MiaoClient::new(base).unwrap(), paths, audit)
}

fn command(target: SwitchTarget) -> SwitchCommand {
    SwitchCommand {
        group: None,
        target,
        dry_run: false,
        force: true,
        test: false,
        test_timeout_ms: 5000,
    }
}

#[test]
fn switches_by_region_and_verifies_the_new_chain() {
    let switched = Arc::new(Mutex::new(false));
    let server_state = switched.clone();
    let (base, handle) = serve(7, move |method, url, mut request| match (method, url) {
        ("GET", "/proxies") => {
            let now = if *server_state.lock().unwrap() {
                "香港-IEPL 02"
            } else {
                "香港-IEPL 01"
            };
            respond(request, proxies_json(now));
        }
        ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
        ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
        ("PUT", url) if url.starts_with("/proxies/") => {
            let mut body = String::new();
            request.as_reader().read_to_string(&mut body).unwrap();
            let value: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(value["name"], "香港-IEPL 02");
            *server_state.lock().unwrap() = true;
            request.respond(Response::empty(204)).unwrap();
        }
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("switch");
    let control = control(&base, &dir);
    let outcome = control
        .switch(&command(SwitchTarget::FastestInRegion("HK".into())))
        .unwrap();
    handle.join().unwrap();

    assert!(outcome.changed);
    assert!(!outcome.dry_run);
    assert_eq!(outcome.group, "节点选择");
    assert_eq!(outcome.node, "香港-IEPL 02");
    assert_eq!(outcome.chain, vec!["节点选择", "香港-IEPL 02"]);
    assert_eq!(outcome.latency_ms, Some(20));
    assert_eq!(outcome.verified, Some(true));
    assert!(outcome.warning.is_none());

    let audit = miao_service::read_audit_tail(control.audit_path(), 10);
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].action, "switch");
    assert_eq!(audit[0].result, "ok");
    assert_eq!(audit[0].node.as_deref(), Some("香港-IEPL 02"));
    assert_eq!(audit[0].verified, Some(true));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dry_run_projects_the_chain_without_calling_put() {
    let (base, handle) = serve(3, |method, url, request| match (method, url) {
        ("GET", "/proxies") => respond(request, proxies_json("香港-IEPL 01")),
        ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
        ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("dry-run");
    let control = control(&base, &dir);
    let mut cmd = command(SwitchTarget::Node("香港-IEPL 02".into()));
    cmd.dry_run = true;
    let outcome = control.switch(&cmd).unwrap();
    handle.join().unwrap();

    assert!(outcome.changed);
    assert!(outcome.dry_run);
    assert_eq!(outcome.chain, vec!["节点选择", "香港-IEPL 02"]);
    assert_eq!(outcome.verified, None);
    assert_eq!(
        miao_service::read_audit_tail(control.audit_path(), 10)[0].result,
        "dry_run"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn refuses_to_switch_automatic_groups() {
    let (base, handle) = serve(3, |method, url, request| match (method, url) {
        ("GET", "/proxies") => respond(request, proxies_json("香港-IEPL 01")),
        ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
        ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("read-only");
    let control = control(&base, &dir);
    let mut cmd = command(SwitchTarget::Node("台湾-IEPL 01".into()));
    cmd.group = Some("台湾-自动".to_string());
    let error = control.switch(&cmd).unwrap_err();
    handle.join().unwrap();

    assert_eq!(error.code(), "read_only_group");
    assert_eq!(error.exit_code(), 2);
    let audit = miao_service::read_audit_tail(control.audit_path(), 10);
    assert_eq!(audit[0].result, "error");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_recent_change_is_rate_limited() {
    let (base, handle) = serve(3, |method, url, request| match (method, url) {
        ("GET", "/proxies") => respond(request, proxies_json("香港-IEPL 01")),
        ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
        ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("cooldown");
    let control = control(&base, &dir);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let previous = AuditEntry {
        at_unix_ms: now_ms,
        actor: "test".to_string(),
        pid: std::process::id(),
        action: "switch".to_string(),
        group: Some("节点选择".to_string()),
        node: Some("香港-IEPL 01".to_string()),
        dry_run: false,
        changed: Some(true),
        verified: Some(true),
        chain: vec![],
        result: "ok".to_string(),
        summary: None,
        error: None,
    };
    std::fs::write(
        control.audit_path(),
        format!("{}\n", serde_json::to_string(&previous).unwrap()),
    )
    .unwrap();

    let mut cmd = command(SwitchTarget::Node("香港-IEPL 02".into()));
    cmd.force = false;
    let error = control.switch(&cmd).unwrap_err();
    handle.join().unwrap();

    assert_eq!(error.code(), "cooldown");
    assert_eq!(error.exit_code(), 2);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn selecting_the_current_node_is_a_no_op() {
    let (base, handle) = serve(3, |method, url, request| match (method, url) {
        ("GET", "/proxies") => respond(request, proxies_json("香港-IEPL 01")),
        ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
        ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("noop");
    let control = control(&base, &dir);
    let outcome = control
        .switch(&command(SwitchTarget::Node("香港-IEPL 01".into())))
        .unwrap();
    handle.join().unwrap();

    assert!(!outcome.changed);
    assert_eq!(outcome.verified, Some(true));
    assert_eq!(
        miao_service::read_audit_tail(control.audit_path(), 10)[0].result,
        "unchanged"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn test_before_switch_uses_fresh_delay_results() {
    let switched = Arc::new(Mutex::new(false));
    let server_state = switched.clone();
    let (base, handle) = serve(8, move |method, url, mut request| {
        match (method, url) {
            ("GET", "/proxies") => {
                let now = if *server_state.lock().unwrap() {
                    "香港-IEPL 01"
                } else {
                    "香港-IEPL 02"
                };
                respond(request, proxies_json(now));
            }
            ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
            ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
            ("GET", url) if url.starts_with("/group/") => respond(
                request,
                // The snapshot has 01=40ms and 02=20ms; the fresh test
                // reverses that and must win.
                r#"{"香港-IEPL 01":10,"香港-IEPL 02":90}"#.to_string(),
            ),
            ("PUT", url) if url.starts_with("/proxies/") => {
                let mut body = String::new();
                request.as_reader().read_to_string(&mut body).unwrap();
                let value: serde_json::Value = serde_json::from_str(&body).unwrap();
                assert_eq!(value["name"], "香港-IEPL 01");
                *server_state.lock().unwrap() = true;
                request.respond(Response::empty(204)).unwrap();
            }
            other => panic!("unexpected request {other:?}"),
        }
    });

    let dir = temp_dir("test-first");
    let control = control(&base, &dir);
    let mut cmd = command(SwitchTarget::FastestInRegion("HK".into()));
    cmd.test = true;
    let outcome = control.switch(&cmd).unwrap();
    handle.join().unwrap();

    assert!(outcome.changed);
    assert_eq!(outcome.node, "香港-IEPL 01");
    assert_eq!(outcome.verified, Some(true));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn status_reports_chain_quota_and_traffic() {
    let (base, handle) = serve(4, |method, url, request| match (method, url) {
        ("GET", "/proxies") => respond(request, proxies_json("香港-IEPL 01")),
        ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
        ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
        ("GET", "/connections") => respond(
            request,
            r#"{"downloadTotal":1234,"uploadTotal":56,"connections":[]}"#.to_string(),
        ),
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("status");
    let control = control(&base, &dir);
    let report = control.status(ServiceState::NotInstalled).unwrap();
    handle.join().unwrap();

    assert_eq!(report.version.as_deref(), Some("v0.30.0"));
    assert_eq!(report.primary_group.as_deref(), Some("节点选择"));
    assert_eq!(report.chain, vec!["节点选择", "香港-IEPL 01"]);
    assert_eq!(report.latency_ms, Some(40));
    assert_eq!(report.groups, 2);
    assert_eq!(report.nodes, 3);
    assert_eq!(
        report.quota.as_ref().unwrap().remaining.as_deref(),
        Some("4.5 GB")
    );
    assert_eq!(report.traffic.as_ref().unwrap().download_bytes, 1234);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn unverified_switch_still_reports_the_requested_node() {
    // The core accepts the PUT but keeps reporting the old selection.
    let (base, handle) = serve(16, |method, url, mut request| match (method, url) {
        ("GET", "/proxies") => respond(request, proxies_json("香港-IEPL 01")),
        ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
        ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
        ("PUT", url) if url.starts_with("/proxies/") => {
            let mut body = String::new();
            request.as_reader().read_to_string(&mut body).unwrap();
            request.respond(Response::empty(204)).unwrap();
        }
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("unverified");
    let control = control(&base, &dir);
    let outcome = control
        .switch(&command(SwitchTarget::Node("香港-IEPL 02".into())))
        .unwrap();
    handle.join().unwrap();

    assert!(outcome.changed);
    assert_eq!(outcome.verified, Some(false));
    assert_eq!(outcome.node, "香港-IEPL 02");
    assert!(outcome.warning.is_some());
    assert_eq!(outcome.chain, vec!["节点选择", "香港-IEPL 02"]);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dry_run_bypasses_cooldown() {
    let (base, handle) = serve(3, |method, url, request| match (method, url) {
        ("GET", "/proxies") => respond(request, proxies_json("香港-IEPL 01")),
        ("GET", "/version") => respond(request, r#"{"version":"v0.30.0"}"#.to_string()),
        ("GET", "/configs") => respond(request, r#"{"mode":"rule"}"#.to_string()),
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("cooldown-dry-run");
    let control = control(&base, &dir).with_cooldown(Duration::from_secs(60));
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let entry = AuditEntry {
        at_unix_ms: now_ms,
        actor: "test".to_string(),
        pid: 1,
        action: "switch".to_string(),
        group: None,
        node: None,
        dry_run: false,
        changed: Some(true),
        verified: Some(true),
        chain: vec![],
        result: "ok".to_string(),
        summary: None,
        error: None,
    };
    std::fs::write(
        control.audit_path(),
        format!("{}\n", serde_json::to_string(&entry).unwrap()),
    )
    .unwrap();

    let mut cmd = command(SwitchTarget::Node("香港-IEPL 02".into()));
    cmd.dry_run = true;
    cmd.force = false;
    let outcome = control.switch(&cmd).unwrap();
    handle.join().unwrap();

    assert!(outcome.dry_run);
    assert!(outcome.changed);

    let _ = std::fs::remove_dir_all(dir);
}
