//! 外置热修复补丁 `patch/text_fix.json` 冻结契约与校验器。
//!
//! 冻结 Schema 契约：
//! - 定位键：`script_name`（归一化 ASCII 小写，如 `"ama01.cst"`）+ `.cst` 原始条目索引 `entry_index` + `orig_crc16`；
//! - 覆写时机：在 VFS 层完成编码转 UTF-8（含可选 UIF 映射）**之后**应用，绝不再经 UIF 映射表；
//! - 校验保障：强制校验 `orig_crc16` 与原文完全一致，并提供 CS2 控制符（`\n`、`\@`、`\[...]`、`\r`、`\fn`、`\pc` 等）保真核查。

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Cs2Error, Result};
use crate::kif::normalize_vfs_path;
use crate::vfs::{find_file_in_dir_ci, find_path_case_insensitive};

/// `patch/text_fix.json` 顶层 Schema。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextFixFile {
    /// Schema 版本号（当前冻结为 `1`）。
    pub schema_version: u32,
    /// 目标游戏标识（如 `"grisaia1"`）。
    pub game_id: String,
    /// 补丁条目集合。
    pub entries: Vec<TextFixEntry>,
}

/// 单条外置文本补丁记录（同时兼容待补翻清单导出）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextFixEntry {
    /// 所属 `.cst` 脚本名（归一化小写，如 `"ama01.cst"`）。
    pub script_name: String,
    /// `.cst` 解压后的原始条目索引（`0..entries.len()`）。
    pub entry_index: usize,
    /// 条目类型低字节（`0x20` 对白 / `0x21` 人名 / `0x30` 含可见文本指令）。
    pub entry_kind: u8,
    /// 解码为 UTF-8（经所属层 `EncodingPolicy` 处理后）的原文 CRC16-CCITT 校验值（十六进制或 `u16`）。
    pub orig_crc16: u16,
    /// 原文（UTF-8，仅用于人工校对与审阅，运行时以 `orig_crc16` 做强校验）。
    pub orig_text: String,
    /// 补翻后的目标 UTF-8 文本（为空表示尚未补翻，在 `apply` 时跳过）。
    #[serde(default)]
    pub translated_text: String,
    /// 若 `entry_kind == 0x30`，可标注具体指令名（如 `select` / `title`），便于审校。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_tag: Option<String>,
}

/// 运行时快速查表覆写器（按 `(script_name_lower, entry_index)` 索引）。
#[derive(Debug, Clone, Default)]
pub struct TextFixOverlay {
    by_script: HashMap<String, HashMap<usize, TextFixEntry>>,
}

/// 控制符校验模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlCodeCheckMode {
    /// 严格校验：要求译文与原文提取出的 CS2 控制符序列 100% 相同。
    Strict,
    /// 宽松校验：仅校验 `orig_crc16`，允许调整换行 `\n` 位置。
    Relaxed,
}

impl TextFixOverlay {
    /// 从 `TextFixFile` 构建内存覆写索引。
    pub fn from_file_model(file: TextFixFile) -> Result<Self> {
        if file.schema_version != 1 {
            return Err(Cs2Error::TextFix(format!(
                "不支持的 text_fix schema_version: {}",
                file.schema_version
            )));
        }
        let mut by_script: HashMap<String, HashMap<usize, TextFixEntry>> = HashMap::new();
        for mut e in file.entries {
            e.script_name = normalize_vfs_path(&e.script_name);
            by_script
                .entry(e.script_name.clone())
                .or_default()
                .insert(e.entry_index, e);
        }
        Ok(Self { by_script })
    }

    /// 从 JSON 字符串加载（自动剥离可选 UTF-8 BOM）。
    pub fn from_json_str(json: &str) -> Result<Self> {
        let clean = json.trim_start_matches('\u{feff}');
        let model: TextFixFile = serde_json::from_str(clean)?;
        Self::from_file_model(model)
    }

