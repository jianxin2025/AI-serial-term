//! 日志行格式与游标差异读。
//! 格式：`[YYYY-MM-DD HH:MM:SS.mmm] RX|TX 内容`，多条行以 '\n' 分隔，UTF-8。
//! 游标 = 日志文件字节偏移，永远落在行边界或 EOF。

use crate::Direction;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogDiff {
    pub content: String,
    pub next_cursor: u64,
    /// cursor 超出文件长度（文件被截断/轮转）时为 true，content 为从头全部内容
    pub reset: bool,
}

/// 将本地时间格式化为 `YYYY-MM-DD HH:MM:SS.mmm`。
pub fn format_timestamp(_t: chrono::DateTime<chrono::Local>) -> String {
    todo!("T01: chrono format \"%Y-%m-%d %H:%M:%S%.3f\"")
}

/// 将 chunk 格式化为若干带时间戳的行（末尾带 '\n'）。
/// 非文本字节转义为 `\xNN`；按 UTF-8 字符边界切行，不拆字符。
pub fn format_line(
    _dir: Direction,
    _ts: chrono::DateTime<chrono::Local>,
    _chunk: &[u8],
) -> String {
    todo!("T01")
}

pub struct LogStore {
    path: PathBuf,
}

impl LogStore {
    /// 创建/打开日志文件（追加模式），父目录不存在则创建。
    pub fn open(_path: impl AsRef<Path>) -> std::io::Result<Self> {
        todo!("T01")
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 追加一段带时间戳的日志（RX 或 TX）。写完后 flush。
    pub fn append(&mut self, _dir: Direction, _chunk: &[u8]) -> std::io::Result<()> {
        todo!("T01")
    }

    /// 读 `[cursor, EOF)`。cursor > 文件长度时 reset=true 返回全文；cursor 不在行边界时对齐到下一个行边界。
    pub fn read_diff(&self, _cursor: u64) -> std::io::Result<LogDiff> {
        todo!("T02")
    }
}
