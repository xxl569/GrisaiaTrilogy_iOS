//! CatScene (`.cst`) 剧本解析器。
//!
//! 关键契约：
//! 1. 兼容宽松流式 zlib 解压（自动容忍第三部 `pro_005.cst` / `pro_008.cst` 末尾截断字节，只要解压产出达到 `uncomp_size` 即视为有效）；
//! 2. 所有条目字节先按所属 VFS 层的 `EncodingPolicy` 解码为 UTF-8，再进入词法分析（彻底消灭 Shift-JIS 双字节低位 `0x5C` 误转义坑）；
//! 3. 可选挂载 `TextFixOverlay`，在 UTF-8 解码（含可选 UIF 映射）之后执行按 `entry_index` + `orig_crc16` 校验的覆写。

use flate2::{Decompress, FlushDecompress, Status};

use crate::encoding::{decode_cp932, decode_with_policy, EncodingPolicy, UifTable};
use crate::error::{Cs2Error, Result};
use crate::profile_g3::translate_g3_chapter_title;
use crate::text_fix::{ControlCodeCheckMode, TextFixOverlay};

/// `.cst` 单条记录类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CstEntryKind {
    /// `0x02`：换页停顿（Page Break）。
    PageBreak,
    /// `0x03`：等待点击/换行。
    WaitKey,
    /// `0x20`：对白正文。
    Dialogue,
    /// `0x21`：说话人姓名。
    Speaker,
    /// `0x30`：脚本指令行（如 `bg`、`fg`、`cg`、`bgm`、`se`、`pcm`、`fselect`、`next` 等）。
    Command,
    /// `0xF0`：源文件名调试标签。
    DebugFile,
    /// `0xF1`：源代码行号调试标签。
    DebugLine,
    /// 其他未归类类型 `(kind_hi, kind_lo)`。
    Other(u8, u8),
}

impl CstEntryKind {
    /// 从 CatScene 2 字节前缀构造类型枚举。
    pub fn from_bytes(hi: u8, lo: u8) -> Self {
        if hi == 0x01 {
            match lo {
                0x02 => Self::PageBreak,
                0x03 => Self::WaitKey,
                0x20 => Self::Dialogue,
                0x21 => Self::Speaker,
                0x30 => Self::Command,
                0xF0 => Self::DebugFile,
                0xF1 => Self::DebugLine,
                _ => Self::Other(hi, lo),
            }
        } else {
            Self::Other(hi, lo)
        }
    }

    /// 返回低字节类型码。
    pub fn raw_lo(&self) -> u8 {
        match *self {
            Self::PageBreak => 0x02,
            Self::WaitKey => 0x03,
            Self::Dialogue => 0x20,
            Self::Speaker => 0x21,
            Self::Command => 0x30,
            Self::DebugFile => 0xF0,
            Self::DebugLine => 0xF1,
            Self::Other(_, lo) => lo,
        }
    }
}

/// `.cst` 输入块索引项（对应 CatSystem2 的输入停顿分组）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CstInputBlock {
    /// 本块包含的条目数。
    pub entry_count: u32,
    /// 本块起始条目索引。
    pub start_entry: u32,
}

/// `.cst` 解码后的单条 UTF-8 剧本条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CstEntry {
    /// 原始条目索引（同时作为 `patch/text_fix.json` 的锚定键）。
    pub index: usize,
    /// 类型高字节（通常为 `0x01`）。
    pub kind_hi: u8,
    /// 类型低字节（`0x20`/`0x21`/`0x30`/`0x02` 等）。
    pub kind_lo: u8,
    /// 结构化条目类型。
    pub kind: CstEntryKind,
    /// 已按所属层 `EncodingPolicy` 解码（并按需经 `text_fix.json` 覆写）后的 UTF-8 文本。
    pub text: String,
    /// 是否被 `text_fix.json` 覆写过。
    pub patched_by_text_fix: bool,
}

