//! 日志行切分与游标差异读。
//! 格式：`[YYYY-MM-DD HH:MM:SS.mmm] RX|TX 内容`，按串口流中的真实换行（\r\n 或 \n）切行；
//! 未凑满一行（尚无换行）的片段缓存在 LineSplitter 中等待后续数据合并，
//! 超过 PENDING_FLUSH_AFTER 未再追加则超时刷出（保证无换行的 shell 提示符可见）。
//! 游标 = 日志文件字节偏移，永远落在行边界或 EOF。

use crate::Direction;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogDiff {
    pub content: String,
    pub next_cursor: u64,
    /// cursor 超出文件长度（文件被截断/轮转）时为 true，content 为从头全部内容
    pub reset: bool,
}

/// 无结束换行的挂起行，超时刷出的间隔。
/// 300ms：兼顾 shell 提示符（无换行）的显示延迟与跨 chunk 半行合并；
/// 读线程每 100ms 轮询一次 flush_stale，实际延迟 ≤ ~400ms。
pub fn pending_flush_after() -> Duration {
    Duration::from_millis(300)
}

/// 挂起缓冲上限：超过则强制断行，防止无换行数据流撑爆内存。
const MAX_PENDING: usize = 64 * 1024;

/// 将本地时间格式化为 `YYYY-MM-DD HH:MM:SS.mmm`。
pub fn format_timestamp(t: chrono::DateTime<chrono::Local>) -> String {
    t.format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

fn dir_str(dir: Direction) -> &'static str {
    match dir {
        Direction::Rx => "RX",
        Direction::Tx => "TX",
    }
}

/// 单个字节转义为 `\xNN`（小写十六进制）。
fn escape_byte(out: &mut String, b: u8) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push('\\');
    out.push('x');
    out.push(HEX[(b >> 4) as usize] as char);
    out.push(HEX[(b & 0x0f) as usize] as char);
}

/// 渲染一行内容：控制字符（tab 除外）按字节转义，保证一条日志占一个物理行。
fn render_content(out: &mut String, content: &str) {
    for c in content.chars() {
        if c.is_control() && c != '\t' {
            let mut buf = [0u8; 4];
            for &b in c.encode_utf8(&mut buf).as_bytes() {
                escape_byte(out, b);
            }
        } else {
            out.push(c);
        }
    }
}

/// 单方向（RX 或 TX）的行切分器。
/// 串口每次 read 返回的 chunk 边界是任意的：可能一 chunk 含多行，也可能一行跨多 chunk，
/// 因此必须先缓冲、按内容换行切分，而不是每个 chunk 直接记一行。
pub struct LineSplitter {
    dir: Direction,
    /// 跨 chunk 截断的不完整 UTF-8 序列尾部，等下一 chunk 合并解码。
    undecoded: Vec<u8>,
    /// 已解码、尚未遇到 '\n' 的行文本（内部保留原始 \r 供行尾剥离，渲染时转义）。
    pending: String,
    /// pending 首字节的到达时刻（超时刷出用）。
    since: Option<Instant>,
}

impl LineSplitter {
    pub fn new(dir: Direction) -> Self {
        Self {
            dir,
            undecoded: Vec::new(),
            pending: String::new(),
            since: None,
        }
    }

    /// 送入一段原始字节，返回本次凑满的完整日志行（可能为空或多行）。
    pub fn push(&mut self, now: chrono::DateTime<chrono::Local>, chunk: &[u8]) -> String {
        if !chunk.is_empty() && self.since.is_none() {
            self.since = Some(Instant::now());
        }
        self.feed(chunk);
        self.emit(now)
    }

