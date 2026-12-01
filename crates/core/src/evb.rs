//! Enigma Virtual Box (`EVB\0`) 明文虚拟容器只读解析器（用于第二部 `Grisaia2_cn.cpk`）。
//!
//! 特性：
//! - 基于 `memmap2::Mmap` 零拷贝只读映射，映射后立即释放文件描述符（常驻 FD = 0）；
//! - 完整递归解析 UTF-16LE 虚拟目录树，按顺序计算每个虚拟文件在平坦载荷区中的偏移与长度；
//! - 同时按完整相对路径（如 `scene/amass_1.cst`）与短文件名（如 `amass_1.cst`，按需）提供快速索引。

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use memmap2::Mmap;

use crate::error::{Cs2Error, Result};
use crate::kif::normalize_vfs_path;

/// 单个 EVB 虚拟文件元数据。
#[derive(Debug, Clone)]
pub struct EvbEntryMeta {
    /// 原始相对路径（如 `scene/amass_1.cst`、`_pic/_sdyum012a/_sdyum012a_0_000.png`）。
    pub raw_path: String,
    /// 归一化 ASCII 小写路径键。
    pub key: String,
    /// 载荷在容器内的起始偏移。
    pub offset: usize,
    /// 原始文件大小。
    pub orig_size: usize,
    /// 存储载荷大小。
    pub stored_size: usize,
}

enum EvbBacking {
    Mmap(Mmap),
    Memory(Vec<u8>),
}

impl EvbBacking {
    #[inline]
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Mmap(m) => m,
            Self::Memory(v) => v,
        }
    }
}

/// 明文 EVB (`.cpk`) 零拷贝只读虚拟文件系统容器。
pub struct EvbArchive {
    name: String,
    source_path: Option<PathBuf>,
    backing: EvbBacking,
    entries: Vec<EvbEntryMeta>,
    by_path: HashMap<String, usize>,
    by_basename: HashMap<String, usize>,
}

impl EvbArchive {
    /// 以严格只读 `Mmap` 方式打开 `.cpk` EVB 容器（映射后立即关闭 `File`）。
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        // SAFETY: 原版与补丁容器遵循只读红线，不会被外部并发修改。
        let mmap = unsafe { Mmap::map(&file)? };
        drop(file);
        let label = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self::from_backing(label, Some(path.to_path_buf()), EvbBacking::Mmap(mmap))
    }

    /// 从内存缓冲区加载 EVB 容器（用于单元测试）。
    pub fn from_bytes(label: impl Into<String>, bytes: Vec<u8>) -> Result<Self> {
        Self::from_backing(label.into(), None, EvbBacking::Memory(bytes))
    }

    fn from_backing(
        name: String,
        source_path: Option<PathBuf>,
        backing: EvbBacking,
    ) -> Result<Self> {
        let data = backing.as_bytes();
        if data.len() < 0x54 {
            return Err(Cs2Error::Truncated(format!("{name}: EVB 头部截断")));
        }
        if &data[0..4] != b"EVB\0" {
            return Err(Cs2Error::InvalidMagic {
                expected: "EVB\\0".into(),
                actual: format!("{:?}", &data[0..4]),
            });
        }
        let header_size = read_u32(data, 4)? as usize;
        if header_size != 0x40 {
            return Err(Cs2Error::InvalidFormat(format!(
                "{name}: 非预期 EVB header_size={header_size:#x}"
            )));
        }
        let tree_size = read_u32(data, header_size)? as usize;
        let payload_start = header_size
            .checked_add(tree_size)
            .and_then(|v| v.checked_add(4))
            .ok_or_else(|| Cs2Error::Truncated(format!("{name}: EVB 树长度溢出")))?;
        if payload_start > data.len() {
            return Err(Cs2Error::Truncated(format!(
                "{name}: EVB 目录树越界 (payload_start={payload_start}, len={})",
                data.len()
            )));
        }

        // 目录根节点紧接在 0x40 + 19 字节树头之后（0x53）
        let mut cursor = header_size + 19;
        let mut data_cursor = payload_start;
        let mut entries = Vec::new();
        parse_evb_node(
            data,
            &mut cursor,
            &mut data_cursor,
            "",
            &mut entries,
            &name,
        )?;

        let mut by_path = HashMap::with_capacity(entries.len());
        let mut by_basename = HashMap::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            by_path.insert(e.key.clone(), i);
            // 为 scene/xxx.cst 或 config/nametable.csv 同时登记短文件名键，以便兼容 CS2 扁平查找
            if let Some((_, base)) = e.key.rsplit_once('/') {
                by_basename.entry(base.to_string()).or_insert(i);
            } else {
                by_basename.entry(e.key.clone()).or_insert(i);
            }
        }

        Ok(Self {
            name,
            source_path,
            backing,
            entries,
            by_path,
            by_basename,
        })
    }

    /// 容器名称。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 磁盘物理路径（仅 `EvbArchive::open` 方式打开时存在）。
    pub fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }

    /// 文件总数。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 全部文件元数据列表。
    pub fn entries(&self) -> &[EvbEntryMeta] {
        &self.entries
    }

    /// 零拷贝读取文件字节切片（优先精确相对路径，其次允许按短文件名回退）。
    pub fn get_slice(&self, path: &str, allow_basename_fallback: bool) -> Option<&[u8]> {
        let key = normalize_vfs_path(path);
        let idx = self
            .by_path
            .get(&key)
            .copied()
            .or_else(|| {
                if allow_basename_fallback && !key.contains('/') {
                    self.by_basename.get(&key).copied()
                } else {
                    None
                }
            })?;
        let meta = &self.entries[idx];
        Some(&self.backing.as_bytes()[meta.offset..meta.offset + meta.stored_size])
    }

    /// 检查是否包含路径。
    pub fn contains(&self, path: &str, allow_basename_fallback: bool) -> bool {
        self.get_slice(path, allow_basename_fallback).is_some()
    }

    /// 按索引零拷贝读取载荷切片。
    pub fn slice_by_index(&self, idx: usize) -> Option<&[u8]> {
        let meta = self.entries.get(idx)?;
        Some(&self.backing.as_bytes()[meta.offset..meta.offset + meta.stored_size])
    }
}

