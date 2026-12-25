//! PortManager: 串口会话管理器（多串口并发）。
//! 并发契约（spec §2）：每串口一个读 task + 写互斥锁 + 1 MiB 环形缓冲 + 日志文件。
//! 读 task 收到 chunk 顺序执行：写日志、写环形缓冲、broadcast 通知 GUI。
//! MCP 的任何操作不得暂停/清空读 task。
//!
//! 实现说明：读任务用 std::thread + 阻塞 read（读超时 100ms），
//! 通过 serialport 的 `try_clone` 与写句柄分离，读写互不阻塞；
//! 关闭时置 stop 标志，读线程最多阻塞一个超时周期即可 join 返回。

use crate::log::LogStore;
use crate::{CoreError, Direction, LogDiff, Parity, PortConfig, PortInfo};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// 实时环形缓冲容量：1 MiB。
const RING_CAPACITY: usize = 1024 * 1024;
/// 读超时：close_port 置 stop 后，读线程最多再阻塞这么久即可退出。
const READ_TIMEOUT_MS: u64 = 100;
/// 单次读取缓冲区大小。
const READ_BUF_SIZE: usize = 8192;

pub struct PortManager {
    ports: Mutex<HashMap<String, PortSession>>,
}

/// 读线程与外部 API 共享的每端口状态。
struct SharedState {
    /// 串口写句柄（send 使用）；读线程持有 `try_clone` 的副本。
    write: Mutex<Box<dyn serialport::SerialPort>>,
    /// 日志句柄；RX/TX 追加都在该锁内完成，避免行交错。
    log: Mutex<LogStore>,
    /// 实时环形缓冲，仅保留最近 RING_CAPACITY 字节。
    ring: Mutex<VecDeque<u8>>,
    /// 请求读线程退出（close_port 置位）。
    stop: AtomicBool,
    /// 读线程是否存活；设备拔出导致读线程退出后置 false（spec §7 断开可见）。
    alive: AtomicBool,
}

struct PortSession {
    config: PortConfig,
    log_path: PathBuf,
    shared: Arc<SharedState>,
    handle: JoinHandle<()>,
}

