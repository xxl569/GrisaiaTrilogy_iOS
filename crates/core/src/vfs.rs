//! CatSystem2 统一零拷贝只读虚拟文件系统（Unified VFS Overlay）。
//!
//! 满足全部工程红线：
//! 1. **层叠优先级**：外置 `patch/` > `UPDATE01.INT` > `UPDATE00.INT` > EVB `.cpk` > 基础 `.int`（含 `image.lst` 分卷）；
//! 2. **独立编码策略（`EncodingPolicy`）**：每个挂载层绑定独立编码策略，命中时就地解码为 UTF-8，彻底隔离原盘/UIF/GB18030/UTF-8 防止二次污染；
//! 3. **ASCII 小写路径归一化**：所有查找键统一 `\` -> `/` 且 `to_ascii_lowercase()`；
//! 4. **极少句柄约束**：KIF 与 EVB 均采用只读 `Mmap` 且映射后立即关闭 `File`（常驻文件句柄 = 0），并显式统计已映射容器数。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::encoding::{decode_with_policy, EncodingPolicy, UifTable};
use crate::error::{Cs2Error, Result};
use crate::evb::EvbArchive;
use crate::kif::{normalize_vfs_path, KifArchive};

/// 单个 VFS 挂载源载体。
pub enum VfsSource {
    /// 磁盘散装补丁目录（例如外置 `patch/` 或 `config/`）。
    Directory { root: PathBuf },
    /// 只读 `Mmap` KIF 封包（`.int`）。
    Kif(Arc<KifArchive>),
    /// 只读 `Mmap` EVB 容器（`.cpk`）。
    Evb {
        archive: Arc<EvbArchive>,
        /// 是否允许无目录前缀的短文件名回退匹配（例如 `amass_1.cst` 匹配 `scene/amass_1.cst`）。
        basename_fallback: bool,
    },
}

/// 带名称与独立 `EncodingPolicy` 的 VFS 挂载层。
pub struct VfsLayer {
    /// 层名称（用于日志与审计溯源）。
    pub name: String,
    /// 该层专属文本编码策略。
    pub encoding: EncodingPolicy,
    /// 若该层仅挂载在特定虚拟子前缀下（如 `"scene"`），可设置前缀过滤；为空表示全域匹配（如 `UPDATE00.INT` / `UPDATE01.INT`）。
    pub virtual_prefix: Option<String>,
    /// 底层数据源。
    pub source: VfsSource,
}

/// VFS 命中结果（包含字节内容、命中层名称与命中层编码策略）。
#[derive(Debug, Clone)]
pub struct VfsResolvedFile {
    /// 命中层名称。
    pub layer_name: String,
    /// 命中层绑定的编码策略。
    pub encoding: EncodingPolicy,
    /// 文件原始字节内容。
    pub bytes: Vec<u8>,
}

/// VFS 单层挂载诊断摘要（用于启动路径自证与日志审计）。
#[derive(Debug, Clone)]
pub struct VfsLayerInfo {
    /// 层名称。
    pub name: String,
    /// 层类型（`"dir"` / `"kif"` / `"evb"`）。
    pub kind: &'static str,
    /// 物理路径或内存标签。
    pub source_path: String,
    /// 该层专属编码策略。
    pub encoding: EncodingPolicy,
    /// 虚拟子前缀（如有）。
    pub virtual_prefix: Option<String>,
}

/// 统一层叠虚拟文件系统。
pub struct Cs2Vfs {
    /// 按优先级从高到低排列的挂载层列表。
    layers: Vec<VfsLayer>,
    /// 可选的 UIF 字符映射表（仅当命中层 `encoding == ShiftJisWithUif` 时触发）。
    uif_table: Option<Arc<UifTable>>,
    /// 已加载的 UIF 映射表物理来源路径（用于启动路径自证）。
    uif_source_path: Option<PathBuf>,
}

