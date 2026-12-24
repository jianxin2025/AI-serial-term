//! 8 个 MCP 工具的 schema 与 dispatch（T05）。
use ast_core::{LogDiff, Parity, PortConfig, PortInfo, PortManager};
use serde_json::{json, Value};
use std::path::PathBuf;

/// spec §4 的 8 个工具。
pub fn list_tool_schemas() -> Value {
    json!({
        "tools": [
            {
                "name": "list_ports",
                "description": "List serial ports available on the system.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            },
            {
                "name": "open_port",
                "description": "Open a serial port and start a session; a timestamped log file is created automatically.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": {"type": "string", "description": "Port name, e.g. COM3 or /dev/ttyUSB0"},
                        "baud": {"type": "number", "default": 115200},
                        "data_bits": {"type": "number", "enum": [5, 6, 7, 8], "default": 8},
                        "parity": {"type": "string", "enum": ["none", "odd", "even"], "default": "none"},
                        "stop_bits": {"type": "number", "enum": [1, 2], "default": 1},
                        "log_path": {"type": "string", "description": "Optional explicit log file path"}
                    },
                    "required": ["port"],
                    "additionalProperties": false
                }
            },
            {
                "name": "close_port",
                "description": "Close an open serial port session.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": {"type": "string"}
                    },
                    "required": ["port"],
                    "additionalProperties": false
                }
            },
            {
                "name": "port_status",
                "description": "List currently open ports with their configuration and log path.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            },
            {
                "name": "send",
                "description": "Send data to a port. encoding=text sends UTF-8 bytes; encoding=hex sends decoded hex bytes.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": {"type": "string"},
                        "data": {"type": "string"},
                        "encoding": {"type": "string", "enum": ["text", "hex"], "default": "text"},
                        "append": {"type": "string", "enum": ["none", "cr", "lf", "crlf"], "default": "none"}
                    },
                    "required": ["port", "data"],
                    "additionalProperties": false
                }
            },
            {
                "name": "read",
                "description": "Read the tail of the live receive buffer (UTF-8 lossy).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": {"type": "string"},
                        "max_bytes": {"type": "number", "minimum": 0, "default": 65536}
                    },
                    "required": ["port"],
                    "additionalProperties": false
                }
            },
            {
                "name": "read_log",
                "description": "Read the full session log.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": {"type": "string"}
                    },
                    "required": ["port"],
                    "additionalProperties": false
                }
            },
            {
                "name": "read_log_diff",
                "description": "Read the log incrementally from a byte cursor.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": {"type": "string"},
                        "cursor": {"type": "number", "minimum": 0, "default": 0}
                    },
                    "required": ["port"],
                    "additionalProperties": false
                }
            }
        ]
    })
}