fn parse_evb_node(
    data: &[u8],
    cursor: &mut usize,
    data_cursor: &mut usize,
    parent: &str,
    out: &mut Vec<EvbEntryMeta>,
    label: &str,
) -> Result<()> {
    let _node_id = read_u32(data, *cursor)?;
    let _depth = read_u32(data, *cursor + 4)?;
    let child_count = read_u32(data, *cursor + 8)? as usize;
    *cursor += 12;

    let name = read_utf16le_nul(data, cursor)?;
    let node_type = *data
        .get(*cursor)
        .ok_or_else(|| Cs2Error::Truncated(format!("{label}: EVB 节点类型越界")))?;
    *cursor += 1;

    match node_type {
        // 目录节点
        3 => {
            // 1 字节标志 + 3 × 8 字节 Windows FILETIME + 4 字节保留
            let skip = 1 + 24 + 4;
            if *cursor + skip > data.len() {
                return Err(Cs2Error::Truncated(format!("{label}: EVB 目录节点截断")));
            }
            *cursor += skip;
            let cur_path = if name == "%DEFAULT FOLDER%" {
                String::new()
            } else if parent.is_empty() {
                name
            } else {
                format!("{parent}/{name}")
            };
            for _ in 0..child_count {
                parse_evb_node(data, cursor, data_cursor, &cur_path, out, label)?;
            }
        }
        // 文件节点
        2 => {
            // 2 字节标志 + u64 orig_size + 24 字节 FILETIME + 4 字节属性 + 11 字节保留 + u64 stored_size
            if *cursor + 2 + 8 + 24 + 4 + 11 + 8 > data.len() {
                return Err(Cs2Error::Truncated(format!("{label}: EVB 文件节点截断")));
            }
            *cursor += 2;
            let orig_size = read_u64(data, *cursor)? as usize;
            *cursor += 8 + 24 + 4 + 11;
            let stored_size = read_u64(data, *cursor)? as usize;
            *cursor += 8;

            let offset = *data_cursor;
            let end = offset.checked_add(stored_size).ok_or_else(|| {
                Cs2Error::Truncated(format!("{label}: EVB 载荷偏移溢出"))
            })?;
            if end > data.len() {
                return Err(Cs2Error::Truncated(format!(
                    "{label}: EVB 文件 {name} 载荷越界 (off={offset}, sz={stored_size}, total={})",
                    data.len()
                )));
            }
            *data_cursor = end;

            let raw_path = if parent.is_empty() {
                name
            } else {
                format!("{parent}/{name}")
            };
            let key = normalize_vfs_path(&raw_path);
            out.push(EvbEntryMeta {
                raw_path,
                key,
                offset,
                orig_size,
                stored_size,
            });
        }
        other => {
            return Err(Cs2Error::InvalidFormat(format!(
                "{label}: 未知 EVB 节点类型 {other} (name={name})"
            )));
        }
    }
    Ok(())
}

fn read_utf16le_nul(data: &[u8], cursor: &mut usize) -> Result<String> {
    let mut units = Vec::new();
    loop {
        if *cursor + 2 > data.len() {
            return Err(Cs2Error::Truncated("EVB UTF-16LE 字符串未以 NUL 终止".into()));
        }
        let u = u16::from_le_bytes([data[*cursor], data[*cursor + 1]]);
        *cursor += 2;
        if u == 0 {
            break;
        }
        units.push(u);
    }
    Ok(String::from_utf16_lossy(&units))
}

#[inline]
fn read_u32(buf: &[u8], off: usize) -> Result<u32> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| Cs2Error::Truncated(format!("EVB 读取 u32 越界: off={off}")))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_u64(buf: &[u8], off: usize) -> Result<u64> {
    let s = buf
        .get(off..off + 8)
        .ok_or_else(|| Cs2Error::Truncated(format!("EVB 读取 u64 越界: off={off}")))?;
    Ok(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}
