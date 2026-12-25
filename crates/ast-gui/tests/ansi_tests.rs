//! ANSI SGR 解析的单元测试（无硬件依赖）。
//! 运行：cargo test -p ast-gui

use ast_gui::ansi::{render_to_spans, Color32};

/// `1;34`（bold + 基础蓝）经 bold 提亮后应得到的颜色。
fn bold_blue() -> Color32 {
    Color32::from_rgb(64, 64, 255)
}

#[test]
fn renders_bold_blue_text() {
    let spans = render_to_spans("\x1b[1;34mcfg\x1b[m");
    assert_eq!(spans.len(), 1, "got: {spans:?}");
    assert_eq!(spans[0].text, "cfg");
    assert_eq!(spans[0].fg, Some(bold_blue()));
    assert_eq!(spans[0].bg, None, "default background must stay None");
}

#[test]
fn renders_fg_only_with_reset() {
    let spans = render_to_spans("plain\x1b[32mgreen\x1b[0mafter");
    assert_eq!(spans.len(), 3, "got: {spans:?}");
    assert_eq!(spans[0].text, "plain");
    assert_eq!(spans[0].fg, None);
    assert_eq!(spans[1].text, "green");
    assert_eq!(spans[1].fg, Some(Color32::from_rgb(0, 205, 0)));
    assert_eq!(spans[2].text, "after");
    assert_eq!(spans[2].fg, None);
}

#[test]
fn incomplete_sequence_stays_plain_until_next_chunk() {
    // 第一个 chunk 只到一半：整段按普通文本保留，不能吞掉。
    let first = render_to_spans("ab\x1b[1;");
    assert_eq!(first.len(), 1, "got: {first:?}");
    assert_eq!(first[0].text, "ab\x1b[1;");
    assert_eq!(first[0].fg, None);

    // 第二个 chunk 补齐后（GUI 的 view 是累积字符串），从头解析即可上色。
    let full = render_to_spans("ab\x1b[1;34mcd");
    assert_eq!(full.len(), 2, "got: {full:?}");
    assert_eq!(full[0].text, "ab");
    assert_eq!(full[0].fg, None);
    assert_eq!(full[1].text, "cd");
    assert_eq!(full[1].fg, Some(bold_blue()));
}

#[test]
fn parses_log_escaped_ansi() {
    // GUI 的 view 来自日志文件，ESC 已被 ast-core 转义成字面量 \x1b。
    let spans = render_to_spans("\\x1b[1;34mcfg\\x1b[m");
    assert_eq!(spans.len(), 1, "got: {spans:?}");
    assert_eq!(spans[0].text, "cfg");
    assert_eq!(spans[0].fg, Some(bold_blue()));
}

#[test]
fn escaped_ansi_split_inside_marker_is_preserved() {
    // 转义形式 \x1b 自身被 chunk 截断时同样按普通文本保留。
    let first = render_to_spans("a\\x1");
    assert_eq!(first.len(), 1, "got: {first:?}");
    assert_eq!(first[0].text, "a\\x1");

    let full = render_to_spans("a\\x1b[1;34mb");
    assert_eq!(full.len(), 2, "got: {full:?}");
    assert_eq!(full[0].text, "a");
    assert_eq!(full[1].text, "b");
    assert_eq!(full[1].fg, Some(bold_blue()));
}

#[test]
fn strips_non_sgr_csi_sequences() {
    let spans = render_to_spans("\x1b[2Jhi\x1b[?25l");
    assert_eq!(spans.len(), 1, "got: {spans:?}");
    assert_eq!(spans[0].text, "hi");
}

#[test]
fn parses_background_color() {
    let spans = render_to_spans("\x1b[41mred\x1b[0m");
    assert_eq!(spans.len(), 1, "got: {spans:?}");
    assert_eq!(spans[0].text, "red");
    assert_eq!(spans[0].bg, Some(Color32::from_rgb(205, 0, 0)));

    let spans = render_to_spans("\x1b[104mhi");
    assert_eq!(spans[0].bg, Some(Color32::from_rgb(92, 92, 255)));
}

#[test]
fn extended_color_params_are_skipped_not_misread_as_bold() {
    // 38;5;1 是 256 色模式（索引 1），其中的 1 不能当成 bold。
    let spans = render_to_spans("\x1b[38;5;1mx");
    assert_eq!(spans[0].fg, None);
}