    /// 从磁盘文件加载 `patch/text_fix.json`。
    pub fn from_path(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)?;
        Self::from_json_str(&content)
    }

    /// 按冻结优先级解析并加载 `text_fix.json`（严格支持 iOS APFS 大小写不敏感与 `.pck` 内存直传）：
    ///
    /// 1. 显式指定的外置文件路径（若存在）；
    /// 2. 外置 `assets_root/patch/<profile_id>/text_fix.json`（两级目录与文件名均大小写不敏感）；
    /// 3. 外置 `assets_root/patch/text_fix.json`（目录与文件名均大小写不敏感）；
    /// 4. 内存直传 JSON 字符串（由 Godot `FileAccess.get_file_as_string("res://patch/<profile>/text_fix.json")` 经 FFI 传入，绝不落盘 `user://cache`）。
    ///
    /// 返回 `(Option<TextFixOverlay>, source_description)`。
    pub fn resolve_with_priority(
        assets_root: &Path,
        profile_id: &str,
        explicit_path: Option<&Path>,
        embedded_json: Option<&str>,
    ) -> Result<(Option<Self>, String)> {
        // 1. 显式外部路径（支持同目录与 assets_root 相对子目录大小写不敏感匹配）
        if let Some(ep) = explicit_path {
            if !ep.as_os_str().is_empty() {
                let resolved_ep = if ep.is_file() {
                    Some(ep.to_path_buf())
                } else if let Ok(rel) = ep.strip_prefix(assets_root) {
                    let segs: Vec<String> = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    let seg_refs: Vec<&str> = segs.iter().map(String::as_str).collect();
                    find_path_case_insensitive(assets_root, &seg_refs, false)
                } else if let (Some(parent), Some(fname)) =
                    (ep.parent(), ep.file_name().and_then(|s| s.to_str()))
                {
                    find_file_in_dir_ci(parent, fname)
                } else {
                    None
                };
                if let Some(fp) = resolved_ep {
                    let ov = Self::from_path(&fp)?;
                    return Ok((Some(ov), format!("explicit:{}", fp.display())));
                }
            }
        }

        // 2. 外置 assets_root/patch/<profile_id>/text_fix.json（大小写不敏感）
        if let Some(fp) =
            find_path_case_insensitive(assets_root, &["patch", profile_id, "text_fix.json"], false)
        {
            let ov = Self::from_path(&fp)?;
            return Ok((Some(ov), format!("external:{}", fp.display())));
        }

        // 3. 外置 assets_root/patch/text_fix.json（大小写不敏感）
        if let Some(fp) =
            find_path_case_insensitive(assets_root, &["patch", "text_fix.json"], false)
        {
            let ov = Self::from_path(&fp)?;
            return Ok((Some(ov), format!("external:{}", fp.display())));
        }

        // 4. 内存直传内嵌 JSON（兼容 iOS .pck）
        if let Some(raw_json) = embedded_json {
            if !raw_json.trim().is_empty() {
                let ov = Self::from_json_str(raw_json)?;
                return Ok((
                    Some(ov),
                    format!("embedded:res://patch/{profile_id}/text_fix.json(memory)"),
                ));
            }
        }

        Ok((None, "none".to_string()))
    }

    /// 返回已索引的补丁总条数。
    pub fn total_entries(&self) -> usize {
        self.by_script.values().map(HashMap::len).sum()
    }

    /// 对指定脚本的单个已解码 UTF-8 条目尝试应用覆写（不校验 `entry_kind`）。
    ///
    /// - 若无匹配条目，返回 `Ok(None)`；
    /// - 若条目存在但 `translated_text` 为空，返回 `Ok(None)`；
    /// - 若 `orig_crc16` 不匹配或严格模式下 CS2 控制符受损，返回 `Err(Cs2Error::TextFix)`。
    pub fn resolve_entry(
        &self,
        script_name: &str,
        entry_index: usize,
        decoded_orig_utf8: &str,
        check_mode: ControlCodeCheckMode,
    ) -> Result<Option<&str>> {
        self.resolve_entry_with_kind(script_name, entry_index, None, decoded_orig_utf8, check_mode)
    }

    /// 对指定脚本的单个已解码 UTF-8 条目尝试应用覆写，并可选强校验 `.cst` 条目类型 `entry_kind`。
    pub fn resolve_entry_with_kind(
        &self,
        script_name: &str,
        entry_index: usize,
        actual_kind_lo: Option<u8>,
        decoded_orig_utf8: &str,
        check_mode: ControlCodeCheckMode,
    ) -> Result<Option<&str>> {
        let key = normalize_vfs_path(script_name);
        let Some(script_map) = self.by_script.get(&key) else {
            return Ok(None);
        };
        let Some(fix) = script_map.get(&entry_index) else {
            return Ok(None);
        };
        if fix.translated_text.is_empty() {
            return Ok(None);
        }
        if let Some(kind_lo) = actual_kind_lo {
            if fix.entry_kind != 0 && fix.entry_kind != kind_lo {
                return Err(Cs2Error::TextFix(format!(
                    "{key}[{entry_index}] entry_kind 不匹配: 期望 0x{:02X}, 实际 0x{:02X}",
                    fix.entry_kind, kind_lo
                )));
            }
        }
        let actual_crc = crc16_ccitt(decoded_orig_utf8.as_bytes());
        if actual_crc != fix.orig_crc16 {
            return Err(Cs2Error::TextFix(format!(
                "{key}[{entry_index}] orig_crc16 不匹配: 期望 0x{:04X}, 实际 0x{:04X}",
                fix.orig_crc16, actual_crc
            )));
        }
        if check_mode == ControlCodeCheckMode::Strict {
            verify_cs2_control_codes(decoded_orig_utf8, &fix.translated_text).map_err(|msg| {
                Cs2Error::TextFix(format!("{key}[{entry_index}] 控制符保真校验失败: {msg}"))
            })?;
        }
        Ok(Some(fix.translated_text.as_str()))
    }
}