/// 解析完成的 `CatScene` 剧本对象。
#[derive(Debug, Clone)]
pub struct CatScene {
    /// 脚本名（用于追踪与 `text_fix.json` 匹配）。
    pub script_name: String,
    /// 输入块表。
    pub inputs: Vec<CstInputBlock>,
    /// 全量 UTF-8 条目列表。
    pub entries: Vec<CstEntry>,
    /// 解压过程是否触发了宽松截断尾容错（例如第三部 `pro_005.cst`/`pro_008.cst`）。
    pub zlib_truncated_tail: bool,
    /// 本脚本命中的 `text_fix.json` 覆写条数。
    pub text_fix_applied_count: usize,
}

/// 宽松流式 zlib 解压函数。
///
/// 当输入流在结尾处缺失部分校验字节（如第三部 `pro_005.cst` / `pro_008.cst`）时，
/// 只要已经流式解出不少于 `expected_uncomp_size` 的有效明文，即视为解压成功并标记 `truncated = true`。
pub fn inflate_lenient_zlib(compressed: &[u8], expected_uncomp_size: usize) -> Result<(Vec<u8>, bool)> {
    let mut decomp = Decompress::new(true);
    let mut out = Vec::with_capacity(expected_uncomp_size.max(256));
    let mut chunk = [0u8; 8192];
    let mut in_pos = 0usize;
    let mut truncated_tail = false;

    loop {
        let before_in = decomp.total_in() as usize;
        let before_out = decomp.total_out() as usize;
        let input_slice = &compressed[in_pos..];

        let flush = if in_pos >= compressed.len() {
            FlushDecompress::Finish
        } else {
            FlushDecompress::None
        };

        match decomp.decompress(input_slice, &mut chunk, flush) {
            Ok(Status::Ok) => {
                let consumed = (decomp.total_in() as usize) - before_in;
                let produced = (decomp.total_out() as usize) - before_out;
                in_pos += consumed;
                out.extend_from_slice(&chunk[..produced]);
                if consumed == 0 && produced == 0 {
                    if out.len() >= expected_uncomp_size && expected_uncomp_size > 0 {
                        truncated_tail = true;
                        break;
                    }
                    // 再尝试一次 Sync/Finish 刷出残留缓冲
                    if flush == FlushDecompress::Finish {
                        if out.len() >= expected_uncomp_size {
                            truncated_tail = true;
                            break;
                        }
                        return Err(Cs2Error::Zlib(format!(
                            "流式解压提前终止: 已产出 {} / 期望 {} 字节",
                            out.len(),
                            expected_uncomp_size
                        )));
                    }
                }
            }
            Ok(Status::StreamEnd) => {
                let produced = (decomp.total_out() as usize) - before_out;
                out.extend_from_slice(&chunk[..produced]);
                break;
            }
            Ok(Status::BufError) => {
                let consumed = (decomp.total_in() as usize) - before_in;
                let produced = (decomp.total_out() as usize) - before_out;
                in_pos += consumed;
                out.extend_from_slice(&chunk[..produced]);
                if out.len() >= expected_uncomp_size && expected_uncomp_size > 0 {
                    truncated_tail = true;
                    break;
                }
                if consumed == 0 && produced == 0 {
                    return Err(Cs2Error::Zlib(format!(
                        "流式解压 BufError: 已产出 {} / 期望 {} 字节",
                        out.len(),
                        expected_uncomp_size
                    )));
                }
            }
            Err(e) => {
                let produced = (decomp.total_out() as usize) - before_out;
                if produced > 0 && produced <= chunk.len() {
                    out.extend_from_slice(&chunk[..produced]);
                }
                // 若在末尾校验和阶段报错但有效载荷已完整产出，容忍截断尾
                if out.len() >= expected_uncomp_size && expected_uncomp_size > 0 {
                    truncated_tail = true;
                    break;
                }
                return Err(Cs2Error::Zlib(format!(
                    "zlib 解压失败 ({e}): 已产出 {} / 期望 {} 字节",
                    out.len(),
                    expected_uncomp_size
                )));
            }
        }
    }

    if expected_uncomp_size > 0 && out.len() > expected_uncomp_size {
        out.truncate(expected_uncomp_size);
    }
    Ok((out, truncated_tail))
}

