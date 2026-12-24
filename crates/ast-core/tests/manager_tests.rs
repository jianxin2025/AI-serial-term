//! T03/T04 验收测试：配置校验、未打开端口的错误路径、list_open 初值。
//! 不依赖真实串口硬件（不建 pty、不打开设备）。

use ast_core::{CoreError, Parity, PortConfig, PortManager};

fn valid_cfg() -> PortConfig {
    PortConfig::new("COM_TEST", 115200)
}

#[test]
fn t03_validate_config_ok() {
    assert!(ast_core::manager::validate_config(&valid_cfg()).is_ok());
}

#[test]
fn t03_validate_config_accepts_boundaries() {
    let mut cfg = valid_cfg();
    cfg.data_bits = 5;
    cfg.stop_bits = 2;
    cfg.parity = Parity::Odd;
    assert!(ast_core::manager::validate_config(&cfg).is_ok());

    cfg.data_bits = 8;
    cfg.stop_bits = 1;
    assert!(ast_core::manager::validate_config(&cfg).is_ok());
}

#[test]
fn t03_validate_config_bad_data_bits() {
    let mut cfg = valid_cfg();
    cfg.data_bits = 4;
    match ast_core::manager::validate_config(&cfg) {
        Err(CoreError::InvalidArgument(field)) => assert_eq!(field, "data_bits"),
        other => panic!("expected InvalidArgument(data_bits), got {other:?}"),
    }
}

#[test]
fn t03_validate_config_bad_stop_bits() {
    let mut cfg = valid_cfg();
    cfg.stop_bits = 3;
    match ast_core::manager::validate_config(&cfg) {
        Err(CoreError::InvalidArgument(field)) => assert_eq!(field, "stop_bits"),
        other => panic!("expected InvalidArgument(stop_bits), got {other:?}"),
    }
}

#[test]
fn t03_validate_config_zero_baud() {
    let mut cfg = valid_cfg();
    cfg.baud_rate = 0;
    match ast_core::manager::validate_config(&cfg) {
        Err(CoreError::InvalidArgument(field)) => assert_eq!(field, "baud_rate"),
        other => panic!("expected InvalidArgument(baud_rate), got {other:?}"),
    }
}

#[test]
fn t03_open_port_rejects_invalid_config_first() {
    // 配置非法时应在打开设备前就报错（不触达真实硬件）。
    let mgr = PortManager::new();
    let mut cfg = valid_cfg();
    cfg.data_bits = 9;
    match mgr.open_port(cfg, None) {
        Err(CoreError::InvalidArgument(field)) => assert_eq!(field, "data_bits"),
        other => panic!("expected InvalidArgument(data_bits), got {other:?}"),
    }
}

#[test]
fn t03_list_open_empty_initially() {
    let mgr = PortManager::new();
    assert!(mgr.list_open().is_empty());
}

#[test]
fn t04_operations_on_unknown_port_are_not_open() {
    let mgr = PortManager::new();
    assert!(matches!(
        mgr.send("nope", b"x"),
        Err(CoreError::NotOpen(_))
    ));
    assert!(matches!(
        mgr.read_recent("nope", 16),
        Err(CoreError::NotOpen(_))
    ));
    assert!(matches!(mgr.read_log("nope"), Err(CoreError::NotOpen(_))));
    assert!(matches!(
        mgr.read_log_diff("nope", 0),
        Err(CoreError::NotOpen(_))
    ));
}

#[test]
fn t03_close_unknown_port_is_not_open() {
    let mgr = PortManager::new();
    assert!(matches!(
        mgr.close_port("nope"),
        Err(CoreError::NotOpen(_))
    ));
}
