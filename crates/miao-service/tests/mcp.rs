//! Integration tests for the MCP stdio server: protocol, grant scopes and
//! proxy tool dispatch against a mock core.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use miao_core::MiaoClient;
use miao_service::mcp::{McpServer, run_stdio};
use miao_service::{AgentGrant, AgentScope, ProxyControl, ServiceController, ServicePaths};
use serde_json::{Value, json};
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
        "miao-mcp-{}-{nanos}-{unique}-{label}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn make_server(base: &str, dir: &Path, grant: Option<AgentGrant>) -> McpServer {
    let grant_path = dir.join("agent.json");
    if let Some(grant) = grant {
        grant.save(&grant_path).unwrap();
    }
    let paths = ServicePaths::with_prefix(dir);
    let control = ProxyControl::new(
        MiaoClient::new(base).unwrap(),
        paths.clone(),
        dir.join("agent-audit.jsonl"),
    );
    let controller = ServiceController::new(paths, None);
    McpServer::new(control, controller, grant_path, None)
}

fn make_server_with_settings(
    base: &str,
    dir: &Path,
    grant: Option<AgentGrant>,
    settings_path: &Path,
) -> McpServer {
    let grant_path = dir.join("agent.json");
    if let Some(grant) = grant {
        grant.save(&grant_path).unwrap();
    }
    let paths = ServicePaths::with_prefix(dir);
    let control = ProxyControl::new(
        MiaoClient::new(base).unwrap(),
        paths.clone(),
        dir.join("agent-audit.jsonl"),
    );
    let controller = ServiceController::new(paths, None);
    McpServer::with_settings_path(
        control,
        controller,
        grant_path,
        None,
        settings_path.to_path_buf(),
    )
}

fn full_grant() -> AgentGrant {
    AgentGrant::enable(
        AgentScope::ALL
            .iter()
            .map(|scope| scope.as_str().to_string())
            .collect(),
        None,
    )
}

fn initialize(server: &mut McpServer, client: &str) -> Value {
    server
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": client, "version": "1.0" }
            }
        }))
        .unwrap()
}

fn call(server: &mut McpServer, name: &str, arguments: Value) -> Value {
    server
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))
        .unwrap()["result"]
        .clone()
}

fn decode(result: &Value) -> (bool, Value) {
    let is_error = result["isError"].as_bool().unwrap_or(false);
    let text = result["content"][0]["text"].as_str().unwrap();
    (is_error, serde_json::from_str(text).unwrap())
}

