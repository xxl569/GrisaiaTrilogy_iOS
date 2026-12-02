//! 编码策略（`EncodingPolicy`）与 UIF 字符替换表（`uif_config.json`）。
//!
//! 红线契约：
//! - 每个 VFS 挂载源必须绑定独立的 `EncodingPolicy`；
//! - 文件命中对应层级时就地转 UTF-8 再交付给 Parser；
//! - 仅 `ShiftJisWithUif` 层允许经过 `UifTable` 映射，原盘（`RawShiftJis`）、GB18030 层或 `text_fix.json`（`Utf8`）绝不误入 UIF 映射表。

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Cs2Error, Result};

/// VFS 挂载层绑定的文本编码策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EncodingPolicy {
    /// 原盘纯日文 Shift-JIS（CP932），禁止经过 UIF 字符映射。
    RawShiftJis,
    /// Shift-JIS + UIF 字符替换（如第一部汉化底座 `UPDATE01.INT` + `uif_config.json`）。
    ShiftJisWithUif,
    /// 简体中文 GB18030（如第二部 `Grisaia2_cn.cpk`）。
    Gb18030,
    /// 第三部心愿屋 V1 补丁 GB18030（复刻 `Grisaia3_cn.exe` 37B 补丁：放宽双字节边界 `<=0xFE` 并将显示层 CP932 `0x8179/0x817A` `【】` 转为 GBK `0xA1BE/0xA1BF`）。
    Gb18030WishHouseV1,
    /// 原生 UTF-8（如外置 `patch/text_fix.json` 与现代文本补丁）。
    Utf8,
}

/// UIF 字符替换表（解析自 `uif_config.json` 的 `character_substitution` 段）。
#[derive(Debug, Clone)]
pub struct UifTable {
    enabled: bool,
    map: HashMap<char, char>,
}

#[derive(Deserialize)]
struct UifConfigFile {
    #[serde(default)]
    character_substitution: Option<UifCharSubstitution>,
}

#[derive(Deserialize)]
struct UifCharSubstitution {
    #[serde(default)]
    enable: bool,
    #[serde(default)]
    source_characters: String,
    #[serde(default)]
    target_characters: String,
}

impl UifTable {
    /// 直接从一对等长映射字符串构建 UIF 替换表（便于单元测试）。
    pub fn from_pairs(source_chars: &str, target_chars: &str, enabled: bool) -> Result<Self> {
        let src: Vec<char> = source_chars.chars().collect();
        let dst: Vec<char> = target_chars.chars().collect();
        if src.len() != dst.len() {
            return Err(Cs2Error::InvalidFormat(format!(
                "UIF 映射表长度不一致: source={}, target={}",
                src.len(),
                dst.len()
            )));
        }
        let mut map = HashMap::with_capacity(src.len());
        for (s, t) in src.into_iter().zip(dst.into_iter()) {
            map.insert(s, t);
        }
        Ok(Self { enabled, map })
    }

    /// 从 JSON 字符串解析 `uif_config.json`（自动剥离可选 UTF-8 BOM）。
    pub fn from_json_str(json: &str) -> Result<Self> {
        let clean = json.trim_start_matches('\u{feff}');
        let cfg: UifConfigFile = serde_json::from_str(clean)?;
        match cfg.character_substitution {
            Some(sub) => Self::from_pairs(&sub.source_characters, &sub.target_characters, sub.enable),
            None => Ok(Self {
                enabled: false,
                map: HashMap::new(),
            }),
        }
    }

    /// 从磁盘文件加载 `uif_config.json`。
    pub fn from_file(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)?;
        Self::from_json_str(&content)
    }

    /// 返回映射条目数量。
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// 是否为空表。
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// 替换功能是否启用。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 对已完成 Shift-JIS 解码的 UTF-8 字符串执行单次 UIF 字符替换。
    pub fn apply(&self, text: &str) -> String {
        if !self.enabled || self.map.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        for ch in text.chars() {
            if let Some(&mapped) = self.map.get(&ch) {
                out.push(mapped);
            } else {
                out.push(ch);
            }
        }
        out
    }
}

