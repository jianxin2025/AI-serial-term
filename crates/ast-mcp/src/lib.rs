//! ast-mcp: MCP 协议层（Streamable HTTP 服务端 + stdio 代理）+ tool dispatch。
//! 工具表见 spec §4。

pub mod http;
pub mod rpc;
pub mod stdio;
pub mod tools;
