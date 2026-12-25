//! ast-core: 串口会话管理、日志写入、游标差异读。
//! 契约由 spec 冻结（docs/superpowers/specs/2026-12-22-ai-serial-term-design.md §2），
//! 实现按 docs/tickets/ 逐模块填充。签名不可改。

use std::path::PathBuf;

pub mod log;
pub mod manager;

pub use log::{pending_flush_after, LineSplitter, LogDiff, LogStore};
pub use manager::PortManager;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Parity {
    None,
    Odd,
    Even,
}

impl Default for Parity {
    fn default() -> Self {
        Parity::None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PortConfig {
    pub name: String,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: Parity,
    pub stop_bits: u8,
}

impl PortConfig {
    pub fn new(name: impl Into<String>, baud_rate: u32) -> Self {
        Self {
            name: name.into(),
            baud_rate,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Rx,
    Tx,
}

#[derive(Debug, Clone)]
pub struct PortInfo {
    pub config: PortConfig,
    pub log_path: PathBuf,
    pub is_open: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("port already open: {0}")]
    AlreadyOpen(String),
    #[error("port not open: {0}")]
    NotOpen(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serial error: {0}")]
    Serial(String),
}
