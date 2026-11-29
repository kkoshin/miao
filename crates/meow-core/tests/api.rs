//! Integration tests for the HTTP contract with a small in-process server.
//! They do not need the real meow-headless service.

use std::thread;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use meow_core::{ApiError, MeowClient};
use tiny_http::{Header, Response, Server, StatusCode};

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

#[test]
fn fetches_snapshot_and_quota() {
    let (base, handle) = serve(3, |method, url, request| {
        assert_eq!(method, "GET");
        let body = if url == "/proxies" {
            serde_json::json!({
                "proxies": {
                    "节点选择": {
                        "name": "节点选择", "type": "Selector", "now": "台湾-自动",
                        "all": ["台湾-自动", "剩余流量：4.5 GB"]
                    },
                    "台湾-自动": {
                        "name": "台湾-自动", "type": "URLTest", "now": "🇹🇼|台湾-直连",
                        "all": ["🇹🇼|台湾-直连"]
                    },
                    "🇹🇼|台湾-直连": {
                        "name": "🇹🇼|台湾-直连", "type": "Trojan",
                        "history": [{"time": "2026-11-29T00:00:00Z", "delay": 88}]
                    },
                    "剩余流量：4.5 GB": {"name": "剩余流量：4.5 GB", "type": "Trojan"},
                    "套餐到期：长期有效": {"name": "套餐到期：长期有效", "type": "Trojan"}
                }
            })
            .to_string()
        } else if url == "/version" {
            r#"{"version":"v0.30.0","meta":true}"#.to_string()
        } else if url == "/configs" {
            r#"{"mode":"rule","mixed-port":7890}"#.to_string()
        } else {
            panic!("unexpected request {url}");
        };
        request
            .respond(Response::from_string(body).with_header(json_header()))
            .unwrap();
    });

    let client = MeowClient::new(base).unwrap();
    let snapshot = client.fetch_snapshot().unwrap();
    handle.join().unwrap();

    assert_eq!(snapshot.version.as_deref(), Some("v0.30.0"));
    assert_eq!(snapshot.mode.as_deref(), Some("rule"));
    assert_eq!(
        snapshot
            .quota
            .as_ref()
            .unwrap()
            .remaining
            .as_ref()
            .unwrap()
            .to_string(),
        "4.5 GB"
    );
    assert_eq!(
        snapshot.primary_chain(),
        vec!["节点选择", "台湾-自动", "🇹🇼|台湾-直连"]
    );
}

#[test]
fn switches_a_group_with_encoded_path_and_json_body() {
    let (base, handle) = serve(1, |method, url, mut request| {
        assert_eq!(method, "PUT");
        assert_eq!(url, "/proxies/%E8%8A%82%E7%82%B9%E9%80%89%E6%8B%A9");
        let mut body = String::new();
        request.as_reader().read_to_string(&mut body).unwrap();
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["name"], "🇹🇼|台湾-直连");
        request.respond(Response::empty(204)).unwrap();
    });

    let client = MeowClient::new(base).unwrap();
    client.switch_proxy("节点选择", "🇹🇼|台湾-直连").unwrap();
    handle.join().unwrap();
}

#[test]
fn returns_group_delay_results() {
    let (base, handle) = serve(1, |method, url, request| {
        assert_eq!(method, "GET");
        assert!(url.starts_with("/group/%E5%8F%B0%E6%B9%BE-%E8%87%AA%E5%8A%A8/delay?"));
        assert!(url.contains("url=https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204"));
        assert!(url.contains("timeout=5000"));
        request
            .respond(
                Response::from_string(r#"{"🇹🇼|台湾-直连":88,"🇹🇼|台湾-IEPL 01":0}"#)
                    .with_header(json_header()),
            )
            .unwrap();
    });

    let client = MeowClient::new(base).unwrap();
    let delays = client.group_delay("台湾-自动").unwrap();
    handle.join().unwrap();

    assert_eq!(delays.get("🇹🇼|台湾-直连"), Some(&88));
    assert_eq!(delays.get("🇹🇼|台湾-IEPL 01"), Some(&0));
}

#[test]
fn reads_connection_totals() {
    let (base, handle) = serve(1, |method, url, request| {
        assert_eq!(method, "GET");
        assert_eq!(url, "/connections");
        request
            .respond(
                Response::from_string(
                    r#"{"downloadTotal":1234,"uploadTotal":56,"connections":[]}"#,
                )
                .with_header(json_header()),
            )
            .unwrap();
    });

    let client = MeowClient::new(base).unwrap();
    let totals = client.connections_totals().unwrap();
    handle.join().unwrap();

    assert_eq!(totals.download, 1234);
    assert_eq!(totals.upload, 56);
}

#[test]
fn rejects_an_empty_proxies_payload() {
    let (base, handle) = serve(1, |_method, _url, request| {
        request
            .respond(Response::from_string("{}").with_header(json_header()))
            .unwrap();
    });

    let client = MeowClient::new(base).unwrap();
    let error = client.fetch_snapshot().unwrap_err();
    handle.join().unwrap();
    assert!(matches!(error, ApiError::Decode(_)), "{error:?}");
}

#[test]
fn surfaces_http_errors() {
    let (base, handle) = serve(1, |_method, _url, request| {
        request
            .respond(Response::from_string("bad request").with_status_code(StatusCode(500)))
            .unwrap();
    });

    let client = MeowClient::new(base).unwrap();
    let error = client.fetch_snapshot().unwrap_err();
    handle.join().unwrap();

    match error {
        ApiError::Status { status, .. } => assert_eq!(status, 500),
        other => panic!("expected status error, got {other:?}"),
    }
}

#[test]
fn reports_connection_failures_as_transport_errors() {
    // Reserve a port, then drop the server so the connection is refused.
    let server = Server::http("127.0.0.1:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    drop(server);

    let client = MeowClient::new(format!("http://127.0.0.1:{port}")).unwrap();
    let error = client.fetch_snapshot().unwrap_err();
    assert!(matches!(error, ApiError::Transport { .. }), "{error:?}");
}

#[test]
fn probes_the_version_endpoint() {
    let (base, handle) = serve(1, |method, url, request| {
        assert_eq!(method, "GET");
        assert_eq!(url, "/version");
        request
            .respond(
                Response::from_string(r#"{"version":"v0.30.0","meta":true}"#)
                    .with_header(json_header()),
            )
            .unwrap();
    });

    let version = MeowClient::new(base).unwrap().probe_version().unwrap();
    handle.join().unwrap();
    assert_eq!(version.version, "v0.30.0");
}

#[test]
fn reloads_config_with_base64_payload_and_force() {
    let (base, handle) = serve(1, |method, url, mut request| {
        assert_eq!(method, "PUT");
        assert_eq!(url, "/configs?force=true");
        let mut body = String::new();
        request.as_reader().read_to_string(&mut body).unwrap();
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        let payload = BASE64.decode(value["payload"].as_str().unwrap()).unwrap();
        assert_eq!(payload, b"mode: rule\n");
        request.respond(Response::empty(204)).unwrap();
    });

    let client = MeowClient::new(base).unwrap();
    client.reload_config(b"mode: rule\n").unwrap();
    handle.join().unwrap();
}
