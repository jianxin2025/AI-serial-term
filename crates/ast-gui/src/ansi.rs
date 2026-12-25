//! 把带 ANSI SGR 颜色序列的终端文本转换成带样式的 span，供 egui 渲染。
//!
//! 两种来源都要支持：
//! - 原始 ESC 字节（0x1b）后跟 `[1;34m` 这类 CSI 序列；
//! - 日志文件里的转义形式（反斜杠 + `x1b` + `[1;34m`）：`ast-core` 的
//!   `render_content` 会把控制字符写成 `\xNN`，GUI 的 `view` 正是从日志文件读出来的。
//!
//! 纯函数、无状态：日志视图每次重绘都从头解析整个字符串。读到末尾仍不完整的序列
//! （等待下一个 chunk 补齐）按普通文本原样输出，下一次重绘时自然会被识别成颜色，
//! 因此不需要保存解析器状态。

pub use eframe::egui::Color32;

const ESC: u8 = 0x1b;
/// 日志转义形式：`\x1b`（反斜杠、x、1、b 四个字符）。
const ESCAPED_ESC: &str = "\\x1b";

/// 一段同色文本。`None` 表示使用界面默认颜色/透明背景。
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub fg: Option<Color32>,
    pub bg: Option<Color32>,
}

/// 解析字符串，按颜色切成若干 span。无法完整解析的尾部序列按普通文本保留。
pub fn render_to_spans(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    if text.is_empty() {
        return spans;
    }

    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut fg: Option<Color32> = None;
    let mut bg: Option<Color32> = None;
    let mut bold = false;
    let mut lit_start = 0usize;
    let mut i = 0usize;

    while i < len {
        let esc_len = if bytes[i] == ESC {
            1
        } else if bytes[i] == b'\\' && text[i..].starts_with(ESCAPED_ESC) {
            ESCAPED_ESC.len()
        } else {
            i += next_char_len(text, i);
            continue;
        };

        let mut j = i + esc_len;
        if j < len && bytes[j] == b'[' {
            // CSI: 参数字节 0x30-0x3f，中间字节 0x20-0x2f，最终字节 0x40-0x7e。
            let mut k = j + 1;
            while k < len && (0x20..=0x3f).contains(&bytes[k]) {
                k += 1;
            }
            if k >= len {
                // 序列被 chunk 截断：保留为普通文本，等下一 chunk 补齐后再解析。
                break;
            }
            if (0x40..=0x7e).contains(&bytes[k]) {
                push_span(&mut spans, &text[lit_start..i], fg, bg, bold);
                if bytes[k] == b'm' {
                    apply_sgr(&text[j + 1..k], &mut fg, &mut bg, &mut bold);
                }
                i = k + 1;
                lit_start = i;
                continue;
            }
            // 既不是参数/中间字节也不是最终字节：不是合法 CSI，丢掉 ESC 标记本身。
            i += esc_len;
            continue;
        } else if j < len && bytes[j] == b']' {
            // OSC（如设置窗口标题 `ESC ] 0;title BEL`）：整段丢弃。
            // 终止符 BEL / ST 在日志里同样被转义成 \x07 / \x1b\\。
            let mut k = j + 1;
            let mut end = None;
            while k < len {
                if bytes[k] == 0x07 {
                    end = Some(k + 1);
                    break;
                }
                if text[k..].starts_with("\\x07") {
                    end = Some(k + 4);
                    break;
                }
                if bytes[k] == ESC && k + 1 < len && bytes[k + 1] == b'\\' {
                    end = Some(k + 2);
                    break;
                }
                if text[k..].starts_with("\\x1b\\") {
                    end = Some(k + 5);
                    break;
                }
                k += next_char_len(text, k);
            }
            match end {
                Some(e) => {
                    push_span(&mut spans, &text[lit_start..i], fg, bg, bold);
                    i = e;
                    lit_start = e;
                }
                None => break,
            }
            continue;
        }

        // 非 CSI/OSC 的 ESC 序列：不处理，原样显示。
        i += esc_len;
    }

    push_span(&mut spans, &text[lit_start..], fg, bg, bold);
    spans
}

