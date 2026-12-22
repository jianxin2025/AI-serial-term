# DeepSeek 实现任务单（T01–T06）

规则：只改 ticket 指定的文件；**不得修改已冻结的类型/函数签名**（`ast_core` 公共 API、MCP tool 名与参数）。
验收命令：`cargo test --workspace`。所有 `todo!()` 必须清除。遇到与 spec 冲突，停下报告，不自行改设计。

## T01 — 日志格式与 LogStore 写入
文件：`crates/ast-core/src/log.rs`
- 实现 `format_timestamp`：本地时间 `%Y-%m-%d %H:%M:%S%.3f`。
- 实现 `format_line`：`[ts] RX|TX 内容\n`；非文本字节转 `\xNN`；UTF-8 字符不拆（跨 chunk 残字节按 `\xNN` 转义）。
- 实现 `LogStore::open/append`：追加模式，建父目录，append 后 flush。
- 验收：`cargo test -p ast-core t01_` 全过。

## T02 — 游标差异读
文件：`crates/ast-core/src/log.rs`
- 实现 `LogStore::read_diff(cursor)`：读 `[cursor, EOF)`；`cursor > len` 时 `reset=true` 返回全文；`cursor` 不在行边界时对齐到下一个行边界（跳过残缺行）。
- 验收：`cargo test -p ast-core t02_` 全过。

## T03 — 串口会话管理
文件：`crates/ast-core/src/manager.rs`（可新增私有子模块）
- `list_ports`：`serialport::available_ports`。
- `open_port`：校验 config；已打开则 `AlreadyOpen`；建读 task（`serialport` 阻塞读放 `spawn_blocking` 或 `tokio_serial`，任选，但读 task 收到 chunk 必须顺序：写日志 → 写 1 MiB 环形缓冲 → broadcast）；默认日志路径 `logs/<name>/<YYYYMMDD-HHMMSS>.log`。
- `close_port` / `list_open`：取消读 task、flush 并关闭日志；未打开返回 `NotOpen`。
- 实现 `validate_config` 的 baud_rate > 0 校验。
- 并发硬约束（spec §2）：任何操作不得暂停/清空读 task。
- 验收：`cargo test -p ast-core t03_`（新增 pty 集成测试可选，Linux 用 `serialport` + pty 或 mock 读源）。

## T04 — 发送、缓冲读取、日志读取入口
文件：`crates/ast-core/src/manager.rs`
- `send`：写互斥锁；同时以 `Direction::Tx` 写日志。
- `read_recent`：取环形缓冲尾部 max_bytes（UTF-8 lossy 由调用方处理）。
- `read_log` / `read_log_diff`：委托 `LogStore`。
- 验收：`cargo test -p ast-core t04_`。

## T05 — MCP 工具 schema 与 dispatch
文件：`crates/ast-mcp/src/tools.rs`（可新增 `transport.rs`）
- `list_tool_schemas()`：按 spec §4 输出 8 个工具的 JSON schema。
- `dispatch()`：参数校验（非法 hex、空数据、缺 port → `Err(msg)`，上层映射 `isError: true`）。
- Streamable HTTP 服务端 `POST /mcp`：默认绑 `127.0.0.1:9527`；LAN 绑定无 token 拒绝启动（fail closed）。
- `ast mcp-stdio` 代理（stdio ↔ HTTP）。
- 验收：`cargo test -p ast-mcp` + 手工 curl `initialize` / `tools/list` / `tools/call`。

## T06 — GUI 与入口
文件：`crates/ast-gui/src/main.rs`
- argv 分发：默认 GUI + 内嵌 MCP HTTP；`mcp-stdio`；`--headless`。
- egui v1（spec §6）：工具栏、每端口页签、带时间戳终端视图（RX/TX 着色、可暂停滚动）、底部发送框+历史、状态栏日志路径。
- 验收：Windows 上手工验收（用户截图确认）；`cargo build --workspace` 通过。
