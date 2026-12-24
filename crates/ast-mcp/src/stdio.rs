//! stdio ↔ HTTP MCP 代理：逐行读 stdin，转发到 HTTP 端点，响应写 stdout。
//! 每条 stdin 行是一条完整 JSON-RPC 消息（MCP stdio 约定）。

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;

pub fn run(host: &str, port: u16, token: Option<String>) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let body = line.as_bytes();

        let mut request = format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        if let Some(token) = token.as_deref() {
            request.push_str("Authorization: Bearer ");
            request.push_str(token);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");

        let mut stream = TcpStream::connect((host, port))?;
        stream.write_all(request.as_bytes())?;
        stream.write_all(body)?;
        stream.flush()?;

        let mut response = Vec::new();
        stream.read_to_end(&mut response)?;
        let body = response_body(&response);
        // 202/空 body（通知）不输出。
        if body.is_empty() {
            continue;
        }
        stdout.write_all(body)?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}

/// 取 `\r\n\r\n` 之后的响应体；202 视为无响应体。
fn response_body(response: &[u8]) -> &[u8] {
    let Some(pos) = response.windows(4).position(|w| w == b"\r\n\r\n") else {
        return &[];
    };
    if let Some(line_end) = response[..pos].windows(2).position(|w| w == b"\r\n") {
        let status = response[..line_end].split(|&b| b == b' ').nth(1);
        if status == Some(&b"202"[..]) {
            return &[];
        }
    }
    &response[pos + 4..]
}