    /// 无条件刷出挂起的半行（关闭会话时）。
    pub fn flush(&mut self, now: chrono::DateTime<chrono::Local>) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let body = std::mem::take(&mut self.pending);
        self.since = None;
        self.render_line(now, &body)
    }

    /// 挂起超过 min_age 才刷出（读线程空闲轮询用）。
    pub fn flush_stale(&mut self, now: chrono::DateTime<chrono::Local>, min_age: Duration) -> String {
        match self.since {
            Some(t) if t.elapsed() >= min_age => self.flush(now),
            _ => String::new(),
        }
    }

    fn render_line(&self, now: chrono::DateTime<chrono::Local>, body: &str) -> String {
        let mut out = format!("[{}] {} ", format_timestamp(now), dir_str(self.dir));
        render_content(&mut out, body);
        out.push('\n');
        out
    }

    /// 解码并追加到 pending；残缺 UTF-8 尾部留在 undecoded 等下一 chunk。
    fn feed(&mut self, chunk: &[u8]) {
        let mut buf = std::mem::take(&mut self.undecoded);
        buf.extend_from_slice(chunk);
        let mut rest: &[u8] = &buf;
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    self.pending.push_str(s);
                    break;
                }
                Err(e) => {
                    let valid = e.valid_up_to();
                    let prefix = std::str::from_utf8(&rest[..valid]).expect("validated prefix");
                    self.pending.push_str(prefix);
                    rest = &rest[valid..];
                    match e.error_len() {
                        Some(n) => {
                            // 非法字节序列：逐字节转义，可继续向后解码。
                            for &b in &rest[..n] {
                                escape_byte(&mut self.pending, b);
                            }
                            rest = &rest[n..];
                        }
                        None => {
                            // 尾部残缺的多字节序列：暂存等下一 chunk。
                            self.undecoded.extend_from_slice(rest);
                            break;
                        }
                    }
                }
            }
        }
        // 长期无换行的数据流：强制断行兜底，保证内存有界。
        if self.pending.len() >= MAX_PENDING {
            self.pending.push('\n');
        }
    }

    /// 切出所有完整行。行尾的 \r\n / \n 剥掉不转义；其余控制字符渲染时转义。
    fn emit(&mut self, now: chrono::DateTime<chrono::Local>) -> String {
        let mut out = String::new();
        while let Some(pos) = self.pending.find('\n') {
            let raw: String = self.pending.drain(..=pos).collect();
            let body = raw.trim_end_matches(['\n', '\r']);
            out.push_str(&self.render_line(now, body));
        }
        if self.pending.is_empty() {
            self.since = None;
        }
        out
    }
}

pub struct LogStore {
    path: PathBuf,
    rx: LineSplitter,
    tx: LineSplitter,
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
        Ok(Self {
            path,
            rx: LineSplitter::new(Direction::Rx),
            tx: LineSplitter::new(Direction::Tx),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 追加一段原始字节：按内容换行切行写入。写完后 flush。
    pub fn append(&mut self, dir: Direction, chunk: &[u8]) -> std::io::Result<()> {
        let now = chrono::Local::now();
        let out = match dir {
            Direction::Rx => self.rx.push(now, chunk),
            // TX 是离散写操作，每次 send 独立成记录：无结束换行也当场刷出。
            Direction::Tx => {
                let mut text = self.tx.push(now, chunk);
                text.push_str(&self.tx.flush(now));
                text
            }
        };
        write_append(&self.path, out.as_bytes())
    }

    /// 空闲轮询调用：刷出超时未完成的挂起行。
    pub fn flush_stale(&mut self, min_age: Duration) -> std::io::Result<()> {
        let now = chrono::Local::now();
        let rx = self.rx.flush_stale(now, min_age);
        let tx = self.tx.flush_stale(now, min_age);
        write_append(&self.path, rx.as_bytes())?;
        write_append(&self.path, tx.as_bytes())
    }

    /// 关闭会话：刷出所有挂起行。
    pub fn flush_all(&mut self) -> std::io::Result<()> {
        let now = chrono::Local::now();
        let rx = self.rx.flush(now);
        let tx = self.tx.flush(now);
        write_append(&self.path, rx.as_bytes())?;
        write_append(&self.path, tx.as_bytes())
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

fn write_append(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if bytes.is_empty() {
        return Ok(());
    }
    let mut file = fs::OpenOptions::new().append(true).open(path)?;
    file.write_all(bytes)?;
    file.flush()
}
