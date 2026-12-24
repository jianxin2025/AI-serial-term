//! T05 验收测试：tool schema、JSON-RPC 分发、HTTP 配置。不依赖串口硬件。

use ast_core::PortManager;
use ast_mcp::http::HttpConfig;
use ast_mcp::rpc::handle_jsonrpc;
use ast_mcp::tools::list_tool_schemas;
use serde_json::{json, Value};
use std::sync::Arc;

const TOOL_NAMES: [&str; 8] = [
    "list_ports",
    "open_port",
    "close_port",
    "port_status",
    "send",
    "read",
    "read_log",
    "read_log_diff",
];

/// 发一条带 id 的 JSON-RPC 请求并取回响应。
fn rpc(method: &str, params: Value) -> Value {
    let manager = PortManager::new();
    handle_jsonrpc(
        &manager,
        json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}),
    )
    .expect("request with id must produce a response")
}

#[test]
fn t05_tool_schemas_has_eight_tools() {
    let schema = list_tool_schemas();
    let tools = schema["tools"].as_array().expect("tools must be an array");
    assert_eq!(tools.len(), 8);

    let mut names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    names.sort_unstable();
    let mut expected = TOOL_NAMES.to_vec();
    expected.sort_unstable();
    assert_eq!(names, expected);

    for tool in tools {
        assert!(tool["description"].as_str().is_some());
        assert_eq!(tool["inputSchema"]["type"].as_str(), Some("object"));
    }
}

#[test]
fn t05_initialize_reports_server_info() {
    let resp = rpc("initialize", json!({"protocolVersion": "2024-11-05"}));
    assert_eq!(resp["jsonrpc"].as_str(), Some("2.0"));
    assert_eq!(resp["id"].as_i64(), Some(1));
    assert_eq!(
        resp["result"]["serverInfo"]["name"].as_str(),
        Some("ai-serial-term")
    );
    assert_eq!(
        resp["result"]["protocolVersion"].as_str(),
        Some("2024-11-05")
    );
    assert!(resp["result"]["capabilities"]["tools"].is_object());
}

#[test]
fn t05_tools_list_has_eight_tools() {
    let resp = rpc("tools/list", json!({}));
    let tools = resp["result"]["tools"]
        .as_array()
        .expect("tools must be an array");
    assert_eq!(tools.len(), 8);
}

#[test]
fn t05_tools_call_unknown_tool_is_error() {
    let resp = rpc("tools/call", json!({"name": "no_such_tool", "arguments": {}}));
    assert_eq!(resp["result"]["isError"].as_bool(), Some(true));
}

#[test]
fn t05_tools_call_missing_port_is_error() {
    let resp = rpc("tools/call", json!({"name": "read_log", "arguments": {}}));
    assert_eq!(resp["result"]["isError"].as_bool(), Some(true));
    let text = resp["result"]["content"][0]["text"]
        .as_str()
        .expect("error content must be text");
    assert!(text.contains("port"), "unexpected message: {text}");
}

#[test]
fn t05_send_bad_hex_is_error() {
    let resp = rpc(
        "tools/call",
        json!({
            "name": "send",
            "arguments": {"port": "COM_TEST", "data": "zz", "encoding": "hex"}
        }),
    );
    assert_eq!(resp["result"]["isError"].as_bool(), Some(true));
}

#[test]
fn t05_notification_returns_none() {
    let manager = PortManager::new();
    let resp = handle_jsonrpc(
        &manager,
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    );
    assert!(resp.is_none());
}

#[test]
fn t05_unknown_method_returns_32601() {
    let resp = rpc("no/such/method", json!({}));
    assert_eq!(resp["error"]["code"].as_i64(), Some(-32601));
}

#[test]
fn t05_http_config_defaults() {
    let cfg = HttpConfig::default();
    assert_eq!(cfg.port, 9527);
    assert!(!cfg.bind_lan);
    assert!(cfg.token.is_none());
}

#[test]
fn t05_serve_refuses_lan_without_token() {
    let err = ast_mcp::http::serve(
        Arc::new(PortManager::new()),
        HttpConfig {
            port: 0,
            bind_lan: true,
            token: None,
        },
    )
    .expect_err("bind_lan without token must fail");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn t05_serve_refuses_lan_with_empty_token() {
    let err = ast_mcp::http::serve(
        Arc::new(PortManager::new()),
        HttpConfig {
            port: 0,
            bind_lan: true,
            token: Some(String::new()),
        },
    )
    .expect_err("bind_lan with empty token must fail");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}