/// 计算标准 CRC16-CCITT (False: poly=`0x1021`, init=`0xFFFF`)。
pub fn crc16_ccitt(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// 从已转 UTF-8 的 CatSystem2 文本中提取全部反斜杠控制符序列。
///
/// 覆盖三部曲实测全部 CS2 控制符：`\n`、`\@`、`\r`、`\b`、`\m`、`\p`/`\pc`/`\pl`/`\pr`、
/// `\w<数字>;?`、`\c0x<hex>;`/`\c`、`\f<有符号数字>;?`/`\fss`/`\fs`/`\fn`/`\fl`/`\fll`/`\fr`/`\fc...;`、`\[`/`\]` 等，
/// 避免无分号控制符（如 `\fn`、`\pc`、`\c`）向后贪婪吞并译文中的普通 ASCII 词。
pub fn extract_cs2_control_codes(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\\' {
            i += 1;
            continue;
        }
        if i + 1 >= chars.len() {
            out.push("\\".to_string());
            break;
        }
        let start = i;
        let next = chars[i + 1];
        match next {
            // 固定单字符控制符
            'n' | '@' | 'r' | 'b' | 'm' | '\\' | '[' | ']' => {
                i += 2;
                out.push(chars[start..i].iter().collect());
            }
            // 等待指令：\w0; / \w12 / \w15;
            'w' => {
                i += 2;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                if i < chars.len() && chars[i] == ';' {
                    i += 1;
                }
                out.push(chars[start..i].iter().collect());
            }
            // 颜色指令：\c0x0000ff; / \c1; / 裸 \c（恢复默认颜色）
            'c' => {
                i += 2;
                if i + 1 < chars.len() && chars[i] == '0' && (chars[i + 1] == 'x' || chars[i + 1] == 'X') {
                    i += 2;
                    while i < chars.len() && chars[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                    if i < chars.len() && chars[i] == ';' {
                        i += 1;
                    }
                } else {
                    let num_start = i;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i > num_start && i < chars.len() && chars[i] == ';' {
                        i += 1;
                    }
                }
                out.push(chars[start..i].iter().collect());
            }
            // 对齐/停顿指令：\pc / \pl / \pr（可选参数+分号）或裸 \p
            'p' => {
                i += 2;
                if i < chars.len() && matches!(chars[i], 'c' | 'l' | 'r') {
                    i += 1;
                    let arg_start = i;
                    while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '-' || chars[i] == ',') {
                        i += 1;
                    }
                    if i > arg_start && i < chars.len() && chars[i] == ';' {
                        i += 1;
                    } else if i == arg_start && i < chars.len() && chars[i] == ';' {
                        i += 1;
                    }
                }
                out.push(chars[start..i].iter().collect());
            }
            // 字体指令：\f29; / \f-20; / \f-7 / \fss / \fs / \fn / \fl / \fll / \fr / \fc...; / 裸 \f
            'f' => {
                i += 2;
                if i < chars.len() {
                    match chars[i] {
                        'c' => {
                            // \fc<参数>;
                            i += 1;
                            while i < chars.len()
                                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '-')
                            {
                                i += 1;
                            }
                            if i < chars.len() && chars[i] == ';' {
                                i += 1;
                            }
                        }
                        's' => {
                            i += 1;
                            if i < chars.len() && chars[i] == 's' {
                                i += 1;
                            }
                            if i < chars.len() && chars[i] == ';' {
                                i += 1;
                            }
                        }
                        'l' => {
                            i += 1;
                            if i < chars.len() && chars[i] == 'l' {
                                i += 1;
                            }
                            if i < chars.len() && chars[i] == ';' {
                                i += 1;
                            }
                        }
                        'n' | 'r' => {
                            i += 1;
                            if i < chars.len() && chars[i] == ';' {
                                i += 1;
                            }
                        }
                        '-' | '+' | '0'..='9' => {
                            if chars[i] == '-' || chars[i] == '+' {
                                i += 1;
                            }
                            while i < chars.len() && chars[i].is_ascii_digit() {
                                i += 1;
                            }
                            if i < chars.len() && chars[i] == ';' {
                                i += 1;
                            }
                        }
                        ';' => {
                            i += 1;
                        }
                        _ => {}
                    }
                }
                out.push(chars[start..i].iter().collect());
            }
            // 其他控制符：仅当在短参数窗口内显式以 ';' 闭合时作为参数化控制符，否则按双字符处理
            _ => {
                i += 2;
                if next.is_ascii_alphabetic() {
                    let mut scan = i;
                    let limit = (i + 16).min(chars.len());
                    while scan < limit
                        && (chars[scan].is_ascii_alphanumeric()
                            || chars[scan] == '_'
                            || chars[scan] == '-'
                            || chars[scan] == ',')
                    {
                        scan += 1;
                    }
                    if scan < chars.len() && chars[scan] == ';' {
                        i = scan + 1;
                    }
                }
                out.push(chars[start..i].iter().collect());
            }
        }
    }
    out
}

