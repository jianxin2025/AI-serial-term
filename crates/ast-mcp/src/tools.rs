//! 8 个 MCP 工具的 schema 与 dispatch（T05）。
use ast_core::PortManager;
use serde_json::Value;

pub fn list_tool_schemas() -> Value {
    todo!("T05: tools/list per spec §4")
}

pub fn dispatch(_manager: &PortManager, _tool: &str, _args: Value) -> Result<Value, String> {
    todo!("T05")
}
