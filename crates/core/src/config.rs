//! CatSystem2 配置与辅助脚本解析器：
//! - `nametable.csv`（随所属层 `EncodingPolicy` 转 UTF-8）
//! - `cglist.dat`（CG 鉴赏分组与差分条目表）
//! - `vram.xml`（舞台平面坐标系与默认锚点）
//! - `startup.xml`（封包挂载清单与逻辑分辨率）
//! - `FES` (`.fes`) 压缩文本脚本基础读取器

use crate::cst::inflate_lenient_zlib;
use crate::encoding::{decode_with_policy, EncodingPolicy, UifTable};
use crate::error::{Cs2Error, Result};

/// `nametable.csv` 单条角色语音路由记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameTableEntry {
    /// 角色声道 ID（如 `0`=由美子、`1`=天音等）。
    pub char_id: i32,
    /// 显示名匹配键（已转 UTF-8，如 `"由美子"`、`"【榊由美子】"`）。
    pub display_name: String,
    /// 语音文件前缀（如 `"yum"`、`"ama"`）。
    pub voice_prefix: String,
    /// 可选格式模板（如 `"%f%nS"`）。
    pub format_pattern: String,
}

/// 解析 `nametable.csv`（TSV 格式，兼容第一部无引号与第二/三部双引号包裹）。
pub fn parse_nametable_csv(
    raw_bytes: &[u8],
    policy: EncodingPolicy,
    uif: Option<&UifTable>,
) -> Vec<NameTableEntry> {
    let utf8 = decode_with_policy(raw_bytes, policy, uif);
    let mut entries = Vec::new();
    for line in utf8.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('\t').collect();
        if cols.len() < 3 {
            continue;
        }
        let Ok(char_id) = strip_quotes(cols[0]).parse::<i32>() else {
            continue;
        };
        let display_name = normalize_nametable_brackets(strip_quotes(cols[1]), policy);
        entries.push(NameTableEntry {
            char_id,
            display_name,
            voice_prefix: strip_quotes(cols[2]).to_string(),
            format_pattern: cols
                .get(3)
                .map(|s| strip_quotes(s).to_string())
                .unwrap_or_default(),
        });
    }
    entries
}

/// 将第二部 EVB `nametable.csv` 中残留 Shift-JIS `0x8179/0x817A`（经 GB18030 误译的 `亂`/`亃`）定向归一为 `【`/`】`。
fn normalize_nametable_brackets(raw: &str, policy: EncodingPolicy) -> String {
    if policy == EncodingPolicy::Gb18030 {
        if let Some(inner) = raw.strip_prefix('亂').and_then(|s| s.strip_suffix('亃')) {
            return format!("【{inner}】");
        }
    }
    raw.to_string()
}

fn strip_quotes(s: &str) -> &str {
    let t = s.trim();
    t.strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .unwrap_or(t)
}

/// `cglist.dat` 单个 CG 鉴赏分组。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CgGroup {
    /// 全局解锁标记 ID（如 `200`, `264`）。
    pub flag_id: u32,
    /// 缩略图/主 CG 名称（如 `"yum018"`）。
    pub base_name: String,
    /// 该分组下所有差分变体名称（如 `["yum018a", "yum018b"]`）。
    pub variants: Vec<String>,
}

/// `cglist.dat` 完整解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CgList {
    /// 头部前两个保留字段。
    pub reserved: [u32; 2],
    /// CG 组数量。
    pub group_count: u32,
    /// 全部分组列表。
    pub groups: Vec<CgGroup>,
}

