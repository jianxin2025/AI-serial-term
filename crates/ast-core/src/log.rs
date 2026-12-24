//! 日志行格式与游标差异读。
//! 格式：`[YYYY-MM-DD HH:MM:SS.mmm] RX|TX 内容`，多条行以 '\n' 分隔，UTF-8。
//! 游标 = 日志文件字节偏移，永远落在行边界或 EOF。

use crate::Direction;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogDiff {
    pub content: String,
    pub next_cursor: u64,
    /// cursor 超出文件长度（文件被截断/轮转）时为 true，content 为从头全部内容
    pub reset: bool,
}

/// 将本地时间格式化为 `YYYY-MM-DD HH:MM:SS.mmm`。
pub fn format_timestamp(t: chrono::DateTime<chrono::Local>) -> String {
    t.format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

/// 单个字节转义为 `\xNN`（小写十六进制）。
fn escape_byte(out: &mut String, b: u8) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push('\\');
    out.push('x');
    out.push(HEX[(b >> 4) as usize] as char);
    out.push(HEX[(b & 0x0f) as usize] as char);
}

/// 追加一个合法 UTF-8 字符；控制字符（tab 除外）按字节转义，保证行内不出现裸换行。
fn push_char(out: &mut String, c: char) {
    if c.is_control() && c != '\t' {
        let mut buf = [0u8; 4];
        for &b in c.encode_utf8(&mut buf).as_bytes() {
            escape_byte(out, b);
        }
    } else {
        out.push(c);
    }
}

/// 将 chunk 格式化为若干带时间戳的行（末尾带 '\n'）。
/// 非文本字节转义为 `\xNN`；按 UTF-8 字符边界切行，不拆字符。
pub fn format_line(
    dir: Direction,
    ts: chrono::DateTime<chrono::Local>,
    chunk: &[u8],
) -> String {
    let dir_str = match dir {
        Direction::Rx => "RX",
        Direction::Tx => "TX",
    };
    let mut out = format!("[{}] {} ", format_timestamp(ts), dir_str);
    // 按 UTF-8 边界解码：合法字符原样保留（控制字符转义），
    // 残缺序列（含跨 chunk 被截断的多字节字符）逐字节转义为 \xNN。
    let mut rest = chunk;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                for c in s.chars() {
                    push_char(&mut out, c);
                }
                break;
            }
            Err(e) => {
                let valid = e.valid_up_to();
                let s = std::str::from_utf8(&rest[..valid]).expect("validated utf8 prefix");
                for c in s.chars() {
                    push_char(&mut out, c);
                }
                rest = &rest[valid..];
                match e.error_len() {
                    Some(n) => {
                        for &b in &rest[..n] {
                            escape_byte(&mut out, b);
                        }
                        rest = &rest[n..];
                    }
                    None => {
                        // 尾部残缺的多字节序列：逐字节转义。
                        for &b in rest {
                            escape_byte(&mut out, b);
                        }
                        break;
                    }
                }
            }
        }
    }
    out.push('\n');
    out
}

pub struct LogStore {
    path: PathBuf,
}

impl LogStore {
    /// 创建/打开日志文件（追加模式），父目录不存在则创建。
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        // append(true) 隐含写权限，顺带验证文件可创建/可写。
        fs::OpenOptions::new().append(true).create(true).open(&path)?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 追加一段带时间戳的日志（RX 或 TX）。写完后 flush。
    pub fn append(&mut self, dir: Direction, chunk: &[u8]) -> std::io::Result<()> {
        let line = format_line(dir, chrono::Local::now(), chunk);
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        file.flush()
    }

    /// 读 `[cursor, EOF)`。cursor > 文件长度时 reset=true 返回全文；cursor 不在行边界时对齐到下一个行边界。
    pub fn read_diff(&self, cursor: u64) -> std::io::Result<LogDiff> {
        let len = fs::metadata(&self.path)?.len();
        if cursor > len {
            // 文件被截断/轮转：从头返回全文。
            let bytes = fs::read(&self.path)?;
            return Ok(LogDiff {
                content: String::from_utf8_lossy(&bytes).into_owned(),
                next_cursor: len,
                reset: true,
            });
        }
        if cursor == len {
            return Ok(LogDiff {
                content: String::new(),
                next_cursor: len,
                reset: false,
            });
        }

        let bytes = fs::read(&self.path)?;
        let mut start = cursor as usize;
        if start > 0 && bytes[start - 1] != b'\n' {
            // 游标落在行中间：跳到下一个换行之后，丢弃残缺行。
            match bytes[start..].iter().position(|&b| b == b'\n') {
                Some(pos) => start += pos + 1,
                None => {
                    // 残缺行尚未写完，保持游标不动，避免漏读。
                    return Ok(LogDiff {
                        content: String::new(),
                        next_cursor: cursor,
                        reset: false,
                    });
                }
            }
        }

        Ok(LogDiff {
            content: String::from_utf8_lossy(&bytes[start..]).into_owned(),
            next_cursor: len,
            reset: false,
        })
    }
}
