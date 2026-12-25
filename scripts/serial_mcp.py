#!/usr/bin/env python3
"""串口 MCP 快速客户端：一次调用发命令+等回显，避免 sleep 盲等与全量重读。
用法: SERIAL_MCP_TOKEN=<令牌> python3 serial_mcp.py <cmd> [cmd...]
可选环境变量: SERIAL_MCP_HOST (默认 http://127.0.0.1:9527/mcp), SERIAL_MCP_PORT (默认 COM3)
"""
import json, os, sys, time, urllib.request

HOST = os.environ.get("SERIAL_MCP_HOST", "http://127.0.0.1:9527/mcp")
TOKEN = os.environ.get("SERIAL_MCP_TOKEN", "")
PORT = os.environ.get("SERIAL_MCP_PORT", "COM3")

def rpc(method, params, rid):
    body = json.dumps({"jsonrpc": "2.0", "id": rid, "method": method, "params": params}).encode()
    headers = {"Content-Type": "application/json"}
    if TOKEN:
        headers["Authorization"] = f"Bearer {TOKEN}"
    req = urllib.request.Request(HOST, data=body, headers=headers)
    return json.load(urllib.request.urlopen(req, timeout=10))

def call(tool, arguments, rid):
    return rpc("tools/call", {"name": tool, "arguments": arguments}, rid)

def main(cmds):
    # 记录游标，避免每次全量重读
    st = call("port_status", {}, 1)
    cursor = 0
    for info in json.loads(st["result"]["content"][0]["text"]):
        if info["port"] == PORT:
            diff = call("read_log_diff", {"port": PORT, "cursor": 0}, 2)["result"]["content"][0]["text"]
            cursor = json.loads(diff)["next_cursor"]
            break

    rid = 10
    out = []
    for cmd in cmds:
        call("send", {"port": PORT, "data": cmd, "append": "crlf"}, rid); rid += 1
        # 首次快读拿 echo，之后等到提示符行；最长 5s
        deadline = time.time() + 5
        seen_echo = False
        while time.time() < deadline:
            time.sleep(0.15)
            diff = call("read_log_diff", {"port": PORT, "cursor": cursor}, rid); rid += 1
            d = json.loads(diff["result"]["content"][0]["text"])
            cursor = d["next_cursor"]
            if not d["content"]:
                continue
            out.append(d["content"])
            if not seen_echo:
                seen_echo = True
                continue  # 先拿到 echo 行即可，等结果行出现提示符再停
            if d["content"].rstrip().endswith("#"):
                break
    print("".join(out))

if __name__ == "__main__":
    main(sys.argv[1:] or ["uname -a"])