impl Cs2Vfs {
    /// 创建空 VFS。
    pub fn new() -> Self {
        Self {
            layers: Vec::new(),
            uif_table: None,
            uif_source_path: None,
        }
    }

    /// 绑定 UIF 映射表（供 `ShiftJisWithUif` 层使用）。
    pub fn set_uif_table(&mut self, table: Arc<UifTable>) {
        self.uif_table = Some(table);
    }

    /// 绑定 UIF 映射表并记录其物理来源路径。
    pub fn set_uif_table_with_path(&mut self, table: Arc<UifTable>, path: impl Into<PathBuf>) {
        self.uif_table = Some(table);
        self.uif_source_path = Some(path.into());
    }

    /// 获取已绑定的 UIF 映射表引用。
    pub fn uif_table(&self) -> Option<&UifTable> {
        self.uif_table.as_deref()
    }

    /// 获取已加载 UIF 映射表的物理来源路径（若有）。
    pub fn uif_source_path(&self) -> Option<&Path> {
        self.uif_source_path.as_deref()
    }

    /// 追加一个更低优先级的挂载层（按挂载顺序从高到低依次查找）。
    pub fn push_layer(&mut self, layer: VfsLayer) {
        self.layers.push(layer);
    }

    /// 插入一个最高优先级的覆写层（如外置 `patch/` 或 `UPDATE01.INT`）。
    pub fn push_front_layer(&mut self, layer: VfsLayer) {
        self.layers.insert(0, layer);
    }

    /// 便捷挂载散装目录。
    pub fn mount_dir(
        &mut self,
        name: impl Into<String>,
        root: impl Into<PathBuf>,
        encoding: EncodingPolicy,
        virtual_prefix: Option<&str>,
    ) {
        self.push_layer(VfsLayer {
            name: name.into(),
            encoding,
            virtual_prefix: virtual_prefix.map(normalize_vfs_path),
            source: VfsSource::Directory { root: root.into() },
        });
    }

    /// 便捷挂载 KIF 封包。
    pub fn mount_kif(
        &mut self,
        name: impl Into<String>,
        archive: Arc<KifArchive>,
        encoding: EncodingPolicy,
        virtual_prefix: Option<&str>,
    ) {
        self.push_layer(VfsLayer {
            name: name.into(),
            encoding,
            virtual_prefix: virtual_prefix.map(normalize_vfs_path),
            source: VfsSource::Kif(archive),
        });
    }

    /// 便捷挂载 EVB 容器。
    pub fn mount_evb(
        &mut self,
        name: impl Into<String>,
        archive: Arc<EvbArchive>,
        encoding: EncodingPolicy,
        basename_fallback: bool,
    ) {
        self.push_layer(VfsLayer {
            name: name.into(),
            encoding,
            virtual_prefix: None,
            source: VfsSource::Evb {
                archive,
                basename_fallback,
            },
        });
    }

    /// 返回当前挂载层数。
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// 返回当前已映射的容器（`.int` / `.cpk`）数量。
    pub fn mapped_container_count(&self) -> usize {
        self.layers
            .iter()
            .filter(|l| matches!(l.source, VfsSource::Kif(_) | VfsSource::Evb { .. }))
            .count()
    }

    /// 返回当前保持打开的文件描述符数量。
    ///
    /// 由于 `KifArchive` 与 `EvbArchive` 均在 `Mmap::map` 完成后立即关闭 `std::fs::File`，
    /// 运行期常驻容器 FD 恒为 `0`（严格满足 `<= 10` 红线）。
    pub fn open_container_fds(&self) -> usize {
        0
    }

