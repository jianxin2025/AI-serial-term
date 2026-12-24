# AI Serial Term

带 MCP 接口的串口终端：Windows 本地 GUI 手动收发，同时让本地/远程 AI 通过 MCP 操作串口。日志自动带时间戳，支持增量差异读取，多串口并发。

## 下载

https://github.com/jianxin2025/AI-serial-term/releases/latest → `ast.exe`（单文件，无需安装）。

## GUI 使用

双击 `ast.exe`。启动后同时开启本地 MCP 服务（`http://127.0.0.1:9527/mcp`）。

1. 顶部工具栏：点 **Refresh ports** 刷新可用串口，Port 下拉选择或手输（如 `COM3`），设置 Baud（默认 115200）/ Data / Parity / Stop，点 **Open**
2. 打开后出现该端口页签；终端区显示带时间戳的收发内容，每 100ms 刷新
3. 底部发送框：输入后按 **Enter** 或 **Send** 发送；勾 **HEX** 按十六进制发送（如 `01 03 00 00`），勾 **CR+LF** 自动追加 `\r\n`
4. 多串口：重复 Open，每个端口一个页签；点页签切换，点 **x** 关闭
5. 底部状态栏显示当前端口日志文件路径，默认 `logs/<端口>/<YYYYMMDD-HHMMSS>.log`
6. 错误信息（非法 HEX、端口打不开等）红色显示在状态栏

## MCP 接入

### 本地 AI（HTTP，最简单）

MCP 端点为 Streamable HTTP：`http://127.0.0.1:9527/mcp`（无鉴权，仅本机可访问）。

Claude Code 示例（`.mcp.json` 或 `claude mcp add`）：

```json
{
  "mcpServers": {
    "ai-serial-term": {
      "type": "http",
      "url": "http://127.0.0.1:9527/mcp"
    }
  }
}
```

### 只支持 stdio 的客户端

用内置代理转发到运行中的 HTTP 服务：

```
ast.exe mcp-stdio --host 127.0.0.1 --port 9527
```

`.mcp.json` 示例：

```json
{
  "mcpServers": {
    "ai-serial-term": {
      "command": "C:\\path\\to\\ast.exe",
      "args": ["mcp-stdio"]
    }
  }
}
```

### 远程 AI（局域网）

在运行 `ast.exe` 的 Windows 机器上，以 headless 模式开局域网服务（必须带 token，否则拒绝启动）：

```
ast.exe --headless --lan --token <你的密钥> --port 9527
```

远程 AI 侧（Linux/Windows 均可）用 HTTP 端点 `http://<Windows-IP>:9527/mcp`，带请求头 `Authorization: Bearer <你的密钥>`；或本地跑 `ast mcp-stdio --host <Windows-IP> --port 9527 --token <你的密钥>` 转发。

Windows 防火墙需放行 9527 端口。

## MCP 工具（8 个）

| 工具 | 参数 | 说明 |
|------|------|------|
| `list_ports` | — | 列出系统可用串口 |
| `open_port` | `port`（必填）, `baud`(115200), `data_bits`(8), `parity`(none/odd/even), `stop_bits`(1/2), `log_path`(可选) | 打开串口并开始记录日志，返回日志路径 |
| `close_port` | `port` | 关闭串口 |
| `port_status` | — | 当前打开的串口列表及日志路径 |
| `send` | `port`, `data`, `encoding`(text/hex), `append`(none/cr/lf/crlf) | 发送数据，返回字节数 |
| `read` | `port`, `max_bytes`(65536) | 读实时接收缓冲（最近数据） |
| `read_log` | `port` | 读完整日志（`content` + `next_cursor`） |
| `read_log_diff` | `port`, `cursor`(默认 0) | **增量读**：只返回 `cursor` 之后的新内容 |

### 增量读日志（`read_log_diff`）

日志行格式：`[YYYY-MM-DD HH:MM:SS.mmm] RX|TX 内容`。每次调用返回 `{content, next_cursor, reset}`：

- 把返回的 `next_cursor` 传给下次调用的 `cursor`，就只拿到新增内容，不用每次传全量日志
- 多个 AI 客户端各自持游标，互不影响
- `reset: true` 表示游标超出文件（日志被截断/轮转），`content` 为从头全文，需重置本地游标
- 非文本字节以 `\xNN` 转义；UTF-8 字符不会拆断

## 命令行模式

```
ast                                   GUI + 内嵌 MCP HTTP（默认）
ast --headless [--port p] [--lan] [--token t]  仅 MCP HTTP 服务
ast mcp-stdio [--host h] [--port p] [--token t] stdio ↔ HTTP 代理
ast --help                            帮助
```

## 从源码构建

```
cargo build --release -p ast-gui
```

产物 `target/release/ast.exe`。CI（GitHub Actions）在 Windows 上构建、测试并发布 Release；tag `v*` 触发自动发布。