/// 解析二进制 `cglist.dat`。
///
/// 实测三部曲二进制布局：
/// - 12 字节头：`reserved: [u32; 2]` + `group_count: u32`；
/// - 每组：`flag_id: u32` + `base_name: [u8; 64]` + `variant_count: u32` + `variants: [[u8; 64]; variant_count]`。
pub fn parse_cglist_dat(bytes: &[u8]) -> Result<CgList> {
    if bytes.len() < 12 {
        return Err(Cs2Error::Truncated("cglist.dat 头部不足 12 字节".into()));
    }
    let r0 = read_u32(bytes, 0)?;
    let r1 = read_u32(bytes, 4)?;
    let group_count = read_u32(bytes, 8)?;

    let mut pos = 12usize;
    let mut groups = Vec::with_capacity(group_count as usize);

    for gi in 0..group_count {
        if pos + 72 > bytes.len() {
            return Err(Cs2Error::Truncated(format!(
                "cglist.dat 第 {gi} 组头部越界 (pos={pos}, len={})",
                bytes.len()
            )));
        }
        let flag_id = read_u32(bytes, pos)?;
        pos += 4;
        let base_name = read_fixed_cstr(&bytes[pos..pos + 64]);
        pos += 64;
        let variant_count = read_u32(bytes, pos)? as usize;
        pos += 4;

        let need = variant_count.saturating_mul(64);
        if pos + need > bytes.len() {
            return Err(Cs2Error::Truncated(format!(
                "cglist.dat 第 {gi} 组 ({base_name}) 差分越界 (count={variant_count})"
            )));
        }
        let mut variants = Vec::with_capacity(variant_count);
        for _ in 0..variant_count {
            variants.push(read_fixed_cstr(&bytes[pos..pos + 64]));
            pos += 64;
        }
        groups.push(CgGroup {
            flag_id,
            base_name,
            variants,
        });
    }

    Ok(CgList {
        reserved: [r0, r1],
        group_count,
        groups,
    })
}

/// `vram.xml` 单个舞台平面（`<plXX>`）配置。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VramPlaneConfig {
    /// 平面标签名（如 `"pl00"`, `"pl01"`）。
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub disp: i32,
    pub shift_x: i32,
    pub shift_y: i32,
    pub base_x: i32,
    pub base_y: i32,
    pub pos_x: i32,
    pub pos_y: i32,
}

/// `vram.xml` 解析结果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VramConfig {
    /// `<plane>` 下的全部平面配置。
    pub planes: Vec<VramPlaneConfig>,
    /// 原始解码后的 UTF-8 文本（便于完整审计）。
    pub raw_utf8: String,
}

/// 解析 `vram.xml`（零额外 XML 依赖的轻量严格标签提取器）。
pub fn parse_vram_xml(
    raw_bytes: &[u8],
    policy: EncodingPolicy,
    uif: Option<&UifTable>,
) -> VramConfig {
    let raw_utf8 = decode_with_policy(raw_bytes, policy, uif);
    let mut planes = Vec::new();

    if let Some(plane_block) = extract_xml_tag_body(&raw_utf8, "plane") {
        // 遍历所有 <plXX>...</plXX> 或 <...></...> 子块
        let mut cursor = 0usize;
        while let Some(rel_open) = plane_block[cursor..].find('<') {
            let open_pos = cursor + rel_open;
            let rest = &plane_block[open_pos..];
            if rest.starts_with("<!--") {
                if let Some(end_c) = rest.find("-->") {
                    cursor = open_pos + end_c + 3;
                    continue;
                } else {
                    break;
                }
            }
            if rest.starts_with("</") {
                if let Some(gt) = rest.find('>') {
                    cursor = open_pos + gt + 1;
                    continue;
                } else {
                    break;
                }
            }
            let Some(gt) = rest.find('>') else { break };
            let tag_name = rest[1..gt].trim();
            if tag_name.is_empty() || tag_name.ends_with('/') {
                cursor = open_pos + gt + 1;
                continue;
            }
            let close_pat = format!("</{tag_name}>");
            let inner_start = open_pos + gt + 1;
            if let Some(rel_close) = plane_block[inner_start..].find(&close_pat) {
                let inner = &plane_block[inner_start..inner_start + rel_close];
                let base_block = extract_xml_tag_body(inner, "base").unwrap_or("");
                let pos_block = extract_xml_tag_body(inner, "pos").unwrap_or("");
                planes.push(VramPlaneConfig {
                    name: tag_name.to_string(),
                    x: extract_xml_i32_direct(inner, "x").unwrap_or(0),
                    y: extract_xml_i32_direct(inner, "y").unwrap_or(0),
                    width: extract_xml_i32(inner, "width").unwrap_or(0),
                    height: extract_xml_i32(inner, "height").unwrap_or(0),
                    disp: extract_xml_i32(inner, "disp").unwrap_or(0),
                    shift_x: extract_xml_i32(inner, "shift_x").unwrap_or(0),
                    shift_y: extract_xml_i32(inner, "shift_y").unwrap_or(0),
                    base_x: extract_xml_i32(base_block, "x").unwrap_or(0),
                    base_y: extract_xml_i32(base_block, "y").unwrap_or(0),
                    pos_x: extract_xml_i32(pos_block, "x").unwrap_or(0),
                    pos_y: extract_xml_i32(pos_block, "y").unwrap_or(0),
                });
                cursor = inner_start + rel_close + close_pat.len();
            } else {
                cursor = inner_start;
            }
        }
    }

    VramConfig { planes, raw_utf8 }
}

