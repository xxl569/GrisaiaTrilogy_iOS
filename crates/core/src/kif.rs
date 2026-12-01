//! CatSystem2 KIF (`.int`) 零拷贝只读封包解析器。
//!
//! 特性：
//! - 基于 `memmap2::Mmap` 严格只读映射，映射完成后立即关闭 `std::fs::File` 句柄（常驻 FD = 0）；
//! - 自动识别加密 KIF（首项为 `__key__.dat`）与明文 KIF（如 `UPDATE01.INT`、第三部中文 `scene.int`）；
//! - 支持第三部 `image.lst` 多卷拼接挂载；
//! - 目录键强制 ASCII 小写且 `\` 归一为 `/`。

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use memmap2::Mmap;

use crate::crypto::{decrypt_kif_filename, Blowfish, Mt19937_1999};
use crate::error::{Cs2Error, Result};

/// 归一化 VFS 内部路径键：反斜杠转正斜杠、去除前导 `./` 与 `/`，并转为 ASCII 小写。
pub fn normalize_vfs_path(path: &str) -> String {
    let mut s = path.trim().replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    while let Some(rest) = s.strip_prefix('/') {
        s = rest.to_string();
    }
    s.to_ascii_lowercase()
}

/// 单个 KIF 目录项元数据。
#[derive(Debug, Clone)]
pub struct KifEntryMeta {
    /// 原始解码文件名（保留原大小写供调试展示）。
    pub raw_name: String,
    /// 归一化后的 ASCII 小写键。
    pub key: String,
    /// 载荷在封包内的字节偏移。
    pub offset: usize,
    /// 载荷字节长度。
    pub length: usize,
}

/// 底层存储载体（既支持文件只读 `Mmap`，也支持内存测试缓冲区）。
enum KifBacking {
    Mmap(Mmap),
    Memory(Vec<u8>),
}

impl KifBacking {
    #[inline]
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Mmap(m) => m,
            Self::Memory(v) => v,
        }
    }
}

/// 单个 `.int` KIF 只读封包实例（线程安全 `Send + Sync`）。
pub struct KifArchive {
    name: String,
    source_path: Option<PathBuf>,
    backing: KifBacking,
    encrypted: bool,
    blowfish: Option<Blowfish>,
    entries: Vec<KifEntryMeta>,
    index: HashMap<String, usize>,
}

impl KifArchive {
    /// 以严格只读 `Mmap` 方式打开磁盘 `.int` 封包（映射完成后立即释放文件描述符）。
    ///
    /// - 若封包已加密且未传入 `vhash`，仍可解密载荷偏移与正文，文件名将保持原始混淆名；
    /// - 传入 `Some(vhash)` 时同步反混淆全部 52 字母表文件名。
    pub fn open(path: &Path, vhash: Option<u32>) -> Result<Self> {
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        if metadata.len() == 0 {
            return Err(Cs2Error::Truncated(format!(
                "KIF 封包为空文件 (0 B): {}",
                path.display()
            )));
        }
        // SAFETY: 原版游戏封包遵循只读红线，在进程运行期不会被外部修改。
        let mmap = unsafe { Mmap::map(&file)? };
        drop(file);
        let label = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self::from_backing(label, Some(path.to_path_buf()), KifBacking::Mmap(mmap), vhash)
    }

    /// 从内存字节缓冲区挂载 KIF 封包（供单元测试与合成封包验证使用）。
    pub fn from_bytes(label: impl Into<String>, bytes: Vec<u8>, vhash: Option<u32>) -> Result<Self> {
        Self::from_backing(label.into(), None, KifBacking::Memory(bytes), vhash)
    }

    fn from_backing(
        name: String,
        source_path: Option<PathBuf>,
        backing: KifBacking,
        vhash: Option<u32>,
    ) -> Result<Self> {
        let data = backing.as_bytes();
        if data.len() < 8 {
            return Err(Cs2Error::Truncated(format!("{name}: KIF 头部不足 8 字节")));
        }
        if &data[0..4] != b"KIF\0" {
            return Err(Cs2Error::InvalidMagic {
                expected: "KIF\\0".into(),
                actual: format!("{:?}", &data[0..4]),
            });
        }
        let count = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let toc_end = 8usize
            .checked_add(count.saturating_mul(72))
            .ok_or_else(|| Cs2Error::Truncated(format!("{name}: 目录项数量溢出")))?;
        if toc_end > data.len() {
            return Err(Cs2Error::Truncated(format!(
                "{name}: 目录表越界 (count={count}, len={})",
                data.len()
            )));
        }

        let mut encrypted = false;
        let mut blowfish = None;
        let mut start_idx = 0usize;

        if count > 0 {
            let first_name_raw = trim_nul(&data[8..72]);
            if first_name_raw == b"__key__.dat" {
                encrypted = true;
                let seed = u32::from_le_bytes([data[76], data[77], data[78], data[79]]);
                let file_key = Mt19937_1999::first_u32(seed);
                blowfish = Some(Blowfish::new(&file_key.to_le_bytes())?);
                start_idx = 1;
            }
        }

        let cap = count.saturating_sub(start_idx);
        let mut entries = Vec::with_capacity(cap);
        let mut index = HashMap::with_capacity(cap);

        for i in start_idx..count {
            let off = 8 + i * 72;
            let raw_name_bytes = trim_nul(&data[off..off + 64]);
            let raw_offset = u32::from_le_bytes([
                data[off + 64],
                data[off + 65],
                data[off + 66],
                data[off + 67],
            ]);
            let raw_length = u32::from_le_bytes([
                data[off + 68],
                data[off + 69],
                data[off + 70],
                data[off + 71],
            ]);

            let (raw_name, offset, length) = if encrypted {
                let bf = blowfish.as_ref().expect("加密 KIF 必定已初始化 Blowfish");
                let (dec_off, dec_len) = bf.decrypt_block(raw_offset.wrapping_add(i as u32), raw_length);
                let decoded_name = match vhash {
                    Some(vh) => decrypt_kif_filename(raw_name_bytes, vh, i as u32),
                    None => crate::encoding::decode_cp932(raw_name_bytes),
                };
                (decoded_name, dec_off as usize, dec_len as usize)
            } else {
                (
                    crate::encoding::decode_cp932(raw_name_bytes),
                    raw_offset as usize,
                    raw_length as usize,
                )
            };

            let end = offset.checked_add(length).ok_or_else(|| {
                Cs2Error::Truncated(format!("{name}: 项 {raw_name} 偏移+长度溢出"))
            })?;
            if end > data.len() {
                return Err(Cs2Error::Truncated(format!(
                    "{name}: 项 {raw_name} 越界 (off={offset}, len={length}, file_len={})",
                    data.len()
                )));
            }

            let key = normalize_vfs_path(&raw_name);
            let idx = entries.len();
            entries.push(KifEntryMeta {
                raw_name,
                key: key.clone(),
                offset,
                length,
            });
            index.insert(key, idx);
        }

        Ok(Self {
            name,
            source_path,
            backing,
            encrypted,
            blowfish,
            entries,
            index,
        })
    }

