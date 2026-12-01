//! CatSystem2 富文本控制符解析与结构化中间表示 (`Vec<TextSpan>`)。
//!
//! 严格在 Rust 侧完成全部 CS2 控制符解析（GDScript 表现层零正则/零字符串状态机）：
//! - `\n`：换行
//! - `\@`：行内等待点击
//! - `\r`：清屏/清页（NVL 与普通模式统一表示）
//! - `\w<frames>;?`：行内定时停顿（转换为毫秒）
//! - `\c0x<RRGGBB>;` / `\c<preset>;` / 裸 `\c`：文字变色与恢复默认色
//! - `\f<delta>;?` / `\fss` / `\fs` / `\fn` / `\fl` / `\fll` / `\fr`：字号控制与复位
//! - `\pc` / `\pl` / `\pr`：对齐方式控制
//! - `[基底/注音]` 与 `\[基底/注音]`：Ruby 注音块（不含 `/` 的 `[...]` 按普通文本保留）
//! - `$strN` / `#strN`：字符串变量内联展开

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 文本对齐模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// 富文本 IR 片段（纯 Rust POD，直接驱动 Godot 表现层逐字/富文本渲染）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextSpan {
    /// 普通文本片段（携带当前生效样式）。
    Text {
        text: String,
        /// `Some(0xRRGGBB)` 表示自定义颜色，`None` 表示主题默认色。
        color_rgb: Option<u32>,
        /// 相对默认字号的增量（如 `-6`, `0`, `+8`）。
        font_size_delta: i32,
        /// 当前行对齐模式。
        align: TextAlign,
    },
    /// Ruby 注音片段（如 `[入巢/いりす]` → `base="入巢", ruby="いりす"`）。
    Ruby {
        base: String,
        ruby: String,
        color_rgb: Option<u32>,
        font_size_delta: i32,
    },
    /// 显式换行 (`\n`)。
    NewLine,
    /// 行内等待点击 (`\@`)。
    WaitClick,
    /// 行内定时停顿 (`\w<frames>;`，已换算为毫秒)。
    PauseMs(u32),
    /// 清页/清屏 (`\r`)。
    ClearPage,
}

/// 解析完成的富文本结构。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RichText {
    /// 结构化片段序列。
    pub spans: Vec<TextSpan>,
    /// 去除全部控制符后的纯文本（供履历、存档摘要、搜索与测试使用）。
    pub plain_text: String,
}

