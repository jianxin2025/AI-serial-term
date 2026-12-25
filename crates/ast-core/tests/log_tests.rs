//! T01/T02 验收测试：行切分（按内容换行）、时间戳格式、转义、游标差异读。
//! 运行：cargo test -p ast-core

use ast_core::{Direction, LogStore, LineSplitter};
use chrono::{Local, TimeZone};

fn ts() -> chrono::DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 25, 9, 5, 7).unwrap()
        + chrono::Duration::milliseconds(42)
}

#[test]
fn t01_complete_line_has_timestamp_and_dir() {
    let mut sp = LineSplitter::new(Direction::Rx);
    let out = sp.push(ts(), b"hello\r\n");
    assert_eq!(out, format!("[2026-12-25 09:05:07.042] RX hello\n"), "got: {out:?}");
}

#[test]
fn t01_line_split_across_chunks_not_broken() {
    // 串口 chunk 边界任意：一行被拆成两个 chunk 不得拆成两行
    let mut sp = LineSplitter::new(Direction::Rx);
    let a = sp.push(ts(), b"foo");
    assert_eq!(a, "", "incomplete line must be buffered: {a:?}");
    let b = sp.push(ts(), b"bar\n");
    assert_eq!(b, format!("[2026-12-25 09:05:07.042] RX foobar\n"), "got: {b:?}");
}

#[test]
fn t01_multiple_lines_in_one_chunk() {
    let mut sp = LineSplitter::new(Direction::Rx);
    let out = sp.push(ts(), b"l1\r\nl2\r\n");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "got: {out:?}");
    assert!(lines[0].ends_with(" RX l1"));
    assert!(lines[1].ends_with(" RX l2"));
}

#[test]
fn t01_non_text_bytes_escaped() {
    let mut sp = LineSplitter::new(Direction::Rx);
    let out = sp.push(ts(), &[0x41, 0x00, 0xff, 0x0a]);
    assert_eq!(out, format!("[2026-12-25 09:05:07.042] RX A\\x00\\xff\n"), "got: {out:?}");
}

#[test]
fn t01_utf8_split_across_chunks_merged() {
    // 多字节字符被拆在两个 chunk：合并解码，不得转义乱码或拆行
    let mut sp = LineSplitter::new(Direction::Tx);
    let a = sp.push(ts(), &[0xe4, 0xbd]);
    assert_eq!(a, "");
    let b = sp.push(ts(), &[0xa0, b'\n']);
    assert!(b.contains('你'), "utf8 char must survive chunk split: {b:?}");
    assert!(!b.contains("\\x"), "merged char must not be escaped: {b:?}");
}

#[test]
fn t01_flush_emits_pending_line() {
    // 无换行的半行（如 shell 提示符）：flush 刷出，保证可见
    let mut sp = LineSplitter::new(Direction::Rx);
    let a = sp.push(ts(), b"login: ");
    assert_eq!(a, "");
    let f = sp.flush(ts());
    assert_eq!(f, format!("[2026-12-25 09:05:07.042] RX login: \n"), "got: {f:?}");
    // 再 flush 不重复输出
    assert_eq!(sp.flush(ts()), "");
}

#[test]
fn t01_flush_stale_respects_age() {
    let mut sp = LineSplitter::new(Direction::Rx);
    sp.push(ts(), b"partial");
    assert_eq!(sp.flush_stale(ts(), std::time::Duration::from_secs(60)), "");
    assert!(!sp.flush_stale(ts(), std::time::Duration::ZERO).is_empty());
}

#[test]
fn t02_add_tx_and_rx_independent_lines() {
    // TX 离散写入：无换行也当场成行；RX 与 TX 切分互不干扰
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Tx, b"cmd\r\n").unwrap();
    store.append(Direction::Tx, b"noeol").unwrap();
    store.append(Direction::Rx, b"par").unwrap();
    store.flush_all().unwrap();
    let d = store.read_diff(0).unwrap();
    let lines: Vec<&str> = d.content.lines().collect();
    assert_eq!(lines.len(), 3, "got: {:?}", d.content);
    assert!(lines[0].contains("] TX cmd"));
    assert!(lines[1].contains("] TX noeol"), "TX must flush without EOL: {:?}", lines[1]);
    assert!(lines[2].contains("] RX par"), "flush_all must emit RX pending: {:?}", lines[2]);
}

#[test]
fn t02_rx_lines_follow_content_newlines() {
    // 核心回归：一 chunk 多行 + 一行跨 chunk 混合
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Rx, b"aa\r\nbb\r\nc").unwrap();
    // 第一次 append 后：aa/bb 两行落盘，尾部的 c 挂起等待
    let d1 = store.read_diff(0).unwrap();
    let lines: Vec<&str> = d1.content.lines().collect();
    assert_eq!(lines.len(), 2, "pending c must not be flushed: {:?}", d1.content);
    assert!(lines[0].contains(" RX aa"));
    assert!(lines[1].contains(" RX bb"));

    // 第二次 append 补齐挂起行：c + c = cc 合并成一行，增量读可见
    store.append(Direction::Rx, b"c\r\n").unwrap();
    let d2 = store.read_diff(d1.next_cursor).unwrap();
    assert_eq!(d2.content.lines().count(), 1, "pending c merged with new c: {:?}", d2.content);
    assert!(d2.content.contains(" RX cc"), "got: {:?}", d2.content);
}

#[test]
fn t02_read_diff_incremental_and_cursors() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Rx, b"one\n").unwrap();
    let d1 = store.read_diff(0).unwrap();
    assert!(!d1.reset);
    assert!(d1.content.contains("one"));
    assert_eq!(d1.next_cursor as usize, std::fs::metadata(store.path()).unwrap().len() as usize);

    store.append(Direction::Rx, b"two\n").unwrap();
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
    store.append(Direction::Rx, b"a\n").unwrap();
    let r1 = store.read_diff(0).unwrap();
    store.append(Direction::Rx, b"b\n").unwrap();
    let r2 = store.read_diff(0).unwrap();
    assert!(r2.content.contains("a") && r2.content.contains("b"));
    assert!(r2.next_cursor > r1.next_cursor);
}

#[test]
fn t02_cursor_beyond_eof_resets() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Rx, b"xyz\n").unwrap();
    let d = store.read_diff(1_000_000).unwrap();
    assert!(d.reset);
    assert!(d.content.contains("xyz"));
}

#[test]
fn t02_cursor_mid_line_aligns_to_next_line() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = LogStore::open(dir.path().join("p.log")).unwrap();
    store.append(Direction::Rx, b"first\n").unwrap();
    store.append(Direction::Rx, b"second\n").unwrap();
    // 游标落在第一行中间：跳过残缺行
    let d = store.read_diff(5).unwrap();
    assert!(!d.reset);
    assert!(!d.content.contains("first"), "must not emit partial line: {:?}", d.content);
    assert!(d.content.contains("second"));
}
