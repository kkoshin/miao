//! Minimal Model Context Protocol (MCP) stdio server for local agents.
//!
//! The server speaks newline-delimited JSON-RPC 2.0 on stdin/stdout, exposes
//! five proxy tools, and enforces the per-user grant on every call. Only
//! protocol messages may go to stdout; diagnostics go to stderr.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use meow_core::SwitchTarget;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ServiceError;
use crate::agent::{AgentError, AgentGrant, AgentScope, now_unix_ms};
use crate::proxy::{ProxyControl, ProxyError, SwitchCommand, read_audit_tail};
use crate::rules::{RuleMatch, RuleSelector, RulesStore};
use crate::service::ServiceController;

const PROTOCOL_VERSION: &str = "2025-06-18";
const SERVER_NAME: &str = "meow";
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

pub struct McpServer {
    control: ProxyControl,
    service: ServiceController,
    grant_path: PathBuf,
    secret: Option<String>,
    rules: RulesStore,
}

impl McpServer {
    pub fn new(
        control: ProxyControl,
        service: ServiceController,
        grant_path: PathBuf,
        secret: Option<String>,
    ) -> Self {
        Self::with_settings_path(
            control,
            service,
            grant_path,
            secret,
            crate::paths::user_settings_path(),
        )
    }

    pub fn with_settings_path(
        mut control: ProxyControl,
        service: ServiceController,
        grant_path: PathBuf,
        secret: Option<String>,
        settings_path: PathBuf,
    ) -> Self {
        control.set_actor("meow-mcp");
        let rules = RulesStore::new(service.paths.clone(), settings_path);
        Self {
            control,
            service,
            grant_path,
            secret,
            rules,
        }
    }

    pub fn handle_line(&mut self, line: &str) -> Option<Value> {
        match serde_json::from_str::<Value>(line) {
            Ok(value) => self.handle_value(value),
            Err(error) => Some(error_response(
                Value::Null,
                -32700,
                format!("Parse error: {error}"),
            )),
        }
    }

