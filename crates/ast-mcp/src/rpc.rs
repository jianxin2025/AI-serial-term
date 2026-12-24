//! JSON-RPC 2.0 分发：把 MCP 请求映射到 `tools::dispatch`。
//! 无 `id` 的请求视为通知，不产生响应（返回 None）。

use crate::tools::{dispatch, list_tool_schemas};
use ast_core::PortManager;
use serde_json::{json, Value};

pub fn handle_jsonrpc(manager: &PortManager, req: Value) -> Option<Value> {
    // 通知（无 id）不响应；非对象请求同样按通知处理。
    let id = req.get("id")?.clone();
    let method = match req.get("method").and_then(Value::as_str) {
        Some(m) => m,
        None => return Some(error_response(id, -32600, "invalid request")),
    };
    let params = req.get("params").cloned().unwrap_or(Value::Null);

    let result = match method {
        "initialize" => {
            let protocol_version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2024-11-05");
            json!({
                "protocolVersion": protocol_version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "ai-serial-term", "version": "0.1.0"}
            })
        }
        "ping" => json!({}),
        "tools/list" => list_tool_schemas(),
        "tools/call" => {
            let name = match params.get("name").and_then(Value::as_str) {
                Some(n) => n,
                None => return Some(error_response(id, -32602, "invalid params: missing tool name")),
            };
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            match dispatch(manager, name, args) {
                Ok(value) => json!({
                    "content": [{"type": "text", "text": value.to_string()}],
                    "isError": false
                }),
                Err(message) => json!({
                    "content": [{"type": "text", "text": message}],
                    "isError": true
                }),
            }
        }
        _ => return Some(error_response(id, -32601, "method not found")),
    };

    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message}
    })
}