/// 生成 egui 可直接绘制的 `LayoutJob`，每个 span 使用等宽字体。
pub fn render_to_layout_job(text: &str, font_size: f32) -> eframe::egui::text::LayoutJob {
    let mut job = eframe::egui::text::LayoutJob::default();
    for span in render_to_spans(text) {
        let format = eframe::egui::text::TextFormat {
            font_id: eframe::egui::FontId::monospace(font_size),
            color: span.fg.unwrap_or_else(default_fg),
            background: span.bg.unwrap_or(Color32::TRANSPARENT),
            ..Default::default()
        };
        job.append(&span.text, 0.0, format);
    }
    job
}

fn default_fg() -> Color32 {
    Color32::from_rgb(220, 220, 220)
}

fn next_char_len(text: &str, i: usize) -> usize {
    text[i..].chars().next().map_or(1, char::len_utf8)
}

fn push_span(
    out: &mut Vec<Span>,
    text: &str,
    fg: Option<Color32>,
    bg: Option<Color32>,
    bold: bool,
) {
    if text.is_empty() {
        return;
    }
    let fg = if bold { fg.map(brighten) } else { fg };
    if let Some(last) = out.last_mut() {
        if last.fg == fg && last.bg == bg {
            last.text.push_str(text);
            return;
        }
    }
    out.push(Span {
        text: text.to_string(),
        fg,
        bg,
    });
}

/// 解析 SGR 参数串（`ESC [ ... m` 中间的部分）。
fn apply_sgr(params: &str, fg: &mut Option<Color32>, bg: &mut Option<Color32>, bold: &mut bool) {
    if params.is_empty() {
        // `ESC [ m` 等价于 reset。
        *fg = None;
        *bg = None;
        *bold = false;
        return;
    }

    let mut parts = params.split(';');
    while let Some(part) = parts.next() {
        let code: u32 = if part.is_empty() {
            0
        } else {
            match part.parse() {
                Ok(code) => code,
                Err(_) => continue,
            }
        };
        match code {
            0 => {
                *fg = None;
                *bg = None;
                *bold = false;
            }
            1 => *bold = true,
            22 => *bold = false,
            30..=37 => *fg = Some(basic_color((code - 30) as u8)),
            39 => *fg = None,
            40..=47 => *bg = Some(basic_color((code - 40) as u8)),
            49 => *bg = None,
            90..=97 => *fg = Some(bright_color((code - 90) as u8)),
            100..=107 => *bg = Some(bright_color((code - 100) as u8)),
            // 扩展色（256 色 / truecolor）不支持，但要跳过其参数，
            // 否则 `38;5;1` 里的 1 会被误当成 bold。
            38 | 48 => match parts.next().and_then(|s| s.parse::<u32>().ok()) {
                Some(5) => {
                    let _ = parts.next();
                }
                Some(2) => {
                    let _ = parts.next();
                    let _ = parts.next();
                    let _ = parts.next();
                }
                _ => {}
            },
            _ => {}
        }
    }
}

fn brighten(color: Color32) -> Color32 {
    Color32::from_rgb(
        color.r().saturating_add(64),
        color.g().saturating_add(64),
        color.b().saturating_add(64),
    )
}

/// xterm 的 8 个基础色。
fn basic_color(index: u8) -> Color32 {
    match index {
        0 => Color32::from_rgb(0, 0, 0),
        1 => Color32::from_rgb(205, 0, 0),
        2 => Color32::from_rgb(0, 205, 0),
        3 => Color32::from_rgb(205, 205, 0),
        4 => Color32::from_rgb(0, 0, 238),
        5 => Color32::from_rgb(205, 0, 205),
        6 => Color32::from_rgb(0, 205, 205),
        _ => Color32::from_rgb(229, 229, 229),
    }
}

/// xterm 的 8 个高亮色（SGR 90-97 / 100-107）。
fn bright_color(index: u8) -> Color32 {
    match index {
        0 => Color32::from_rgb(127, 127, 127),
        1 => Color32::from_rgb(255, 0, 0),
        2 => Color32::from_rgb(0, 255, 0),
        3 => Color32::from_rgb(255, 255, 0),
        4 => Color32::from_rgb(92, 92, 255),
        5 => Color32::from_rgb(255, 0, 255),
        6 => Color32::from_rgb(0, 255, 255),
        _ => Color32::from_rgb(255, 255, 255),
    }
}
