//! T01/T02 验收测试：时间戳格式、日志行转义、游标差异读。
//! 运行：cargo test -p ast-core

use ast_core::{format_line, Direction, LogStore};
use chrono::{Local, TimeZone};

fn ts() -> chrono::DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 22, 9, 5, 7).unwrap()
        + chrono::Duration::milliseconds(42)
}

#[test]
fn t01_format_line_has_timestamp_and_dir() {
    let line = format_line(Direction::Rx, ts(), b"hello\r\n");
    assert!(line.starts_with("[2026-12-22 09:05:07.042] RX "), "got: {line:?}");
    assert!(line.ends_with('\n'));
}

#[test]
fn t01_non_text_bytes_escaped() {
    let line = format_line(Direction::Tx, ts(), &[0x41, 0x00, 0xff, 0x0a]);
    assert!(line.contains("A\\x00\\xff"), "got: {line:?}");
}

#[test]
fn t01_utf8_not_split() {
    // 多字节字符被分两次 chunk 也不产生乱码或 panic
    let a = format_line(Direction::Rx, ts(), &[0xe4, 0xbd]);
    let b = format_line(Direction::Tx, ts(), &[0xa0]);
    assert!(a.contains("\\x") && b.contains("\\x"), "incomplete utf8 escaped: {a:?} {b:?}");
}

#[test]
fn t02_read_diff_incremental_and_cursors() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Rx, b"one").unwrap();
    let d1 = store.read_diff(0).unwrap();
    assert!(!d1.reset);
    assert!(d1.content.contains("one"));
    assert_eq!(d1.next_cursor as usize, std::fs::metadata(store.path()).unwrap().len() as usize);

    store.append(Direction::Rx, b"two").unwrap();
    let d2 = store.read_diff(d1.next_cursor).unwrap();
    assert!(!d2.reset);
    assert!(!d2.content.contains("one"));
    assert!(d2.content.contains("two"));
    assert!(d2.next_cursor > d1.next_cursor);

    // 无新数据返回空
    let d3 = store.read_diff(d2.next_cursor).unwrap();
    assert_eq!(d3.content, "");
    assert_eq!(d3.next_cursor, d2.next_cursor);
}

#[test]
fn t02_two_readers_independent() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Rx, b"a").unwrap();
    let r1 = store.read_diff(0).unwrap();
    store.append(Direction::Rx, b"b").unwrap();
    let r2 = store.read_diff(0).unwrap();
    assert!(r2.content.contains("a") && r2.content.contains("b"));
    assert!(r2.next_cursor > r1.next_cursor);
}

#[test]
fn t02_cursor_beyond_eof_resets() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Rx, b"xyz").unwrap();
    let d = store.read_diff(1_000_000).unwrap();
    assert!(d.reset);
    assert!(d.content.contains("xyz"));
}

#[test]
fn t02_cursor_mid_line_aligns_to_next_line() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Rx, b"first").unwrap();
    store.append(Direction::Rx, b"second").unwrap();
    // 游标落在第一行中间：跳过残缺行
    let d = store.read_diff(5).unwrap();
    assert!(!d.reset);
    assert!(!d.content.contains("first"), "must not emit partial line: {:?}", d.content);
    assert!(d.content.contains("second"));
}

#[test]
fn t02_add_tx_and_rx_prefixes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Tx, b"cmd\r\n").unwrap();
    store.append(Direction::Rx, b"ok\r\n").unwrap();
    let d = store.read_diff(0).unwrap();
    assert!(d.content.contains("] TX "));
    assert!(d.content.contains("] RX "));
}