/// 工具分发：所有参数错误返回可读 `Err`，由上层映射为 `isError: true`。
pub fn dispatch(manager: &PortManager, tool: &str, args: Value) -> Result<Value, String> {
    match tool {
        "list_ports" => {
            let ports = manager.list_ports().map_err(|e| e.to_string())?;
            Ok(json!(ports))
        }
        "open_port" => {
            let port = required_str(&args, "port")?;
            let baud = number_arg(&args, "baud", 115200)?;
            let baud = u32::try_from(baud)
                .map_err(|_| "invalid argument baud: out of range".to_string())?;
            let data_bits = number_arg(&args, "data_bits", 8)?;
            if !(5u64..=8).contains(&data_bits) {
                return Err("invalid argument data_bits: expected 5..=8".to_string());
            }
            let stop_bits = number_arg(&args, "stop_bits", 1)?;
            if !matches!(stop_bits, 1 | 2) {
                return Err("invalid argument stop_bits: expected 1 or 2".to_string());
            }
            let parity = match optional_str_arg(&args, "parity", "none")?.as_str() {
                "none" => Parity::None,
                "odd" => Parity::Odd,
                "even" => Parity::Even,
                other => return Err(format!("invalid argument parity: {other}")),
            };
            let log_path = match args.get("log_path") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(PathBuf::from(s)),
                Some(_) => return Err("invalid argument log_path: expected a string".to_string()),
            };
            let cfg = PortConfig {
                name: port,
                baud_rate: baud,
                data_bits: data_bits as u8,
                parity,
                stop_bits: stop_bits as u8,
            };
            let info = manager.open_port(cfg, log_path).map_err(|e| e.to_string())?;
            Ok(port_info_json(&info))
        }
        "close_port" => {
            let port = required_str(&args, "port")?;
            manager.close_port(&port).map_err(|e| e.to_string())?;
            Ok(json!({"closed": port}))
        }
        "port_status" => {
            let infos: Vec<Value> = manager.list_open().iter().map(port_info_json).collect();
            Ok(Value::Array(infos))
        }
        "send" => {
            let port = required_str(&args, "port")?;
            let data = required_str(&args, "data")?;
            let encoding = optional_str_arg(&args, "encoding", "text")?;
            let mut bytes = match encoding.as_str() {
                "text" => data.into_bytes(),
                "hex" => decode_hex(&data)?,
                other => return Err(format!("invalid argument encoding: {other}")),
            };
            if bytes.is_empty() {
                return Err("empty data".to_string());
            }
            match optional_str_arg(&args, "append", "none")?.as_str() {
                "none" => {}
                "cr" => bytes.push(b'\r'),
                "lf" => bytes.push(b'\n'),
                "crlf" => bytes.extend_from_slice(b"\r\n"),
                other => return Err(format!("invalid argument append: {other}")),
            }
            manager.send(&port, &bytes).map_err(|e| e.to_string())?;
            Ok(json!({"sent_bytes": bytes.len()}))
        }
        "read" => {
            let port = required_str(&args, "port")?;
            let max_bytes = number_arg(&args, "max_bytes", 65536)?;
            let max_bytes = usize::try_from(max_bytes)
                .map_err(|_| "invalid argument max_bytes: out of range".to_string())?;
            let data = manager
                .read_recent(&port, max_bytes)
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "data": String::from_utf8_lossy(&data).into_owned(),
                "bytes": data.len()
            }))
        }
        "read_log" => {
            let port = required_str(&args, "port")?;
            let diff = manager.read_log(&port).map_err(|e| e.to_string())?;
            Ok(log_diff_json(&diff))
        }
        "read_log_diff" => {
            let port = required_str(&args, "port")?;
            let cursor = number_arg(&args, "cursor", 0)?;
            let diff = manager
                .read_log_diff(&port, cursor)
                .map_err(|e| e.to_string())?;
            Ok(log_diff_json(&diff))
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

fn parity_str(parity: &Parity) -> &'static str {
    match parity {
        Parity::None => "none",
        Parity::Odd => "odd",
        Parity::Even => "even",
    }
}

fn port_info_json(info: &PortInfo) -> Value {
    json!({
        "port": info.config.name,
        "baud": info.config.baud_rate,
        "data_bits": info.config.data_bits,
        "parity": parity_str(&info.config.parity),
        "stop_bits": info.config.stop_bits,
        "log_path": info.log_path.to_string_lossy().into_owned(),
        "is_open": info.is_open
    })
}

fn log_diff_json(diff: &LogDiff) -> Value {
    json!({
        "content": diff.content,
        "next_cursor": diff.next_cursor,
        "reset": diff.reset
    })
}

fn required_str(args: &Value, key: &str) -> Result<String, String> {
    match args.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(format!("invalid argument {key}: expected a string")),
        None => Err(format!("missing required argument: {key}")),
    }
}

fn optional_str_arg(args: &Value, key: &str, default: &str) -> Result<String, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default.to_string()),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(format!("invalid argument {key}: expected a string")),
    }
}

/// 读取非负整数参数；接受整数值的 JSON number，缺省时用 default。
fn number_arg(args: &Value, key: &str, default: u64) -> Result<u64, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .or_else(|| {
                v.as_f64()
                    .filter(|f| f.fract() == 0.0 && *f >= 0.0 && *f <= u64::MAX as f64)
                    .map(|f| f as u64)
            })
            .ok_or_else(|| format!("invalid argument {key}: expected a non-negative integer")),
    }
}

/// hex 字符串解码：忽略所有空白，按两个十六进制字符一组解析。
fn decode_hex(data: &str) -> Result<Vec<u8>, String> {
    let compact: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Err("empty data".to_string());
    }
    if compact.len() % 2 != 0 {
        return Err("invalid hex data: odd number of digits".to_string());
    }
    let digits = compact.as_bytes();
    let mut out = Vec::with_capacity(digits.len() / 2);
    for pair in digits.chunks_exact(2) {
        let hi = hex_digit(pair[0])?;
        let lo = hex_digit(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_digit(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(format!("invalid hex data: bad character '{}'", b as char)),
    }
}