    /// 封包名称。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 磁盘物理路径（仅 `KifArchive::open` 方式打开时存在）。
    pub fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }

    /// 是否为加密 KIF 封包。
    pub fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    /// 目录项总数（不含 `__key__.dat`）。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 封包是否为空。
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 返回全部目录项元数据切片。
    pub fn entries(&self) -> &[KifEntryMeta] {
        &self.entries
    }

    /// 检查封包内是否包含指定路径（大小写与斜杠不敏感）。
    pub fn contains(&self, path: &str) -> bool {
        self.index.contains_key(&normalize_vfs_path(path))
    }

    /// 读取并按需解密指定目录项的完整字节内容。
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let key = normalize_vfs_path(path);
        let &idx = self
            .index
            .get(&key)
            .ok_or_else(|| Cs2Error::NotFound(format!("{}: {path}", self.name)))?;
        self.read_by_index(idx)
    }

    /// 按目录数组索引读取载荷（多线程全量扫雷快速路径）。
    pub fn read_by_index(&self, idx: usize) -> Result<Vec<u8>> {
        let meta = self
            .entries
            .get(idx)
            .ok_or_else(|| Cs2Error::NotFound(format!("{}: index {idx}", self.name)))?;
        let slice = &self.backing.as_bytes()[meta.offset..meta.offset + meta.length];
        if let Some(bf) = &self.blowfish {
            let mut buf = slice.to_vec();
            bf.decrypt_le_in_place(&mut buf);
            Ok(buf)
        } else {
            Ok(slice.to_vec())
        }
    }

    /// 对明文 KIF 封包提供零拷贝借用切片；加密 KIF 返回 `None`。
    pub fn read_zero_copy(&self, path: &str) -> Option<&[u8]> {
        if self.encrypted {
            return None;
        }
        let key = normalize_vfs_path(path);
        let &idx = self.index.get(&key)?;
        let meta = &self.entries[idx];
        Some(&self.backing.as_bytes()[meta.offset..meta.offset + meta.length])
    }
}

/// 解析第三部 `image.lst` 分卷清单，返回同目录下解析出的真实 `.int` 路径列表。
///
/// 实测第三部 `image.lst` 内容为：
/// ```text
/// image00/image00.int
/// image01/image01.int
/// ```
/// 实际文件既可能位于根目录 `image00.int`（扁平部署），也可能位于子目录 `image00/image00.int`，
/// 本函数自动兼容两种落盘方式。
pub fn parse_int_list(lst_path: &Path) -> Result<Vec<PathBuf>> {
    let base_dir = lst_path.parent().unwrap_or_else(|| Path::new("."));
    let text = std::fs::read_to_string(lst_path)?;
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        let normalized = trimmed.replace('\\', "/");
        if let Some(found) = crate::vfs::find_file_case_insensitive(base_dir, &normalized) {
            out.push(found);
            continue;
        }
        if let Some(file_name) = Path::new(&normalized).file_name().and_then(|s| s.to_str()) {
            if let Some(flat) = crate::vfs::find_file_in_dir_ci(base_dir, file_name) {
                out.push(flat);
                continue;
            }
        }
        return Err(Cs2Error::NotFound(format!(
            "分卷清单 {} 中引用的封包不存在: {trimmed}",
            lst_path.display()
        )));
    }
    Ok(out)
}

/// 批量打开 `image.lst` 引用的全部分卷 KIF。
pub fn open_kif_list(lst_path: &Path, vhash: Option<u32>) -> Result<Vec<Arc<KifArchive>>> {
    let paths = parse_int_list(lst_path)?;
    let mut archives = Vec::with_capacity(paths.len());
    for p in paths {
        archives.push(Arc::new(KifArchive::open(&p, vhash)?));
    }
    Ok(archives)
}

#[inline]
fn trim_nul(bytes: &[u8]) -> &[u8] {
    match bytes.iter().position(|&b| b == 0) {
        Some(pos) => &bytes[..pos],
        None => bytes,
    }
}