#[test]
fn initialize_and_tools_list() {
    let dir = temp_dir("handshake");
    let mut server = make_server("http://127.0.0.1:1", &dir, None);

    let init = initialize(&mut server, "claude-code");
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "miao");
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("Selector")
    );

    let list = server
        .handle_value(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}))
        .unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 9);
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    for expected in [
        "proxy_status",
        "proxy_list",
        "proxy_test",
        "proxy_switch",
        "proxy_audit",
        "rules_list",
        "rules_add",
        "rules_remove",
        "rules_apply",
    ] {
        assert!(names.contains(&expected), "{expected}");
    }
    let status = tools
        .iter()
        .find(|tool| tool["name"] == "proxy_status")
        .unwrap();
    assert_eq!(status["annotations"]["readOnlyHint"], true);
    let switch = tools
        .iter()
        .find(|tool| tool["name"] == "proxy_switch")
        .unwrap();
    assert_eq!(switch["annotations"]["readOnlyHint"], false);
    let rules_list = tools
        .iter()
        .find(|tool| tool["name"] == "rules_list")
        .unwrap();
    assert_eq!(rules_list["annotations"]["readOnlyHint"], true);
    let rules_add = tools
        .iter()
        .find(|tool| tool["name"] == "rules_add")
        .unwrap();
    assert_eq!(rules_add["annotations"]["readOnlyHint"], false);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn disabled_grant_blocks_every_tool() {
    let dir = temp_dir("disabled");
    let mut server = make_server("http://127.0.0.1:1", &dir, None);
    initialize(&mut server, "claude-code");

    let result = call(&mut server, "proxy_status", json!({}));
    let (is_error, payload) = decode(&result);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "agent_disabled");
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("miaoctl agent enable")
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn expired_grant_is_rejected() {
    let dir = temp_dir("expired");
    let grant = AgentGrant::enable(vec!["read".to_string()], Some(1));
    let mut server = make_server("http://127.0.0.1:1", &dir, Some(grant));
    initialize(&mut server, "claude-code");

    let result = call(&mut server, "proxy_status", json!({}));
    let (is_error, payload) = decode(&result);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "agent_expired");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn read_scope_covers_status_but_not_switch() {
    let dir = temp_dir("scope");
    let grant = AgentGrant::enable(vec!["read".to_string()], None);
    let mut server = make_server("http://127.0.0.1:1", &dir, Some(grant));
    initialize(&mut server, "claude-code");

    let result = call(&mut server, "proxy_switch", json!({"node": "香港-IEPL 02"}));
    let (is_error, payload) = decode(&result);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "scope_denied");
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("switch")
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn malformed_grant_is_an_error() {
    let dir = temp_dir("malformed");
    std::fs::write(dir.join("agent.json"), "{not json").unwrap();
    let mut server = make_server("http://127.0.0.1:1", &dir, None);
    initialize(&mut server, "claude-code");

    let result = call(&mut server, "proxy_status", json!({}));
    let (is_error, payload) = decode(&result);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "agent_grant_invalid");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rules_tools_require_the_rules_scope() {
    let dir = temp_dir("rules-scope");
    let settings = dir.join("settings.json");
    let grant = AgentGrant::enable(vec!["read".to_string()], None);
    let mut server = make_server_with_settings("http://127.0.0.1:1", &dir, Some(grant), &settings);
    initialize(&mut server, "claude-code");

    let list = call(&mut server, "rules_list", json!({}));
    let (is_error, payload) = decode(&list);
    assert!(!is_error);
    assert_eq!(payload["data"]["count"], 0);

    let result = call(&mut server, "rules_add", json!({"target": "example.com"}));
    let (is_error, payload) = decode(&result);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "scope_denied");
    assert!(!settings.exists());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rules_add_list_remove_persist() {
    let dir = temp_dir("rules-crud");
    let settings = dir.join("settings.json");
    let mut server =
        make_server_with_settings("http://127.0.0.1:1", &dir, Some(full_grant()), &settings);
    initialize(&mut server, "claude-code");

    let added = call(
        &mut server,
        "rules_add",
        json!({"target": "example.com", "match": "suffix"}),
    );
    let (is_error, payload) = decode(&added);
    assert!(!is_error);
    assert_eq!(payload["data"]["saved"], true);
    assert_eq!(payload["data"]["applied"], false);
    assert_eq!(payload["data"]["rule"], "DOMAIN-SUFFIX,example.com,DIRECT");
    assert_eq!(payload["data"]["rules"].as_array().unwrap().len(), 1);

    let duplicate = call(
        &mut server,
        "rules_add",
        json!({"target": "EXAMPLE.com", "match": "suffix"}),
    );
    let (_, payload) = decode(&duplicate);
    assert_eq!(payload["data"]["duplicate"], true);
    assert_eq!(payload["data"]["rules"].as_array().unwrap().len(), 1);

    let list = call(&mut server, "rules_list", json!({}));
    let (_, payload) = decode(&list);
    assert_eq!(payload["data"]["count"], 1);
    assert_eq!(
        payload["data"]["rules"][0]["description"],
        "example.com 及其子域名直连"
    );

    let removed = call(&mut server, "rules_remove", json!({"index": 1}));
    let (is_error, payload) = decode(&removed);
    assert!(!is_error);
    assert_eq!(
        payload["data"]["removed"],
        "DOMAIN-SUFFIX,example.com,DIRECT"
    );
    assert_eq!(payload["data"]["rules"].as_array().unwrap().len(), 0);

    let saved = miao_service::AppSettings::load_from(&settings).unwrap();
    assert!(saved.custom_direct_rules.is_empty());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rules_apply_without_installed_core_is_reported() {
    let dir = temp_dir("rules-apply");
    let settings = dir.join("settings.json");
    let mut server =
        make_server_with_settings("http://127.0.0.1:1", &dir, Some(full_grant()), &settings);
    initialize(&mut server, "claude-code");

    let added = call(
        &mut server,
        "rules_add",
        json!({"target": "example.com", "apply": true}),
    );
    let (is_error, payload) = decode(&added);
    assert!(!is_error);
    assert_eq!(payload["data"]["saved"], true);
    assert_eq!(payload["data"]["applied"], false);
    assert!(
        payload["data"]["warning"]
            .as_str()
            .unwrap()
            .contains("尚未安装")
    );

    let apply = call(&mut server, "rules_apply", json!({}));
    let (is_error, payload) = decode(&apply);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "rules_error");
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("尚未安装")
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rules_add_validates_targets() {
    let dir = temp_dir("rules-validation");
    let settings = dir.join("settings.json");
    let mut server =
        make_server_with_settings("http://127.0.0.1:1", &dir, Some(full_grant()), &settings);
    initialize(&mut server, "claude-code");

    let result = call(&mut server, "rules_add", json!({"target": "a,b"}));
    let (is_error, payload) = decode(&result);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "rules_invalid");

    let result = call(
        &mut server,
        "rules_add",
        json!({"target": "example.com", "match": "bogus"}),
    );
    let (is_error, payload) = decode(&result);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "invalid_arguments");

    let result = call(&mut server, "rules_remove", json!({}));
    let (is_error, payload) = decode(&result);
    assert!(is_error);
    assert_eq!(payload["error"]["code"], "usage");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn status_tool_returns_the_snapshot() {
    // 1 probe (/version), 3 snapshot requests, 1 /connections.
    let (base, handle) = serve(5, |method, url, request| match (method, url) {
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
    let mut server = make_server(&base, &dir, Some(full_grant()));
    initialize(&mut server, "test-client");
    let result = call(&mut server, "proxy_status", json!({}));
    handle.join().unwrap();

    let (is_error, payload) = decode(&result);
    assert!(!is_error);
    assert_eq!(payload["ok"], true);
    let data = &payload["data"];
    assert_eq!(data["version"], "v0.30.0");
    assert_eq!(data["chain"], json!(["节点选择", "香港-IEPL 01"]));
    assert_eq!(data["quota"]["remaining"], "4.5 GB");
    assert_eq!(data["traffic"]["download_bytes"], 1234);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn switch_tool_switches_and_audits_the_client_name() {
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
            std::io::Read::read_to_string(request.as_reader(), &mut body).unwrap();
            let value: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(value["name"], "香港-IEPL 02");
            *server_state.lock().unwrap() = true;
            request.respond(Response::empty(204)).unwrap();
        }
        other => panic!("unexpected request {other:?}"),
    });

    let dir = temp_dir("switch");
    let mut server = make_server(&base, &dir, Some(full_grant()));
    initialize(&mut server, "test-client");
    let result = call(
        &mut server,
        "proxy_switch",
        json!({"region": "HK", "fastest": true}),
    );
    handle.join().unwrap();

    let (is_error, payload) = decode(&result);
    assert!(!is_error);
    let data = &payload["data"];
    assert_eq!(data["node"], "香港-IEPL 02");
    assert_eq!(data["verified"], true);

    let audit = miao_service::read_audit_tail(&dir.join("agent-audit.jsonl"), 10);
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].actor, "test-client 1.0");
    assert_eq!(audit[0].result, "ok");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn protocol_errors_and_notifications() {
    let dir = temp_dir("protocol");
    let mut server = make_server("http://127.0.0.1:1", &dir, None);

    let parse_error = server.handle_line("not json").unwrap();
    assert_eq!(parse_error["error"]["code"], -32700);
    assert_eq!(parse_error["id"], Value::Null);

    let unknown = server
        .handle_value(json!({"jsonrpc": "2.0", "id": 9, "method": "unknown"}))
        .unwrap();
    assert_eq!(unknown["error"]["code"], -32601);

    assert!(
        server
            .handle_value(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .is_none()
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stdio_loop_answers_each_line() {
    let dir = temp_dir("stdio");
    let server = make_server("http://127.0.0.1:1", &dir, None);
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"stdio-test","version":"1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\n"
    );
    let mut output = Vec::new();
    run_stdio(Cursor::new(input), &mut output, server).unwrap();

    let text = String::from_utf8(output).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    let init: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
    let list: Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 9);

    let _ = std::fs::remove_dir_all(dir);
}