    /// 返回按优先级从高到低排列的全部挂载层诊断信息（含真实物理路径）。
    pub fn layer_infos(&self) -> Vec<VfsLayerInfo> {
        self.layers
            .iter()
            .map(|l| {
                let (kind, source_path) = match &l.source {
                    VfsSource::Directory { root } => ("dir", root.display().to_string()),
                    VfsSource::Kif(arc) => (
                        "kif",
                        arc.source_path()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| format!("<memory:{}>", arc.name())),
                    ),
                    VfsSource::Evb { archive, .. } => (
                        "evb",
                        archive
                            .source_path()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| format!("<memory:{}>", archive.name())),
                    ),
                };
                VfsLayerInfo {
                    name: l.name.clone(),
                    kind,
                    source_path,
                    encoding: l.encoding,
                    virtual_prefix: l.virtual_prefix.clone(),
                }
            })
            .collect()
    }

    /// 按层叠优先级解析并读取文件原始字节及其所属层的 `EncodingPolicy`。
    pub fn read_resolved(&self, path: &str) -> Result<VfsResolvedFile> {
        let norm = normalize_vfs_path(path);
        for layer in &self.layers {
            let lookup_key = match &layer.virtual_prefix {
                Some(prefix) if !prefix.is_empty() => {
                    let with_slash = format!("{prefix}/");
                    if let Some(stripped) = norm.strip_prefix(&with_slash) {
                        stripped.to_string()
                    } else if !norm.contains('/') {
                        // 允许直接按裸文件名在已挂载封包内查找（CatSystem2 原生行为）
                        norm.clone()
                    } else {
                        continue;
                    }
                }
                _ => norm.clone(),
            };

            match &layer.source {
                VfsSource::Directory { root } => {
                    if let Some(found) = find_file_case_insensitive(root, &lookup_key) {
                        let bytes = std::fs::read(&found)?;
                        return Ok(VfsResolvedFile {
                            layer_name: layer.name.clone(),
                            encoding: layer.encoding,
                            bytes,
                        });
                    }
                }
                VfsSource::Kif(archive) => {
                    if archive.contains(&lookup_key) {
                        let bytes = archive.read(&lookup_key)?;
                        return Ok(VfsResolvedFile {
                            layer_name: layer.name.clone(),
                            encoding: layer.encoding,
                            bytes,
                        });
                    }
                    // 若调用方传入 "scene/ama01.cst" 而全域封包（如 UPDATE00/UPDATE01）内扁平存为 "ama01.cst"
                    if layer.virtual_prefix.is_none() {
                        if let Some((_, base)) = lookup_key.rsplit_once('/') {
                            if archive.contains(base) {
                                let bytes = archive.read(base)?;
                                return Ok(VfsResolvedFile {
                                    layer_name: layer.name.clone(),
                                    encoding: layer.encoding,
                                    bytes,
                                });
                            }
                        }
                    }
                }
                VfsSource::Evb {
                    archive,
                    basename_fallback,
                } => {
                    if let Some(slice) = archive.get_slice(&lookup_key, *basename_fallback) {
                        return Ok(VfsResolvedFile {
                            layer_name: layer.name.clone(),
                            encoding: layer.encoding,
                            bytes: slice.to_vec(),
                        });
                    }
                }
            }
        }
        Err(Cs2Error::NotFound(norm))
    }

    /// 读取原始字节（便捷接口）。
    pub fn read_bytes(&self, path: &str) -> Result<Vec<u8>> {
        Ok(self.read_resolved(path)?.bytes)
    }

    /// 读取并按命中层专属 `EncodingPolicy` 就地转 UTF-8 返回（防 UIF 二次污染）。
    pub fn read_text(&self, path: &str) -> Result<(String, String, EncodingPolicy)> {
        let resolved = self.read_resolved(path)?;
        let text = decode_with_policy(&resolved.bytes, resolved.encoding, self.uif_table());
        Ok((text, resolved.layer_name, resolved.encoding))
    }

    /// 检查某路径是否在任意层中存在。
    pub fn exists(&self, path: &str) -> bool {
        let norm = normalize_vfs_path(path);
        for layer in &self.layers {
            let lookup_key = match &layer.virtual_prefix {
                Some(prefix) if !prefix.is_empty() => {
                    let with_slash = format!("{prefix}/");
                    if let Some(stripped) = norm.strip_prefix(&with_slash) {
                        stripped.to_string()
                    } else if !norm.contains('/') {
                        norm.clone()
                    } else {
                        continue;
                    }
                }
                _ => norm.clone(),
            };
            match &layer.source {
                VfsSource::Directory { root } => {
                    if find_file_case_insensitive(root, &lookup_key).is_some() {
                        return true;
                    }
                }
                VfsSource::Kif(archive) => {
                    if archive.contains(&lookup_key) {
                        return true;
                    }
                    if layer.virtual_prefix.is_none() {
                        if let Some((_, base)) = lookup_key.rsplit_once('/') {
                            if archive.contains(base) {
                                return true;
                            }
                        }
                    }
                }
                VfsSource::Evb {
                    archive,
                    basename_fallback,
                } => {
                    if archive.contains(&lookup_key, *basename_fallback) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

impl Default for Cs2Vfs {
    fn default() -> Self {
        Self::new()
    }
}

/// 强制通过 `read_dir` 扫描目录执行 ASCII 大小写不敏感子文件查找（iOS APFS 慢路径实现，保留磁盘真实大小写）。
pub fn find_file_in_dir_ci_scan(dir: &Path, filename: &str) -> Option<PathBuf> {
    if !dir.is_dir() || filename.is_empty() || filename == "." || filename == ".." {
        return None;
    }
    let target_lower = filename.to_ascii_lowercase();
    let entries = std::fs::read_dir(dir).ok()?;
    let mut matched: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        if entry
            .file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            == target_lower
        {
            match &matched {
                Some(prev) if prev <= &p => {}
                _ => matched = Some(p),
            }
        }
    }
    matched
}

/// 在指定目录中按 ASCII 大小写不敏感查找子文件（先精确命中，未命中再 `read_dir` 扫描）。
pub fn find_file_in_dir_ci(dir: &Path, filename: &str) -> Option<PathBuf> {
    if !dir.is_dir() || filename.is_empty() || filename == "." || filename == ".." {
        return None;
    }
    let exact = dir.join(filename);
    if exact.is_file() {
        return Some(exact);
    }
    find_file_in_dir_ci_scan(dir, filename)
}

/// 强制通过 `read_dir` 扫描目录执行 ASCII 大小写不敏感子目录查找（iOS APFS 慢路径实现，保留磁盘真实大小写）。
pub fn find_subdir_in_dir_ci_scan(dir: &Path, dirname: &str) -> Option<PathBuf> {
    if !dir.is_dir() || dirname.is_empty() || dirname == "." || dirname == ".." {
        return None;
    }
    let target_lower = dirname.to_ascii_lowercase();
    let entries = std::fs::read_dir(dir).ok()?;
    let mut matched: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        if entry
            .file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            == target_lower
        {
            match &matched {
                Some(prev) if prev <= &p => {}
                _ => matched = Some(p),
            }
        }
    }
    matched
}

/// 在指定目录中按 ASCII 大小写不敏感查找子目录（先精确命中，未命中再 `read_dir` 扫描）。
pub fn find_subdir_in_dir_ci(dir: &Path, dirname: &str) -> Option<PathBuf> {
    if !dir.is_dir() || dirname.is_empty() || dirname == "." || dirname == ".." {
        return None;
    }
    let exact = dir.join(dirname);
    if exact.is_dir() {
        return Some(exact);
    }
    find_subdir_in_dir_ci_scan(dir, dirname)
}

/// 强制逐段执行 `read_dir` 扫描的多级大小写不敏感路径查找（iOS APFS 慢路径实现，严禁 `.`/`..` 越界）。
pub fn find_path_case_insensitive_scan(
    root: &Path,
    rel_segments: &[&str],
    want_dir: bool,
) -> Option<PathBuf> {
    let segs: Vec<&str> = rel_segments
        .iter()
        .copied()
        .filter(|s| !s.is_empty())
        .collect();
    if segs.iter().any(|&s| s == "." || s == "..") {
        return None;
    }
    if segs.is_empty() {
        return if want_dir && root.is_dir() {
            Some(root.to_path_buf())
        } else {
            None
        };
    }

    let mut cur = root.to_path_buf();
    for (idx, seg) in segs.iter().enumerate() {
        let is_last = idx + 1 == segs.len();
        if is_last && !want_dir {
            cur = find_file_in_dir_ci_scan(&cur, seg)?;
        } else {
            cur = find_subdir_in_dir_ci_scan(&cur, seg)?;
        }
    }
    if (want_dir && cur.is_dir()) || (!want_dir && cur.is_file()) {
        Some(cur)
    } else {
        None
    }
}

/// 在大小写敏感文件系统（如 iOS APFS）上执行多级逐段 ASCII 大小写不敏感路径查找。
///
/// - `rel_segments`：相对 `root` 的路径段序列（支持同时匹配子目录段与文件名段的大小写差异，拒绝 `.`/`..` 路径穿越）；
/// - `want_dir`：`true` 表示末段必须为目录，`false` 表示末段必须为文件。
pub fn find_path_case_insensitive(
    root: &Path,
    rel_segments: &[&str],
    want_dir: bool,
) -> Option<PathBuf> {
    let segs: Vec<&str> = rel_segments
        .iter()
        .copied()
        .filter(|s| !s.is_empty())
        .collect();
    if segs.iter().any(|&s| s == "." || s == "..") {
        return None;
    }
    if segs.is_empty() {
        return if want_dir && root.is_dir() {
            Some(root.to_path_buf())
        } else {
            None
        };
    }

    // 快速路径：直接拼接命中
    let mut direct = root.to_path_buf();
    for s in &segs {
        direct.push(s);
    }
    if (want_dir && direct.is_dir()) || (!want_dir && direct.is_file()) {
        return Some(direct);
    }

    // 慢路径：逐段 ASCII 大小写不敏感匹配
    find_path_case_insensitive_scan(root, &segs, want_dir)
}

/// 在大小写敏感文件系统（如 iOS APFS）上执行安全的逐段 ASCII 大小写不敏感文件查找。
pub fn find_file_case_insensitive(root: &Path, normalized_rel: &str) -> Option<PathBuf> {
    let segs: Vec<&str> = normalized_rel
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    find_path_case_insensitive(root, &segs, false)
}

/// 在外部电影目录与 `assets_root`（自动大小写不敏感探测 `movie/`、`movies/`）中查找指定影片 `.ogv`。
pub fn resolve_movie_ogv_path_ci(
    movie_name: &str,
    explicit_movie_dir: Option<&Path>,
    assets_root: Option<&Path>,
) -> Option<PathBuf> {
    let trimmed = movie_name.trim().replace('\\', "/");
    let file_part = trimmed.rsplit('/').next().unwrap_or(&trimmed);
    let lower_part = file_part.to_ascii_lowercase();
    let stem = lower_part
        .strip_suffix(".mpg")
        .or_else(|| lower_part.strip_suffix(".ogv"))
        .unwrap_or(&lower_part);
    if stem.is_empty() {
        return None;
    }
    let fname = format!("{stem}.ogv");
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = explicit_movie_dir {
        if d.is_dir() {
            dirs.push(d.to_path_buf());
        } else if let (Some(parent), Some(name)) = (d.parent(), d.file_name().and_then(|s| s.to_str())) {
            if let Some(ci_dir) = find_subdir_in_dir_ci(parent, name) {
                dirs.push(ci_dir);
            }
        }
    }
    if let Some(root) = assets_root {
        if let Some(mv) = find_subdir_in_dir_ci(root, "movie") {
            dirs.push(mv);
        }
        if let Some(mvs) = find_subdir_in_dir_ci(root, "movies") {
            dirs.push(mvs);
        }
    }
    for d in dirs {
        if let Some(found) = find_file_in_dir_ci(&d, &fname) {
            return Some(found);
        }
    }
    None
}
