//! 最小 HTTP/1.1 传输层（MCP Streamable HTTP）。
//! 仅实现 `POST /mcp` 单请求/单响应；默认仅绑本地，LAN 绑定必须带 token（fail closed）。

use crate::rpc::handle_jsonrpc;
use ast_core::PortManager;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

/// HTTP 传输配置。
#[derive(Debug, Clone)]
pub struct HttpConfig {
    /// 监听端口，默认 9527。
    pub port: u16,
    /// true 时绑定 0.0.0.0（需 token）；false 时绑定 127.0.0.1。
    pub bind_lan: bool,
    /// 可选 Bearer token；设置后所有请求必须携带 Authorization 头。
    pub token: Option<String>,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            port: 9527,
            bind_lan: false,
            token: None,
        }
    }
}

/// 阻塞式启动 HTTP 服务；每连接一个线程。
pub fn serve(manager: Arc<PortManager>, cfg: HttpConfig) -> std::io::Result<()> {
    let HttpConfig {
        port,
        bind_lan,
        token,
    } = cfg;

    // fail closed：LAN 暴露必须带非空 token。
    if bind_lan && token.as_deref().map_or(true, |t| t.is_empty()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "bind_lan requires token",
        ));
    }

    let addr = if bind_lan {
        format!("0.0.0.0:{port}")
    } else {
        format!("127.0.0.1:{port}")
    };
    let listener = TcpListener::bind(addr)?;
    let token = Arc::new(token);

    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        let manager = Arc::clone(&manager);
        let token = Arc::clone(&token);
        std::thread::spawn(move || {
            let _ = handle_conn(stream, &manager, token.as_deref());
        });
    }
    Ok(())
}

/// 处理单个连接：解析请求 → 鉴权 → JSON-RPC → 写响应。
fn handle_conn(
    mut stream: TcpStream,
    manager: &PortManager,
    token: Option<&str>,
) -> std::io::Result<()> {
    // 半开连接最多占用线程 30 秒。
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let (head, body) = read_request(&mut stream)?;
    let req = match parse_head(&head) {
        Some(req) => req,
        None => return reject(&mut stream, "400 Bad Request", b"bad request"),
    };
    if req.path != "/mcp" {
        return reject(&mut stream, "404 Not Found", b"not found");
    }
    if !req.method.eq_ignore_ascii_case("POST") {
        return reject(&mut stream, "405 Method Not Allowed", b"method not allowed");
    }
    if !authorized(token, &req.headers) {
        return reject(&mut stream, "401 Unauthorized", b"unauthorized");
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => return reject(&mut stream, "400 Bad Request", b"invalid json"),
    };

    match handle_jsonrpc(manager, request) {
        Some(resp) => {
            let body = resp.to_string();
            write_response(
                &mut stream,
                "200 OK",
                "application/json",
                Some(body.as_bytes()),
            )
        }
        // 通知无响应体：202 + 空 body。
        None => write_response(&mut stream, "202 Accepted", "application/json", None),
    }
}

struct RequestHead {
    method: String,
    path: String,
    /// 头名统一转小写，便于大小写不敏感匹配。
    headers: Vec<(String, String)>,
}

/// 读取完整请求：头部到 `\r\n\r\n`，再按 Content-Length 读 body。
fn read_request(stream: &mut TcpStream) -> std::io::Result<(String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];

    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 64 * 1024 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "request headers too large",
            ));
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "connection closed before request headers",
            ));
        }
        buf.extend_from_slice(&chunk[..n]);
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let content_length = match header_value(&head, "content-length") {
        Some(value) => value.parse::<usize>().map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "bad content-length")
        })?,
        None => 0,
    };

    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Ok((head, body))
}

/// 取头部字段值（头名大小写不敏感，跳过请求行）。
fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case(name) {
            Some(value.trim())
        } else {
            None
        }
    })
}

fn parse_head(head: &str) -> Option<RequestHead> {
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next()?.split_whitespace();
    let method = request_line.next()?.to_string();
    let path = request_line
        .next()?
        .split('?')
        .next()
        .unwrap_or("")
        .to_string();
    let headers = lines
        .filter(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    Some(RequestHead {
        method,
        path,
        headers,
    })
}

/// token 未配置时放行；配置后要求 `Authorization: Bearer <token>`。
fn authorized(token: Option<&str>, headers: &[(String, String)]) -> bool {
    let Some(expected) = token else {
        return true;
    };
    headers.iter().any(|(name, value)| {
        name.as_str() == "authorization"
            && match value.get(..7) {
                Some(prefix) if prefix.eq_ignore_ascii_case("Bearer ") => {
                    &value.as_str()[7..] == expected
                }
                _ => false,
            }
    })
}

fn reject(stream: &mut TcpStream, status: &str, body: &[u8]) -> std::io::Result<()> {
    write_response(stream, status, "text/plain; charset=utf-8", Some(body))
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: Option<&[u8]>,
) -> std::io::Result<()> {
    let body = body.unwrap_or(&[]);
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}