/// `startup.xml` 基础摘要。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartupConfig {
    /// 声明的逻辑宽度（若存在 `<width>`）。
    pub screen_width: Option<u32>,
    /// 声明的逻辑高度（若存在 `<height>`）。
    pub screen_height: Option<u32>,
    /// 声明挂载的 `.int` 封包列表（所有 `<int>...</int>`）。
    pub int_archives: Vec<String>,
}

/// 解析 `startup.xml` 基础配置。
pub fn parse_startup_xml(
    raw_bytes: &[u8],
    policy: EncodingPolicy,
    uif: Option<&UifTable>,
) -> StartupConfig {
    let utf8 = decode_with_policy(raw_bytes, policy, uif);
    let screen_width = extract_xml_i32(&utf8, "width").and_then(|v| u32::try_from(v).ok());
    let screen_height = extract_xml_i32(&utf8, "height").and_then(|v| u32::try_from(v).ok());
    let mut int_archives = Vec::new();
    let mut cur = 0usize;
    while let Some(rel) = utf8[cur..].find("<int>") {
        let start = cur + rel + 5;
        if let Some(end_rel) = utf8[start..].find("</int>") {
            let val = utf8[start..start + end_rel].trim();
            if !val.is_empty() {
                int_archives.push(val.to_string());
            }
            cur = start + end_rel + 6;
        } else {
            break;
        }
    }
    StartupConfig {
        screen_width,
        screen_height,
        int_archives,
    }
}

/// 解压后的 `FES` (`.fes`) 脚本基础结构。
#[derive(Debug, Clone)]
pub struct FesScript {
    /// 脚本名。
    pub name: String,
    /// 解压后按所属层编码转为 UTF-8 的完整脚本文本。
    pub text: String,
    /// 提取出的 `#MACRO` / `#SUBCOMMAND` 等段头列表。
    pub sections: Vec<String>,
}

/// 解析 CatSystem2 `FES\0` 压缩脚本文件。
pub fn parse_fes(
    name: impl Into<String>,
    raw_bytes: &[u8],
    policy: EncodingPolicy,
    uif: Option<&UifTable>,
) -> Result<FesScript> {
    let name = name.into();
    if raw_bytes.len() < 16 {
        return Err(Cs2Error::Truncated(format!("{name}: FES 头部不足 16 字节")));
    }
    if &raw_bytes[0..4] != b"FES\0" {
        return Err(Cs2Error::InvalidMagic {
            expected: "FES\\0".into(),
            actual: format!("{:?}", &raw_bytes[0..4]),
        });
    }
    let comp_size = read_u32(raw_bytes, 4)? as usize;
    let uncomp_size = read_u32(raw_bytes, 8)? as usize;

    let body = if comp_size == 0 {
        let end = (16 + uncomp_size).min(raw_bytes.len());
        raw_bytes[16..end].to_vec()
    } else {
        let end = (16 + comp_size).min(raw_bytes.len());
        let (dec, _) = inflate_lenient_zlib(&raw_bytes[16..end], uncomp_size)?;
        dec
    };

    let text = decode_with_policy(&body, policy, uif);
    let sections = text
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('#'))
        .map(String::from)
        .collect();

    Ok(FesScript {
        name,
        text,
        sections,
    })
}

fn extract_xml_tag_body<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let rel_end = xml[start..].find(&close)?;
    Some(&xml[start..start + rel_end])
}

fn extract_xml_i32(xml: &str, tag: &str) -> Option<i32> {
    extract_xml_tag_body(xml, tag)?.trim().parse::<i32>().ok()
}

/// 仅在进入 `<base>` / `<pos>` 子块之前提取顶层 `<x>` / `<y>`，防止误读子块同名字段。
fn extract_xml_i32_direct(xml: &str, tag: &str) -> Option<i32> {
    let cutoff = xml
        .find("<base>")
        .into_iter()
        .chain(xml.find("<pos>"))
        .min()
        .unwrap_or(xml.len());
    extract_xml_i32(&xml[..cutoff], tag)
}

fn read_fixed_cstr(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

#[inline]
fn read_u32(buf: &[u8], off: usize) -> Result<u32> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| Cs2Error::Truncated(format!("Config 读取 u32 越界: off={off}")))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