    pub fn handle_value(&mut self, value: Value) -> Option<Value> {
        // Notifications (`initialized`, `cancelled`, …) never get a reply.
        let id = value.get("id").cloned()?;
        let Some(method) = value.get("method").and_then(Value::as_str) else {
            return Some(error_response(id, -32600, "Invalid Request".to_string()));
        };
        let params = value.get("params").cloned().unwrap_or_else(|| json!({}));

        match method {
            "initialize" => Some(success_response(id, self.initialize(&params))),
            "ping" => Some(success_response(id, json!({}))),
            "tools/list" => Some(success_response(id, json!({ "tools": tools() }))),
            "tools/call" => Some(success_response(id, self.call_tool(&params))),
            other => Some(error_response(
                id,
                -32601,
                format!("Method not found: {other}"),
            )),
        }
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or(PROTOCOL_VERSION);
        let version = match requested {
            "2024-11-05" | "2025-03-26" | "2025-06-18" => requested,
            _ => PROTOCOL_VERSION,
        };

        let name = params
            .pointer("/clientInfo/name")
            .and_then(Value::as_str)
            .unwrap_or("mcp");
        let client_version = params
            .pointer("/clientInfo/version")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let actor = if client_version.is_empty() {
            name.to_string()
        } else {
            format!("{name} {client_version}")
        };
        self.control.set_actor(actor);

        json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": SERVER_NAME,
                "version": env!("CARGO_PKG_VERSION")
            },
            "instructions": "meow 是本机代理控制工具。切换节点前先调用 proxy_status 了解当前出口；只有用户明确要求时才切换。只允许在 Selector（手动选择）组中切换，自动组由内核管理；区域匹配多个节点时使用 fastest 或精确 node。自定义 DIRECT 规则用 rules_* 工具：rules_list 查看，rules_add/rules_remove 修改（默认只保存），rules_apply 或 apply=true 会重建配置并可能弹出 macOS 管理员授权。不要直接访问 127.0.0.1:9090。"
        })
    }

    fn call_tool(&mut self, params: &Value) -> Value {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return tool_error("invalid_request", "tools/call 缺少 name".to_string());
        };
        let Some(tool) = ToolKind::from_name(name) else {
            return tool_error("unknown_tool", format!("未知工具：{name}"));
        };
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        if let Err(error) = self.authorize(tool.scope()) {
            return tool_error(error.code(), self.grant_message(error));
        }

        match self.run_tool(tool, &arguments) {
            Ok(value) => tool_ok(value),
            Err(failure) => tool_error(failure.code, failure.message),
        }
    }

    fn authorize(&self, scope: AgentScope) -> Result<(), AgentError> {
        let grant = AgentGrant::load(&self.grant_path)?;
        grant.check(scope, now_unix_ms())
    }

    fn grant_message(&self, error: AgentError) -> String {
        let path = self.grant_path.display();
        match error {
            AgentError::Disabled => format!(
                "Agent 接入未开启。请在 meow desktop 设置中开启，或运行 meowctl agent enable --scopes read,test,switch（授权文件：{path}）"
            ),
            AgentError::Expired { .. } => format!(
                "Agent 接入已过期。请重新授权：meowctl agent enable --scopes read,test,switch（授权文件：{path}）"
            ),
            AgentError::ScopeDenied { .. } => {
                format!("{error}。请用 meowctl agent enable 补充权限（授权文件：{path}）")
            }
            AgentError::Io(_) | AgentError::Json(_) => {
                format!("{error}（授权文件：{path}）")
            }
        }
    }

    fn service_state(&self) -> crate::service::ServiceState {
        self.service
            .status(Some((self.control.api_url(), self.secret.as_deref())))
    }

    fn run_tool(&mut self, tool: ToolKind, arguments: &Value) -> Result<Value, ToolFailure> {
        match tool {
            ToolKind::Status => {
                let state = self.service_state();
                let report = self.control.status(state).map_err(proxy_failure)?;
                to_value(report)
            }
            ToolKind::List => {
                let args: ListArgs = parse_args(arguments)?;
                if args.group.is_some() || args.region.is_some() || args.full {
                    let detail = self
                        .control
                        .group_detail(args.group.as_deref(), args.region.as_deref(), args.full)
                        .map_err(proxy_failure)?;
                    to_value(json!({ "detail": detail }))
                } else {
                    let groups = self.control.group_summaries().map_err(proxy_failure)?;
                    to_value(json!({ "groups": groups }))
                }
            }
            ToolKind::Test => {
                let args: TestArgs = parse_args(arguments)?;
                let report = self
                    .control
                    .test_group(args.group.as_deref(), args.timeout_ms.unwrap_or(5000))
                    .map_err(proxy_failure)?;
                to_value(report)
            }
            ToolKind::Switch => {
                let args: SwitchArgs = parse_args(arguments)?;
                let target = switch_target(&args)?;
                let command = SwitchCommand {
                    group: args.group,
                    target,
                    dry_run: args.dry_run,
                    force: args.force,
                    test: args.test,
                    test_timeout_ms: args.timeout_ms.unwrap_or(5000),
                };
                let outcome = self.control.switch(&command).map_err(proxy_failure)?;
                to_value(outcome)
            }
            ToolKind::Audit => {
                let args: AuditArgs = parse_args(arguments)?;
                let tail = args.tail.unwrap_or(20).min(200);
                let path = crate::paths::user_data_dir().join(crate::proxy::AUDIT_FILE_NAME);
                let entries = read_audit_tail(&path, tail);
                to_value(json!({
                    "path": path.display().to_string(),
                    "entries": entries
                }))
            }
            ToolKind::RulesList => {
                let rules = self.rules.list().map_err(rules_failure)?;
                to_value(json!({
                    "count": rules.len(),
                    "rules": rules
                }))
            }
            ToolKind::RulesAdd => {
                let args: RuleAddArgs = parse_args(arguments)?;
                let target = args
                    .target
                    .filter(|target| !target.trim().is_empty())
                    .ok_or_else(|| {
                        ToolFailure::new("invalid_arguments", "缺少 target".to_string())
                    })?;
                let kind = match args.r#match.as_deref() {
                    None => RuleMatch::Suffix,
                    Some(value) => RuleMatch::parse(value).ok_or_else(|| {
                        ToolFailure::new(
                            "invalid_arguments",
                            format!("未知 match：{value}；可用 suffix/exact/keyword/cidr"),
                        )
                    })?,
                };
                let change = self.rules.add(&target, kind).map_err(rules_failure)?;
                let (applied, warning) = self.apply_rules_if_requested(args.apply);
                let suffix = if change.duplicate {
                    "，已存在"
                } else if applied {
                    "，已应用"
                } else {
                    "，仅保存"
                };
                self.control.record_agent_action(
                    "rules_add",
                    format!("{}（{}）{suffix}", change.rule, change.description),
                    "ok",
                    warning.clone(),
                );
                to_value(json!({
                    "saved": true,
                    "applied": applied,
                    "needs_apply": !applied,
                    "duplicate": change.duplicate,
                    "rule": change.rule,
                    "description": change.description,
                    "rules": change.rules,
                    "warning": warning
                }))
            }
            ToolKind::RulesRemove => {
                let args: RuleRemoveArgs = parse_args(arguments)?;
                let selector = match (args.index, args.target) {
                    (Some(index), None) => RuleSelector::Index(index),
                    (None, Some(target)) if !target.trim().is_empty() => {
                        RuleSelector::Target(target)
                    }
                    (Some(_), Some(_)) => {
                        return Err(ToolFailure::usage("index 和 target 只能提供一个"));
                    }
                    (None, Some(_)) => return Err(ToolFailure::usage("target 不能为空")),
                    (None, None) => return Err(ToolFailure::usage("需要 index 或 target")),
                };
                let change = self.rules.remove(&selector).map_err(rules_failure)?;
                let (applied, warning) = self.apply_rules_if_requested(args.apply);
                self.control.record_agent_action(
                    "rules_remove",
                    format!(
                        "{}（{}）{}",
                        change.rule,
                        change.description,
                        if applied {
                            "，已应用"
                        } else {
                            "，仅保存"
                        }
                    ),
                    "ok",
                    warning.clone(),
                );
                to_value(json!({
                    "saved": true,
                    "applied": applied,
                    "needs_apply": !applied,
                    "removed": change.rule,
                    "description": change.description,
                    "rules": change.rules,
                    "warning": warning
                }))
            }
            ToolKind::RulesApply => match self.rules.apply(self.secret.as_deref()) {
                Ok(()) => {
                    let rules = self.rules.list().map_err(rules_failure)?;
                    self.control.record_agent_action(
                        "rules_apply",
                        format!("已应用 {} 条规则", rules.len()),
                        "ok",
                        None,
                    );
                    to_value(json!({
                        "applied": true,
                        "rules": rules
                    }))
                }
                Err(error) => {
                    self.control.record_agent_action(
                        "rules_apply",
                        "应用规则失败",
                        "error",
                        Some(error.to_string()),
                    );
                    Err(rules_failure(error))
                }
            },
        }
    }

    fn apply_rules_if_requested(&self, apply: bool) -> (bool, Option<String>) {
        if !apply {
            return (false, None);
        }
        match self.rules.apply(self.secret.as_deref()) {
            Ok(()) => (true, None),
            Err(error) => (false, Some(format!("规则已保存，但应用失败：{error}"))),
        }
    }
}