impl CatScene {
    /// 解析 `.cst` 字节流。
    ///
    /// - `policy` 与 `uif` 严格来自命中该脚本的 VFS 层；
    /// - `text_fix` 在 UTF-8 解码之后应用，绝不经过 UIF 映射表。
    pub fn parse(
        script_name: impl Into<String>,
        raw_bytes: &[u8],
        policy: EncodingPolicy,
        uif: Option<&UifTable>,
        text_fix: Option<&TextFixOverlay>,
        check_mode: ControlCodeCheckMode,
    ) -> Result<Self> {
        let script_name = script_name.into();
        if raw_bytes.len() < 16 {
            return Err(Cs2Error::Truncated(format!("{script_name}: CST 头部不足 16 字节")));
        }
        if &raw_bytes[0..8] != b"CatScene" {
            return Err(Cs2Error::InvalidMagic {
                expected: "CatScene".into(),
                actual: format!("{:?}", &raw_bytes[0..8]),
            });
        }
        let comp_size = read_u32(raw_bytes, 8)? as usize;
        let uncomp_size = read_u32(raw_bytes, 12)? as usize;

        let (body, zlib_truncated_tail) = if comp_size == 0 {
            let end = 16usize
                .checked_add(uncomp_size)
                .ok_or_else(|| Cs2Error::Truncated(format!("{script_name}: 明文长度溢出")))?;
            if end > raw_bytes.len() {
                return Err(Cs2Error::Truncated(format!("{script_name}: 明文正文截断")));
            }
            (raw_bytes[16..end].to_vec(), false)
        } else {
            let avail_end = (16 + comp_size).min(raw_bytes.len());
            let mut slice = &raw_bytes[16..avail_end];
            if slice.is_empty() {
                slice = &raw_bytes[16..];
            }
            inflate_lenient_zlib(slice, uncomp_size)?
        };

        if body.len() < 16 {
            return Err(Cs2Error::Truncated(format!("{script_name}: 解压正文不足 16 字节")));
        }
        let _data_size = read_u32(&body, 0)? as usize;
        let input_count = read_u32(&body, 4)? as usize;
        let entry_table_off = read_u32(&body, 8)? as usize;
        let string_table_off = read_u32(&body, 12)? as usize;

        let inputs_start = 16usize;
        let inputs_end = inputs_start
            .checked_add(input_count.saturating_mul(8))
            .ok_or_else(|| Cs2Error::Truncated(format!("{script_name}: 输入块表溢出")))?;
        if inputs_end > body.len() {
            return Err(Cs2Error::Truncated(format!("{script_name}: 输入块表越界")));
        }
        let mut inputs = Vec::with_capacity(input_count);
        for i in 0..input_count {
            let off = inputs_start + i * 8;
            inputs.push(CstInputBlock {
                entry_count: read_u32(&body, off)?,
                start_entry: read_u32(&body, off + 4)?,
            });
        }

        let et_abs = 16usize
            .checked_add(entry_table_off)
            .ok_or_else(|| Cs2Error::Truncated(format!("{script_name}: entry_table 偏移溢出")))?;
        let st_abs = 16usize
            .checked_add(string_table_off)
            .ok_or_else(|| Cs2Error::Truncated(format!("{script_name}: string_table 偏移溢出")))?;
        if et_abs > st_abs || st_abs > body.len() {
            return Err(Cs2Error::Truncated(format!(
                "{script_name}: 偏移表非法 (et={et_abs}, st={st_abs}, body={})",
                body.len()
            )));
        }

        let entry_count = (st_abs - et_abs) / 4;
        let mut entries = Vec::with_capacity(entry_count);
        let mut text_fix_applied_count = 0usize;

        for idx in 0..entry_count {
            let rel_off = read_u32(&body, et_abs + idx * 4)? as usize;
            let pos = st_abs.checked_add(rel_off).ok_or_else(|| {
                Cs2Error::Truncated(format!("{script_name}: 条目 {idx} 字符串偏移溢出"))
            })?;
            if pos + 2 > body.len() {
                return Err(Cs2Error::Truncated(format!(
                    "{script_name}: 条目 {idx} 越界 (pos={pos}, body={})",
                    body.len()
                )));
            }
            let kind_hi = body[pos];
            let kind_lo = body[pos + 1];
            let kind = CstEntryKind::from_bytes(kind_hi, kind_lo);
            let payload_start = pos + 2;
            let nul_rel = body[payload_start..]
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(body.len() - payload_start);
            let payload_bytes = &body[payload_start..payload_start + nul_rel];

            let mut text = if policy == EncodingPolicy::Gb18030WishHouseV1
                && kind == CstEntryKind::Command
            {
                decode_g3_wishhouse_command_bytes(payload_bytes)
                    .unwrap_or_else(|| decode_with_policy(payload_bytes, policy, uif))
            } else {
                decode_with_policy(payload_bytes, policy, uif)
            };
            let mut patched = false;

            if let Some(overlay) = text_fix {
                if let Some(replacement) =
                    overlay.resolve_entry_with_kind(&script_name, idx, Some(kind_lo), &text, check_mode)?
                {
                    text = replacement.to_string();
                    patched = true;
                    text_fix_applied_count += 1;
                }
            }

            entries.push(CstEntry {
                index: idx,
                kind_hi,
                kind_lo,
                kind,
                text,
                patched_by_text_fix: patched,
            });
        }

        Ok(Self {
            script_name,
            inputs,
            entries,
            zlib_truncated_tail,
            text_fix_applied_count,
        })
    }
}