/// 解码 Windows CP932 / Shift-JIS 字节流为 UTF-8。
///
/// 在 `encoding_rs::SHIFT_JIS`（WHATWG）的基础上，确保兼容 Windows CP932 私用区 `0xF040..0xF9FC`（UIF 使用 `0xF040..0xF049` -> `U+E000..U+E009`）。
pub fn decode_cp932(bytes: &[u8]) -> String {
    // WHATWG Shift_JIS 已将 0xF040..0xF9FC 映射到 U+E000..U+E757（与 Windows CP932 EUDC 一致），
    // 并把 0x815C 映射为 U+2015（―）、0x8145 映射为 U+30FB（・）。
    // 为保证 Windows CP932 0x80/0x5C/0x7E 行为完全一致，直接走 encoding_rs::SHIFT_JIS。
    encoding_rs::SHIFT_JIS.decode(bytes).0.into_owned()
}

/// 解码第三部心愿屋 V1 补丁字节流（严格复刻 `Grisaia3_cn.exe` 37B 补丁逻辑）。
///
/// 按 GB18030 多字节边界步进扫描：仅当双字节对齐命中 CP932 书名括号 `0x81 0x79` / `0x81 0x7A` 时，
/// 转换为 GBK `0xA1 0xBE`（`【`）/ `0xA1 0xBF`（`】`），随后整体经 `GB18030` 解码为 UTF-8，
/// 杜绝跨字节边界误判或二次污染。
pub fn decode_gb18030_wishhouse_v1(bytes: &[u8]) -> String {
    // 快路径：若不含 0x81 引导字节则零额外分配直接解码
    if !bytes.contains(&0x81) {
        return encoding_rs::GB18030.decode(bytes).0.into_owned();
    }
    let mut patched = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    let len = bytes.len();
    while i < len {
        let b0 = bytes[i];
        if b0 < 0x80 {
            patched.push(b0);
            i += 1;
        } else if (0x81..=0xFE).contains(&b0) && i + 1 < len {
            let b1 = bytes[i + 1];
            if b0 == 0x81 && b1 == 0x79 {
                patched.push(0xA1);
                patched.push(0xBE);
                i += 2;
            } else if b0 == 0x81 && b1 == 0x7A {
                patched.push(0xA1);
                patched.push(0xBF);
                i += 2;
            } else if (0x30..=0x39).contains(&b1) && i + 3 < len {
                // GB18030 四字节序列
                patched.extend_from_slice(&bytes[i..i + 4]);
                i += 4;
            } else {
                patched.push(b0);
                patched.push(b1);
                i += 2;
            }
        } else {
            patched.push(b0);
            i += 1;
        }
    }
    encoding_rs::GB18030.decode(&patched).0.into_owned()
}

/// 按指定的 `EncodingPolicy` 将原始字节流解码为 UTF-8 字符串。
///
/// 仅当 `policy == EncodingPolicy::ShiftJisWithUif` 且提供了 `uif` 时才会触发 UIF 字符映射，
/// 彻底杜绝原盘日文脚本或 `text_fix.json` UTF-8 文本被误送入 UIF 映射造成二次污染。
pub fn decode_with_policy(bytes: &[u8], policy: EncodingPolicy, uif: Option<&UifTable>) -> String {
    match policy {
        EncodingPolicy::RawShiftJis => decode_cp932(bytes),
        EncodingPolicy::ShiftJisWithUif => {
            let decoded = decode_cp932(bytes);
            if let Some(table) = uif {
                table.apply(&decoded)
            } else {
                decoded
            }
        }
        EncodingPolicy::Gb18030 => encoding_rs::GB18030.decode(bytes).0.into_owned(),
        EncodingPolicy::Gb18030WishHouseV1 => decode_gb18030_wishhouse_v1(bytes),
        EncodingPolicy::Utf8 => {
            let clean = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            String::from_utf8_lossy(clean).into_owned()
        }
    }
}
