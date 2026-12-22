//! PortManager: 串口会话管理器（多串口并发）。
//! 并发契约（spec §2）：每串口一个读 task + 写互斥锁 + 1 MiB 环形缓冲 + 日志文件。
//! 读 task 收到 chunk 顺序执行：写日志、写环形缓冲、broadcast 通知 GUI。
//! MCP 的任何操作不得暂停/清空读 task。

use crate::{CoreError, Parity, PortConfig, PortInfo};
use std::path::PathBuf;

pub struct PortManager;

impl PortManager {
    pub fn new() -> Self {
        Self
    }

    /// 系统可用串口枚举（Windows: COMx，Linux: /dev/tty*）。
    pub fn list_ports(&self) -> Result<Vec<String>, CoreError> {
        todo!("T03")
    }

    /// 打开串口并启动读 task。log_path 为 None 时用 `logs/<name>/<YYYYMMDD-HHMMSS>.log`。
    pub fn open_port(
        &self,
        _cfg: PortConfig,
        _log_path: Option<PathBuf>,
    ) -> Result<PortInfo, CoreError> {
        todo!("T03")
    }

    pub fn close_port(&self, _name: &str) -> Result<(), CoreError> {
        todo!("T03")
    }

    pub fn list_open(&self) -> Vec<PortInfo> {
        todo!("T03")
    }

    /// 写方向互斥；同时把 TX 以 Direction::Tx 写入日志。
    pub fn send(&self, _name: &str, _data: &[u8]) -> Result<(), CoreError> {
        todo!("T04")
    }

    /// 读实时环形缓冲尾部（最多 max_bytes）。
    pub fn read_recent(&self, _name: &str, _max_bytes: usize) -> Result<Vec<u8>, CoreError> {
        todo!("T04")
    }

    /// 全文日志：等价 read_log_diff(name, 0) 但 reset 恒为 false。
    pub fn read_log(&self, _name: &str) -> Result<crate::LogDiff, CoreError> {
        todo!("T04")
    }

    pub fn read_log_diff(
        &self,
        _name: &str,
        _cursor: u64,
    ) -> Result<crate::LogDiff, CoreError> {
        todo!("T04")
    }
}

impl Default for PortManager {
    fn default() -> Self {
        Self::new()
    }
}

/// 供测试/校验使用：校验 PortConfig 字段范围。
pub fn validate_config(cfg: &PortConfig) -> Result<(), CoreError> {
    if !(5..=8).contains(&cfg.data_bits) {
        return Err(CoreError::InvalidArgument("data_bits".into()));
    }
    if !matches!(cfg.stop_bits, 1 | 2) {
        return Err(CoreError::InvalidArgument("stop_bits".into()));
    }
    let _ = (cfg.parity == Parity::None, cfg.baud_rate);
    todo!("T03: baud_rate > 0 校验")
}
