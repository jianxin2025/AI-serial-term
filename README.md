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

MCP 服务有两种启动方式，按使用场景选择。

### 方式 A：GUI 模式（默认，本机使用）

直接双击 `ast.exe`。内嵌 MCP 服务自动启动，监听 `127.0.0.1:9527`。

- 只能被**本机** AI 客户端访问
- 无需鉴权（127.0.0.1 不暴露到网络）
- 适合：在同一台 Windows 机器上跑 Claude Code / Cursor 等 AI 工具

### 方式 B：headless 模式（局域网远程）

如果 AI 在**另一台机器**（Linux 服务器或另一台 Windows），需要 headless 模式绑定局域网地址并开启鉴权。

```powershell
# Windows 机器上，命令行运行（不要用双击）
ast.exe --headless --lan --token <你的密钥> --port 9527
```

- `--lan`：绑定 `0.0.0.0`，允许局域网访问
- `--token`：必填，远程请求必须带 `Authorization: Bearer <你的密钥>`，否则拒绝启动（fail closed）
- 只提供 MCP 服务，无 GUI

**两种模式不要同时跑**：GUI 模式已经占了 9527 端口，再启动 headless 会冲突。想用远程 AI 就先关闭 GUI，用 headless 模式。

### 客户端配置

#### Claude Code

本机（方式 A）：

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

远程（方式 B）：

```json
{
  "mcpServers": {
    "ai-serial-term": {
      "type": "http",
      "url": "http://<Windows-IP>:9527/mcp",
      "headers": {
        "Authorization": "Bearer <你的密钥>"
      }
    }
  }
}
```

#### stdio 客户端（Cursor、Cline 等）

只支持 stdio 的客户端用内置代理转发到 HTTP 服务。

本机：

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

远程：

```json
{
  "mcpServers": {
    "ai-serial-term": {
      "command": "C:\\path\\to\\ast.exe",
      "args": ["mcp-stdio", "--host", "<Windows-IP>", "--port", "9527", "--token", "<你的密钥>"]
    }
  }
}
```

### Windows 防火墙（远程模式）

局域网 AI 连不上时，检查 Windows 防火墙放行 9527 端口：

```powershell
New-NetFirewallRule -DisplayName "AI-serial-term MCP" -Direction Inbound -LocalPort 9527 -Protocol TCP -Action Allow
```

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

### 典型工作流

1. `list_ports` → 找到目标串口（如 `COM3`）
2. `open_port {port: "COM3", baud: 115200}` → 返回日志路径
3. `send {port: "COM3", data: "ls /", append: "crlf"}` → 发命令
4. `read_log_diff {port: "COM3", cursor: 0}` → 拿到全部历史 + `next_cursor`
5. `read_log_diff {port: "COM3", cursor: <上次返回的 next_cursor>}` → 只拿新增内容
6. `close_port {port: "COM3"}` → 关闭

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