fn rules_failure(error: ServiceError) -> ToolFailure {
    let code = match &error {
        ServiceError::Validation(_) => "rules_invalid",
        ServiceError::Authorization(_) => "admin_denied",
        ServiceError::Io(_) | ServiceError::Json(_) => "rules_io",
        _ => "rules_error",
    };
    ToolFailure::new(code, error.to_string())
}

#[derive(Debug, Clone, Copy)]
enum ToolKind {
    Status,
    List,
    Test,
    Switch,
    Audit,
    RulesList,
    RulesAdd,
    RulesRemove,
    RulesApply,
}

impl ToolKind {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "proxy_status" => Some(Self::Status),
            "proxy_list" => Some(Self::List),
            "proxy_test" => Some(Self::Test),
            "proxy_switch" => Some(Self::Switch),
            "proxy_audit" => Some(Self::Audit),
            "rules_list" => Some(Self::RulesList),
            "rules_add" => Some(Self::RulesAdd),
            "rules_remove" => Some(Self::RulesRemove),
            "rules_apply" => Some(Self::RulesApply),
            _ => None,
        }
    }

    fn scope(self) -> AgentScope {
        match self {
            Self::Status | Self::List | Self::Audit | Self::RulesList => AgentScope::Read,
            Self::Test => AgentScope::Test,
            Self::Switch => AgentScope::Switch,
            Self::RulesAdd | Self::RulesRemove | Self::RulesApply => AgentScope::Rules,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ListArgs {
    group: Option<String>,
    region: Option<String>,
    full: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TestArgs {
    group: Option<String>,
    timeout_ms: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SwitchArgs {
    group: Option<String>,
    node: Option<String>,
    region: Option<String>,
    fastest: bool,
    test: bool,
    dry_run: bool,
    force: bool,
    timeout_ms: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AuditArgs {
    tail: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RuleAddArgs {
    target: Option<String>,
    #[serde(rename = "match")]
    r#match: Option<String>,
    apply: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RuleRemoveArgs {
    index: Option<usize>,
    target: Option<String>,
    apply: bool,
}

fn switch_target(args: &SwitchArgs) -> Result<SwitchTarget, ToolFailure> {
    match (&args.node, &args.region, args.fastest) {
        (Some(node), None, false) => Ok(SwitchTarget::Node(node.clone())),
        (None, Some(region), true) => Ok(SwitchTarget::FastestInRegion(region.clone())),
        (None, Some(region), false) => Ok(SwitchTarget::Region(region.clone())),
        (None, None, true) => Ok(SwitchTarget::Fastest),
        (None, None, false) => Err(ToolFailure::usage("需要 node、region 或 fastest 之一")),
        (Some(_), _, _) => Err(ToolFailure::usage("node 不能与 region 或 fastest 同时使用")),
    }
}

fn parse_args<T>(arguments: &Value) -> Result<T, ToolFailure>
where
    T: for<'de> Deserialize<'de>,
{
    serde_json::from_value(arguments.clone())
        .map_err(|error| ToolFailure::new("invalid_arguments", format!("工具参数无效：{error}")))
}

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, ToolFailure> {
    serde_json::to_value(value)
        .map_err(|error| ToolFailure::new("internal", format!("无法序列化结果：{error}")))
}

fn proxy_failure(error: ProxyError) -> ToolFailure {
    ToolFailure::new(error.code(), error.to_string())
}

struct ToolFailure {
    code: &'static str,
    message: String,
}

impl ToolFailure {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn usage(message: impl Into<String>) -> Self {
        Self::new("usage", message)
    }
}

fn success_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_response(id: Value, code: i64, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn tool_ok(value: Value) -> Value {
    let payload = json!({ "ok": true, "data": value });
    json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
        }],
        "isError": false
    })
}

fn tool_error(code: &str, message: impl Into<String>) -> Value {
    let payload = json!({
        "ok": false,
        "error": { "code": code, "message": message.into() }
    });
    json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
        }],
        "isError": true
    })
}

