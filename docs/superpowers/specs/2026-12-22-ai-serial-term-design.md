# AI-serial-term 设计文档

- **日期**：2026-12-22
- **目标**：Rust 编写、Windows 部署的串口工具。本地 GUI 手动收发，MCP 供本地/远程 AI 操作，多串口并发，日志带时间戳，支持全文与增量差异读取。
- **参考**：需求 `Requirements_Document.md`；先例 `../SerialRUN`（仅借鉴思想，不复制代码，BSL 1.1）。

## 1. 进程与 crate 划分

单一可执行 `ast.exe`，workspace 三个 crate：

| crate | 职责 | 依赖 |
|-------|------|------|
| `ast-core` | 串口会话管理、读线程、日志写入、游标差异读、配置 | `tokio-serial`/`serialport`、`tokio`、`serde` |
| `ast-mcp` | MCP 协议层：Streamable HTTP 服务端 + stdio 代理；tool schema 与 dispatch | `ast-core`、`axum`（或手写 HTTP） |
| `ast-gui` | egui 本地界面，调用 `ast-core` 的同一个 `PortManager` 实例 | `ast-core`、`eframe` |

运行模式（argv 分发）：

- 无参数：GUI + 内嵌 MCP HTTP 服务（同进程共享 `PortManager`）
- `ast mcp-stdio --host --port`：stdio↔HTTP MCP 代理（给仅支持 stdio 的客户端）
- `ast --headless`：无 GUI 服务端（后续可选，v1 可只留接口）

## 2. ast-core 契约（Fable5 冻结，DeepSeek 不得改签名）

```rust
pub struct PortConfig {
    pub name: String,          // "COM3" on Windows
    pub baud_rate: u32,        // 115200
    pub data_bits: u8,         // 5..=8, default 8
    pub parity: Parity,        // None/Odd/Even
    pub stop_bits: u8,         // 1/2
}

pub enum Direction { Rx, Tx }

pub struct PortInfo { pub config: PortConfig, pub log_path: PathBuf, pub is_open: bool }

/// 游标 = 日志文件字节偏移。多个读者各自持有，互不干扰。
pub struct LogDiff {
    pub content: String,   // UTF-8 lossy，区间 [cursor, next_cursor)
    pub next_cursor: u64,
    pub reset: bool,       // true = cursor 超出文件长度被截断，content 为从头全部
}
```

`PortManager` 方法（trait 或 inherent，统一 Result<T, CoreError>）：

- `list_ports() -> Result<Vec<String>>`（系统可用串口枚举）
- `open_port(cfg: PortConfig, log_path: Option<PathBuf>) -> Result<PortInfo>`
- `close_port(name: &str) -> Result<()>`
- `list_open() -> Vec<PortInfo>`
- `send(name: &str, data: &[u8]) -> Result<()>`（写方向互斥锁）
- `read_recent(name: &str, max_bytes: usize) -> Result<Vec<u8>>`（实时环形缓冲尾部）
- `read_log(name: &str) -> Result<LogDiff>`（等价 `read_log_diff(name, 0)` 但语义为全文）
- `read_log_diff(name: &str, cursor: u64) -> Result<LogDiff>`
- `clear_buffer(name: &str) -> Result<()>`

### 并发模型（硬约束）

每串口一个会话：一个 `tokio` 读任务 + 一个写互斥锁 + 一个环形缓冲（默认 1 MiB）+ 一个日志文件句柄。
读任务收到 chunk 后顺序做三件事：① 追加日志文件（带时间戳行）② 写环形缓冲 ③ 通知 GUI（broadcast channel）。
**任何 MCP 操作不得暂停/清空读任务**（SerialRUN `send_command` 的缺陷，禁止复现）。

## 3. 日志格式与游标

- 文件：默认 `logs/<port>/<YYYYMMDD-HHMMSS>.log`（`open_port` 时可指定 `log_path`；port 为 Windows 保留名 COM/LPT/CON 等时目录加 `port_` 前缀）
- 行切分：以串口流内容中的真实换行（`\r\n` / `\n`）为界；chunk 边界任意，跨 chunk 的半行缓冲待合并（LineSplitter）。
  挂起超过 1s 无后续数据则超时刷出（如无换行的 shell 提示符）；TX 离散写入当场成行；关闭会话刷出全部挂起
- 每行前缀：`[YYYY-MM-DD HH:MM:SS.mmm] RX|TX 内容`
  - 非文本字节以 `\xNN` 转义保留；UTF-8 按字符边界切行，不拆字符
  - 本地时区，毫秒精度
- `read_log_diff(cursor)`：读 `[cursor, file_len)`，按行边界切（返回的 `next_cursor` 永远落在行边界或 EOF）
- cursor > file_len：`reset=true`，返回全文，`next_cursor=file_len`

## 4. MCP 工具表（8 个）

| tool | 参数 | 返回 |
|------|------|------|
| `list_ports` | 无 | 系统串口列表 |
| `open_port` | `port, baud(default 115200), data_bits(8), parity(none), stop_bits(1), log_path?` | `PortInfo` |
| `close_port` | `port` | ok |
| `port_status` | 无 | 当前打开的 `PortInfo[]` + 各自日志路径 |
| `send` | `port, data, encoding:"text"|"hex", append:"none"|"cr"|"lf"|"crlf"` | 发送字节数 |
| `read` | `port, max_bytes?` | 环形缓冲内容（带时间戳回显） |
| `read_log` | `port` | 全文 + `next_cursor` |
| `read_log_diff` | `port, cursor(default 0)` | `LogDiff { content, next_cursor, reset }` |

## 5. 传输

- MCP 端点为 **Streamable HTTP**（`POST /mcp`），默认绑 `127.0.0.1:9527`
- LAN 访问需显式配置 `mcp_bind_lan=true` + `mcp_token`；无 token 时绑定局域网必须拒绝启动（fail closed）
- `ast mcp-stdio` 代理：读 stdin 的 MCP 消息转发 HTTP，响应写 stdout

## 6. GUI v1（egui）

- 顶部工具栏：端口下拉、波特率/数据位/校验/停止位、打开/关闭、文本/HEX 发送切换、CR/LF
- 每端口一个页签（多串口并发）
- 终端视图：`[时间戳] RX/TX 内容`，RX/TX 不同颜色，自动滚动，可暂停滚动
- 底部发送框 + 历史记录
- 状态栏：当前日志路径

## 7. 错误处理

- 开已打开的端口、操作未打开端口、发送空数据、非法 hex 字符串：明确 `CoreError` 变体 + 可读 message，MCP 侧映射为 `isError: true` 的 tool result，不崩进程
- 串口设备拔出：读任务退出并标记会话断开，`port_status` 可见，`close_port` 可清理

## 8. 测试

- 单元测试（`ast-core`）：时间戳格式、hex/text 编码、游标差异（增量/边界/截断 reset/多游标）、环形缓冲
- 集成测试：Linux 上用 `socat`/`nix` pty 对模拟串口跑 open/send/read/log 全链路（CI 用）；Windows 手工验收
- GUI：手工验收（DeepSeek 无多模态，由用户截图确认）

## 9. 分工流程

1. Fable5：spec（本文件）+ workspace 框架（trait、schema、失败测试）+ ticket（`docs/tickets/`）
2. DeepSeek：按 ticket 实现，接口签名不可改，验收 = 对应 `cargo test` 通过
3. Fable5：审核 diff（并发、错误路径、Windows COM 行为）+ 跑测试