/// 取锁；持锁线程 panic 导致中毒时取回内部值，避免一处 panic 让整个管理器不可用。
fn lock_or_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl PortManager {
    pub fn new() -> Self {
        Self {
            ports: Mutex::new(HashMap::new()),
        }
    }

    /// 系统可用串口枚举（Windows: COMx，Linux: /dev/tty*）。
    pub fn list_ports(&self) -> Result<Vec<String>, CoreError> {
        let ports =
            serialport::available_ports().map_err(|e| CoreError::Serial(e.to_string()))?;
        Ok(ports.into_iter().map(|p| p.port_name).collect())
    }

    /// 打开串口并启动读 task。log_path 为 None 时用 `logs/<name>/<YYYYMMDD-HHMMSS>.log`。
    pub fn open_port(
        &self,
        cfg: PortConfig,
        log_path: Option<PathBuf>,
    ) -> Result<PortInfo, CoreError> {
        validate_config(&cfg)?;

        // 持锁完成“查重 + 打开 + 登记”，避免并发 open 同一端口。
        let mut ports = lock_or_recover(&self.ports);
        if ports.contains_key(&cfg.name) {
            return Err(CoreError::AlreadyOpen(cfg.name));
        }

        let log_path = log_path.unwrap_or_else(|| default_log_path(&cfg.name));
        // LogStore::open 会创建父目录；io::Error 经 #[from] 转为 CoreError::Io。
        let store = LogStore::open(&log_path)?;

        let port = serialport::new(cfg.name.as_str(), cfg.baud_rate)
            .data_bits(to_serial_data_bits(cfg.data_bits))
            .parity(to_serial_parity(&cfg.parity))
            .stop_bits(to_serial_stop_bits(cfg.stop_bits))
            .timeout(Duration::from_millis(READ_TIMEOUT_MS))
            .open()
            .map_err(|e| CoreError::Serial(e.to_string()))?;

        // 读线程用独立句柄，避免与 send 争抢同一把写锁而拖慢发送。
        let read_port = port
            .try_clone()
            .map_err(|e| CoreError::Serial(e.to_string()))?;

        let shared = Arc::new(SharedState {
            write: Mutex::new(port),
            log: Mutex::new(store),
            ring: Mutex::new(VecDeque::new()),
            stop: AtomicBool::new(false),
            alive: AtomicBool::new(true),
        });

        let reader_shared = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name(format!("ast-read-{}", cfg.name))
            .spawn(move || reader_loop(reader_shared, read_port))?;

        let info = PortInfo {
            config: cfg.clone(),
            log_path: log_path.clone(),
            is_open: true,
        };
        ports.insert(
            cfg.name.clone(),
            PortSession {
                config: cfg,
                log_path,
                shared,
                handle,
            },
        );
        Ok(info)
    }

    pub fn close_port(&self, name: &str) -> Result<(), CoreError> {
        // 先从表中摘除（释放 map 锁），再置停止标志并 join，避免持锁阻塞其他端口。
        let session = {
            let mut ports = lock_or_recover(&self.ports);
            ports
                .remove(name)
                .ok_or_else(|| CoreError::NotOpen(name.to_string()))?
        };
        session.shared.stop.store(true, Ordering::Relaxed);
        let _ = session.handle.join();
        Ok(())
    }

    pub fn list_open(&self) -> Vec<PortInfo> {
        let ports = lock_or_recover(&self.ports);
        ports
            .values()
            .map(|s| PortInfo {
                config: s.config.clone(),
                log_path: s.log_path.clone(),
                is_open: s.shared.alive.load(Ordering::Relaxed),
            })
            .collect()
    }

    /// 写方向互斥；同时把 TX 以 Direction::Tx 写入日志。
    pub fn send(&self, name: &str, data: &[u8]) -> Result<(), CoreError> {
        let shared = self.shared_of(name)?;
        {
            // 写锁范围尽量小：只包住 write_all + flush，不包日志 IO。
            let mut port = lock_or_recover(&shared.write);
            port.write_all(data)?;
            port.flush()?;
        }
        // TX 与 RX 共用同一把日志锁，保证日志行不交错。
        lock_or_recover(&shared.log).append(Direction::Tx, data)?;
        Ok(())
    }

    /// 读实时环形缓冲尾部（最多 max_bytes）。
    pub fn read_recent(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, CoreError> {
        let shared = self.shared_of(name)?;
        let ring = lock_or_recover(&shared.ring);
        let skip = ring.len().saturating_sub(max_bytes);
        Ok(ring.iter().skip(skip).copied().collect())
    }

    /// 全文日志：等价 read_log_diff(name, 0) 但 reset 恒为 false。
    pub fn read_log(&self, name: &str) -> Result<LogDiff, CoreError> {
        let shared = self.shared_of(name)?;
        let mut diff = lock_or_recover(&shared.log).read_diff(0)?;
        diff.reset = false;
        Ok(diff)
    }

    pub fn read_log_diff(&self, name: &str, cursor: u64) -> Result<LogDiff, CoreError> {
        let shared = self.shared_of(name)?;
        let diff = lock_or_recover(&shared.log).read_diff(cursor)?;
        Ok(diff)
    }

    /// 取端口的共享状态句柄；不在表中返回 NotOpen。
    fn shared_of(&self, name: &str) -> Result<Arc<SharedState>, CoreError> {
        let ports = lock_or_recover(&self.ports);
        ports
            .get(name)
            .map(|s| Arc::clone(&s.shared))
            .ok_or_else(|| CoreError::NotOpen(name.to_string()))
    }
}

impl Default for PortManager {
    fn default() -> Self {
        Self::new()
    }
}

/// 读线程主体：阻塞读 → 写日志 → 写环形缓冲。收到数据严格按此顺序。
fn reader_loop(shared: Arc<SharedState>, mut port: Box<dyn serialport::SerialPort>) {
    let mut buf = [0u8; READ_BUF_SIZE];
    let flush_after = crate::log::pending_flush_after();
    // 每轮 read 前检查 stop；超时为 100ms，close 后最多阻塞一个周期。
    while !shared.stop.load(Ordering::Relaxed) {
        match port.read(&mut buf) {
            Ok(0) => {}
            Ok(n) => {
                let data = &buf[..n];
                // ① 追加日志（按内容换行切行）；写日志失败不致命，继续读，避免一处 IO 抖动令会话停摆。
                {
                    let mut log = lock_or_recover(&shared.log);
                    let _ = log.append(Direction::Rx, data);
                }
                // ② 写环形缓冲，超出容量丢弃最旧字节。
                {
                    let mut ring = lock_or_recover(&shared.ring);
                    let overflow = (ring.len() + data.len()).saturating_sub(RING_CAPACITY);
                    for _ in 0..overflow {
                        ring.pop_front();
                    }
                    ring.extend(data.iter().copied());
                }
                continue;
            }
            // 读超时是正常现象（无数据）：刷出挂起超时的半行（如无换行的 shell 提示符）。
            Err(ref e) if e.kind() == std::io::ErrorKind::TimedOut => {
                let mut log = lock_or_recover(&shared.log);
                let _ = log.flush_stale(flush_after);
                continue;
            }
            // 设备拔出/其他 IO 错误：退出读线程。
            Err(_) => break,
        }
    }
    // 退出前无条件刷出挂起行，避免尾部数据丢失。
    let mut log = lock_or_recover(&shared.log);
    let _ = log.flush_all();
    drop(log);
    shared.alive.store(false, Ordering::Relaxed);
}

/// 默认日志路径 `logs/<name>/<YYYYMMDD-HHMMSS>.log`。
/// Linux 下串口名是绝对路径（/dev/ttyUSB0），直接 join 会覆盖 `logs` 前缀，
/// 故先清洗为不含路径分隔符的安全文件名。
fn default_log_path(name: &str) -> PathBuf {
    let mut safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Windows 保留设备名（COM1-9/LPT1-9/CON/PRN/AUX/NUL）不能作为目录组件，
    // 否则 CreateFile 报"目录名称无效"（os error 267）。加前缀避开。
    let upper = safe.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit()
            && upper.as_bytes()[3] != b'0');
    if reserved {
        safe = format!("port_{safe}");
    }
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    default_log_root().join(safe).join(format!("{ts}.log"))
}

/// 默认日志根目录：exe 所在目录（双击运行时 cwd 不可靠），失败回退当前目录。
fn default_log_root() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("logs");
        }
    }
    PathBuf::from("logs")
}

fn to_serial_data_bits(bits: u8) -> serialport::DataBits {
    match bits {
        5 => serialport::DataBits::Five,
        6 => serialport::DataBits::Six,
        7 => serialport::DataBits::Seven,
        _ => serialport::DataBits::Eight,
    }
}

fn to_serial_parity(parity: &Parity) -> serialport::Parity {
    match parity {
        Parity::None => serialport::Parity::None,
        Parity::Odd => serialport::Parity::Odd,
        Parity::Even => serialport::Parity::Even,
    }
}

fn to_serial_stop_bits(bits: u8) -> serialport::StopBits {
    match bits {
        1 => serialport::StopBits::One,
        _ => serialport::StopBits::Two,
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
    if cfg.baud_rate == 0 {
        return Err(CoreError::InvalidArgument("baud_rate".into()));
    }
    Ok(())
}