/// 校验译文是否完整保留了原文的 CS2 关键控制符。
///
/// 规则：允许译文根据中文排版合理增删/调整折行 `\n`，但其余全部控制符（`\@` 停顿、`\r` 回车、`\w` 等待、
/// `\f*` 字体、`\c*` 颜色、`\p`/`\pc` 对齐停顿、以及任何孤立反斜杠）序列必须与原文 100% 严格一致。
pub fn verify_cs2_control_codes(orig: &str, translated: &str) -> std::result::Result<(), String> {
    let orig_codes = extract_cs2_control_codes(orig);
    let trans_codes = extract_cs2_control_codes(translated);

    // 精确比对除 \n 外的全部控制符序列
    let orig_critical: Vec<&str> = orig_codes
        .iter()
        .map(String::as_str)
        .filter(|&c| c != "\\n")
        .collect();
    let trans_critical: Vec<&str> = trans_codes
        .iter()
        .map(String::as_str)
        .filter(|&c| c != "\\n")
        .collect();

    if orig_critical != trans_critical {
        return Err(format!(
            "关键控制符序列不一致: orig={orig_critical:?}, trans={trans_critical:?}"
        ));
    }
    Ok(())
}

/// 第二部《灰色的迷宫》只读原盘单处已知残留 Shift-JIS 场景标题定向修复（不动原盘）。
///
/// 实盘证据：`Grisaia2_cn.cpk` 内 `scene/dave_select_00.cst` 条目 0/1 保留了未汉化的日文 Shift-JIS 字节
/// （GB18030 解码为 `僨僀僽嫵庼偺敳偒傑偔傝Channel`），而在同源 `dave_start.cst` 中正确汉化为「戴夫教授的冲冲频道」。
const G2_DAVE_MOJIBAKE_TITLE: &str = "僨僀僽嫵庼偺敳偒傑偔傝Channel";
const G2_DAVE_FIXED_TITLE: &str = "戴夫教授的冲冲频道";

/// 在解析/执行层对指定作品的已知只读原盘缺陷执行定向无损归一（返回 `Some(修复后文本)` 或 `None`）。
pub fn apply_builtin_script_fix(
    game_id: crate::profile::GameId,
    script_name: &str,
    entry_kind_lo: u8,
    text: &str,
) -> Option<String> {
    if game_id != crate::profile::GameId::Grisaia2 || entry_kind_lo != 0x30 {
        return None;
    }
    let norm = normalize_vfs_path(script_name);
    let stem = norm
        .rsplit('/')
        .next()
        .unwrap_or(&norm)
        .strip_suffix(".cst")
        .unwrap_or(&norm);
    if stem == "dave_select_00" && text.contains(G2_DAVE_MOJIBAKE_TITLE) {
        return Some(text.replace(G2_DAVE_MOJIBAKE_TITLE, G2_DAVE_FIXED_TITLE));
    }
    None
}