/// 对已转 UTF-8 的 CatScene `0x30` 指令行执行词法切分。
///
/// 因为入口已是合法 UTF-8，彻底避免了 Shift-JIS/GBK 双字节低位为 `0x5C`（如「ソ」「表」「能」）时误判反斜杠转义的历史坑。
pub fn tokenize_cs2_command(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                in_quotes = false;
            } else {
                current.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else if ch == '/' && chars.peek() == Some(&'/') {
            break;
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// 第三部心愿屋 V1 未汉化章名指令（105 处 `str 155 <CP932>` + 6 处直写 `scene <CP932>`）专用解码器：
/// 先从原始字节按 CP932 还原日文章名，再查 73 条内置中文译表转简体中文；非章名指令返回 `None` 走常规 GB18030。
fn decode_g3_wishhouse_command_bytes(raw: &[u8]) -> Option<String> {
    let trimmed = trim_ascii_start(raw);
    // 匹配 `str 155 <title>`
    if trimmed.len() >= 8
        && trimmed[..3].eq_ignore_ascii_case(b"str")
        && trimmed[3].is_ascii_whitespace()
    {
        let after_str = trim_ascii_start(&trimmed[3..]);
        if after_str.len() >= 4
            && &after_str[..3] == b"155"
            && after_str[3].is_ascii_whitespace()
        {
            let title_bytes = trim_ascii_start(&after_str[3..]);
            if !title_bytes.is_empty() && !title_bytes.starts_with(b"#str") {
                let jp = decode_cp932(title_bytes);
                let clean_jp = jp.trim();
                let final_title = translate_g3_chapter_title(clean_jp).unwrap_or(clean_jp);
                return Some(format!("str 155 {final_title}"));
            }
        }
    }
    // 匹配直写 `scene <title>`（排除 `scene #str155`）
    if trimmed.len() >= 6
        && trimmed[..5].eq_ignore_ascii_case(b"scene")
        && trimmed[5].is_ascii_whitespace()
    {
        let title_bytes = trim_ascii_start(&trimmed[5..]);
        if !title_bytes.is_empty()
            && !title_bytes.starts_with(b"#str")
            && !title_bytes.starts_with(b"$str")
        {
            let jp = decode_cp932(title_bytes);
            let clean_jp = jp.trim();
            let final_title = translate_g3_chapter_title(clean_jp).unwrap_or(clean_jp);
            return Some(format!("scene {final_title}"));
        }
    }
    None
}

#[inline]
fn trim_ascii_start(bytes: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    &bytes[i..]
}

#[inline]
fn read_u32(buf: &[u8], off: usize) -> Result<u32> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| Cs2Error::Truncated(format!("CST 读取 u32 越界: off={off}")))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
