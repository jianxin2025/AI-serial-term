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

MCP 服务内嵌在 GUI 里，可在界面上随时开关、改端口、开局域网。**本地 GUI 与远程 AI 可同时使用**：双方读写同一个串口，GUI 终端实时显示每一方收发（同一日志流）。

### GUI 内 MCP 控制区

工具栏下方 "MCP:" 一行：

- **启用** 复选框：开/关内嵌 MCP HTTP 服务
- **局域网** 复选框：勾选后绑定 `0.0.0.0` 允许远程 AI 访问（**必须设置令牌**，否则拒绝启动）
- **令牌** 输入框：LAN 模式的 Bearer token
- **端口**：默认 9527
- 状态指示：绿色 "运行中 127.0.0.1:9527" 或红色错误

### 两种用法

**本机 AI**：双击 `ast.exe`，MCP 默认开启监听 `127.0.0.1:9527`。客户端配 `http://127.0.0.1:9527/mcp`（无需鉴权）。

**远程 AI + 本地 GUI**：双击 `ast.exe`，勾选 **局域网**、填令牌，远程客户端配 `http://<Windows-IP>:9527/mcp` + `Authorization: Bearer <令牌>`。GUI 照常显示所有收发。

headless 模式（无 GUI 纯服务）仍可用：`ast.exe --headless --lan --token <密钥>`，但与 GUI 模式**互斥**（同占 9527 端口）。

### Windows 防火墙（远程模式）

局域网 AI 连不上时，放行 9527 端口：

```powershell
New-NetFirewallRule -DisplayName "AI-serial-term MCP" -Direction Inbound -LocalPort 9527 -Protocol TCP -Action Allow
```

### 客户端配置

#### Claude Code

本机：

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

远程：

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