/// 展开字符串中的 `$strN` / `#strN` 占位引用（如 `com38d.cst` 中的 `$str60`、`pro_001.cst` 中的 `#str155`）。
pub fn expand_str_vars(input: &str, str_vars: &BTreeMap<usize, String>) -> String {
    if !input.contains("str") && !input.contains("STR") {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if (bytes[i] == b'$' || bytes[i] == b'#')
            && i + 4 <= bytes.len()
            && bytes[i + 1..i + 4].eq_ignore_ascii_case(b"str")
        {
            let num_start = i + 4;
            let mut num_end = num_start;
            while num_end < bytes.len() && bytes[num_end].is_ascii_digit() {
                num_end += 1;
            }
            if num_end > num_start {
                if let Ok(idx) = input[num_start..num_end].parse::<usize>() {
                    if let Some(val) = str_vars.get(&idx) {
                        out.push_str(val);
                    }
                    i = num_end;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// 解析 CatSystem2 已解码的 UTF-8 对白文本为 `RichText` IR。
pub fn parse_cs2_richtext(raw_utf8: &str, str_vars: &BTreeMap<usize, String>) -> RichText {
    let expanded = expand_str_vars(raw_utf8, str_vars);
    let chars: Vec<char> = expanded.chars().collect();
    let mut spans: Vec<TextSpan> = Vec::new();
    let mut plain = String::new();
    let mut cur_buf = String::new();

    let mut cur_color: Option<u32> = None;
    let mut cur_font_delta: i32 = 0;
    let mut cur_align = TextAlign::Left;

    let flush_text = |buf: &mut String,
                      spans: &mut Vec<TextSpan>,
                      plain: &mut String,
                      color_rgb: Option<u32>,
                      font_size_delta: i32,
                      align: TextAlign| {
        if !buf.is_empty() {
            plain.push_str(buf);
            spans.push(TextSpan::Text {
                text: std::mem::take(buf),
                color_rgb,
                font_size_delta,
                align,
            });
        }
    };

    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        // 优先尝试解析 `[基底/注音]` Ruby 标记（CatSystem2 原生写法）
        if ch == '[' {
            if let Some((base, ruby, next_i)) = try_parse_ruby(&chars, i) {
                flush_text(
                    &mut cur_buf,
                    &mut spans,
                    &mut plain,
                    cur_color,
                    cur_font_delta,
                    cur_align,
                );
                plain.push_str(&base);
                spans.push(TextSpan::Ruby {
                    base,
                    ruby,
                    color_rgb: cur_color,
                    font_size_delta: cur_font_delta,
                });
                i = next_i;
                continue;
            }
        }

        if ch != '\\' {
            cur_buf.push(ch);
            i += 1;
            continue;
        }

        if i + 1 >= chars.len() {
            cur_buf.push('\\');
            break;
        }

        let next = chars[i + 1];
        match next {
            '\\' => {
                cur_buf.push('\\');
                i += 2;
            }
            'n' => {
                flush_text(
                    &mut cur_buf,
                    &mut spans,
                    &mut plain,
                    cur_color,
                    cur_font_delta,
                    cur_align,
                );
                plain.push('\n');
                spans.push(TextSpan::NewLine);
                i += 2;
            }
            '@' => {
                flush_text(
                    &mut cur_buf,
                    &mut spans,
                    &mut plain,
                    cur_color,
                    cur_font_delta,
                    cur_align,
                );
                spans.push(TextSpan::WaitClick);
                i += 2;
            }
            'r' => {
                // 经三部曲实盘（G1 ama07_03 / G2 ama_006 / G3 aft_004）实证：
                // 对白中的 `\r` 为回车/空行排版控制符（如连写 `\n\r` 居中排版），而非清页；
                // 真正的 NVL 清页由字节码 `0x01 0x03` (`WaitKey` / PageClear) 触发。
                flush_text(
                    &mut cur_buf,
                    &mut spans,
                    &mut plain,
                    cur_color,
                    cur_font_delta,
                    cur_align,
                );
                plain.push('\n');
                spans.push(TextSpan::NewLine);
                i += 2;
            }
            '[' => {
                // `\[基底/注音]` 形式
                if let Some((base, ruby, next_i)) = try_parse_ruby(&chars, i + 1) {
                    flush_text(
                        &mut cur_buf,
                        &mut spans,
                        &mut plain,
                        cur_color,
                        cur_font_delta,
                        cur_align,
                    );
                    plain.push_str(&base);
                    spans.push(TextSpan::Ruby {
                        base,
                        ruby,
                        color_rgb: cur_color,
                        font_size_delta: cur_font_delta,
                    });
                    i = next_i;
                } else {
                    cur_buf.push('[');
                    i += 2;
                }
            }
            ']' => {
                cur_buf.push(']');
                i += 2;
            }
            'w' => {
                flush_text(
                    &mut cur_buf,
                    &mut spans,
                    &mut plain,
                    cur_color,
                    cur_font_delta,
                    cur_align,
                );
                i += 2;
                let num_start = i;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                let frames: u32 = chars[num_start..i]
                    .iter()
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0);
                if i < chars.len() && chars[i] == ';' {
                    i += 1;
                }
                // 60fps 帧数换算为毫秒（约 16.67ms/frame）
                let ms = (frames.saturating_mul(1000) + 30) / 60;
                spans.push(TextSpan::PauseMs(ms));
            }
            'c' => {
                flush_text(
                    &mut cur_buf,
                    &mut spans,
                    &mut plain,
                    cur_color,
                    cur_font_delta,
                    cur_align,
                );
                i += 2;
                if i + 1 < chars.len()
                    && chars[i] == '0'
                    && (chars[i + 1] == 'x' || chars[i + 1] == 'X')
                {
                    i += 2;
                    let hex_start = i;
                    while i < chars.len() && chars[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                    let hex_str: String = chars[hex_start..i].iter().collect();
                    if i < chars.len() && chars[i] == ';' {
                        i += 1;
                    }
                    if let Ok(rgb) = u32::from_str_radix(&hex_str, 16) {
                        cur_color = Some(rgb & 0x00FF_FFFF);
                    }
                } else {
                    let num_start = i;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i > num_start {
                        let preset: u32 = chars[num_start..i]
                            .iter()
                            .collect::<String>()
                            .parse()
                            .unwrap_or(0);
                        if i < chars.len() && chars[i] == ';' {
                            i += 1;
                        }
                        cur_color = match preset {
                            0 => None,
                            1 => Some(0xFF4040),
                            2 => Some(0x40A0FF),
                            3 => Some(0xFFE060),
                            _ => None,
                        };
                    } else {
                        // 裸 `\c` 恢复默认色
                        cur_color = None;
                    }
                }
            }
            'f' => {
                flush_text(
                    &mut cur_buf,
                    &mut spans,
                    &mut plain,
                    cur_color,
                    cur_font_delta,
                    cur_align,
                );
                i += 2;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-' || chars[i].is_ascii_digit()) {
                    let num_start = i;
                    if chars[i] == '+' || chars[i] == '-' {
                        i += 1;
                    }
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    let num_str: String = chars[num_start..i].iter().collect();
                    if i < chars.len() && chars[i] == ';' {
                        i += 1;
                    }
                    if let Ok(val) = num_str.parse::<i32>() {
                        if num_str.starts_with('+') || num_str.starts_with('-') {
                            cur_font_delta = val;
                        } else {
                            // 绝对字号，以 24pt 为默认基准换算差值
                            cur_font_delta = val - 24;
                        }
                    }
                } else if i < chars.len() {
                    // \fss / \fs / \fn / \fl / \fll / \fr / \fc...;
                    let rem: String = chars[i..].iter().take(3).collect();
                    if rem.starts_with("ss") {
                        cur_font_delta = -8;
                        i += 2;
                    } else if rem.starts_with("ll") {
                        cur_font_delta = 12;
                        i += 2;
                    } else if rem.starts_with('s') {
                        cur_font_delta = -4;
                        i += 1;
                    } else if rem.starts_with('l') {
                        cur_font_delta = 6;
                        i += 1;
                    } else if rem.starts_with('n') || rem.starts_with('r') {
                        cur_font_delta = 0;
                        i += 1;
                    } else if rem.starts_with('c') {
                        i += 1;
                        while i < chars.len() && chars[i] != ';' {
                            i += 1;
                        }
                        if i < chars.len() && chars[i] == ';' {
                            i += 1;
                        }
                    } else {
                        cur_font_delta = 0;
                    }
                } else {
                    cur_font_delta = 0;
                }
            }
            'p' => {
                flush_text(
                    &mut cur_buf,
                    &mut spans,
                    &mut plain,
                    cur_color,
                    cur_font_delta,
                    cur_align,
                );
                i += 2;
                if i < chars.len() && matches!(chars[i], 'c' | 'l' | 'r') {
                    cur_align = match chars[i] {
                        'c' => TextAlign::Center,
                        'r' => TextAlign::Right,
                        _ => TextAlign::Left,
                    };
                    i += 1;
                    while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '-' || chars[i] == ',') {
                        i += 1;
                    }
                    if i < chars.len() && chars[i] == ';' {
                        i += 1;
                    }
                }
            }
            'b' | 'm' => {
                // 其余表现提示符（如加粗/标记），安全跳过
                i += 2;
            }
            _ => {
                // 未知控制符原样保留非破坏性跳过
                i += 2;
            }
        }
    }

    flush_text(
        &mut cur_buf,
        &mut spans,
        &mut plain,
        cur_color,
        cur_font_delta,
        cur_align,
    );

    RichText {
        spans,
        plain_text: plain,
    }
}

/// 尝试从 `chars[start] == '['` 解析 `[base/ruby]`，返回 `(base, ruby, next_index)`。
/// 若方括号内不含 `/`（如 `[遇上事故了]`），返回 `None` 使其作为普通文本保留。
fn try_parse_ruby(chars: &[char], start: usize) -> Option<(String, String, usize)> {
    if chars.get(start) != Some(&'[') {
        return None;
    }
    let mut slash_pos = None;
    let mut end_pos = None;
    let mut i = start + 1;
    while i < chars.len() {
        match chars[i] {
            '[' => return None,
            '/' if slash_pos.is_none() => slash_pos = Some(i),
            ']' => {
                end_pos = Some(i);
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let slash = slash_pos?;
    let end = end_pos?;
    if slash == start + 1 || end == slash + 1 {
        return None;
    }
    let base: String = chars[start + 1..slash].iter().collect();
    let ruby: String = chars[slash + 1..end].iter().collect();
    Some((base, ruby, end + 1))
}