fn tools() -> Vec<Value> {
    vec![
        tool(
            "proxy_status",
            "代理状态",
            "查看 meow 代理服务状态、主组、当前出口链路、延迟、订阅额度和本次流量。只读。",
            empty_schema(),
            true,
            true,
        ),
        tool(
            "proxy_list",
            "代理组与节点",
            "列出代理组；指定 group 时返回该组的区域摘要，full=true 展开全部节点。只读。",
            json!({
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "代理组名；缺省使用主组" },
                    "region": { "type": "string", "description": "区域代码或名称，例如 TW、香港" },
                    "full": { "type": "boolean", "description": "展开所有节点而不是区域摘要" }
                },
                "additionalProperties": false
            }),
            true,
            true,
        ),
        tool(
            "proxy_test",
            "组内测速",
            "对 Selector 组执行一次延迟测试。可能耗时数秒到数十秒；自动组只读。",
            json!({
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "代理组名；缺省使用主组" },
                    "timeout_ms": { "type": "integer", "minimum": 1, "description": "单个节点超时，默认 5000" }
                },
                "additionalProperties": false
            }),
            false,
            true,
        ),
        tool(
            "proxy_switch",
            "切换节点",
            "切换 Selector 组的成员。可用 node 精确指定、region 按区域指定，或用 fastest 选延迟最低。返回验证后的出口链路。",
            json!({
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "代理组名；缺省使用主组" },
                    "node": { "type": "string", "description": "精确成员名，也可传嵌套自动组名" },
                    "region": { "type": "string", "description": "区域代码或名称，例如 TW、香港" },
                    "fastest": { "type": "boolean", "description": "选择延迟最低的可选节点" },
                    "test": { "type": "boolean", "description": "先测速再选最快；只能与 fastest 一起使用" },
                    "dry_run": { "type": "boolean", "description": "只解析并返回计划，不实际切换" },
                    "force": { "type": "boolean", "description": "跳过 2 秒切换冷却" },
                    "timeout_ms": { "type": "integer", "minimum": 1, "description": "测速超时，默认 5000" }
                },
                "additionalProperties": false
            }),
            false,
            true,
        ),
        tool(
            "proxy_audit",
            "操作审计",
            "查看最近的 Agent 切换/测速记录。只读。",
            json!({
                "type": "object",
                "properties": {
                    "tail": { "type": "integer", "minimum": 1, "maximum": 200, "description": "返回最近多少条，默认 20" }
                },
                "additionalProperties": false
            }),
            true,
            true,
        ),
        tool(
            "rules_list",
            "自定义直连规则",
            "列出当前自定义 DIRECT 规则及其序号。只读。",
            empty_schema(),
            true,
            true,
        ),
        tool(
            "rules_add",
            "添加直连规则",
            "让一个域名或 IP 段直连。target 例如 example.com 或 10.0.0.0/8；match 默认 suffix（域名及子域名），也可用 exact、keyword、cidr。默认只保存；apply=true 会重建配置并可能弹出 macOS 管理员授权。",
            json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "域名或 IP/CIDR，例如 example.com、1.2.3.4、10.0.0.0/8" },
                    "match": {
                        "type": "string",
                        "enum": ["suffix", "exact", "keyword", "cidr"],
                        "description": "匹配方式；默认 suffix（域名及子域名）"
                    },
                    "apply": { "type": "boolean", "description": "保存后立即应用；默认 false。应用可能弹出管理员授权" }
                },
                "required": ["target"],
                "additionalProperties": false
            }),
            false,
            true,
        ),
        tool(
            "rules_remove",
            "删除直连规则",
            "删除一条自定义 DIRECT 规则。index 来自 rules_list（从 1 开始）；也可以用 target 精确匹配。默认只保存；apply=true 会重建配置并可能弹出管理员授权。",
            json!({
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "minimum": 1, "description": "rules_list 返回的序号，从 1 开始" },
                    "target": { "type": "string", "description": "按目标精确匹配，例如 example.com" },
                    "apply": { "type": "boolean", "description": "保存后立即应用；默认 false" }
                },
                "additionalProperties": false
            }),
            false,
            false,
        ),
        tool(
            "rules_apply",
            "应用直连规则",
            "把已保存的自定义规则写入配置并热加载。可能弹出 macOS 管理员授权，耗时取决于订阅更新。",
            empty_schema(),
            false,
            true,
        ),
    ]
}

fn tool(
    name: &str,
    title: &str,
    description: &str,
    input_schema: Value,
    read_only: bool,
    idempotent: bool,
) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "readOnlyHint": read_only,
            "destructiveHint": false,
            "idempotentHint": idempotent,
            "openWorldHint": false
        }
    })
}

fn empty_schema() -> Value {
    json!({
        "type": "object",
        "properties": {},
        "additionalProperties": false
    })
}

/// Run the stdio loop until the client closes stdin.
pub fn run_stdio<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    mut server: McpServer,
) -> io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        if line.len() > MAX_LINE_BYTES {
            let response = error_response(Value::Null, -32700, "Message too large".to_string());
            serde_json::to_writer(&mut writer, &response).map_err(io::Error::other)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(response) = server.handle_line(trimmed) {
            serde_json::to_writer(&mut writer, &response).map_err(io::Error::other)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}
