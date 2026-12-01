//! 160 MB GPU 字节级纹理 LRU 缓存管理器（纯泛型内核 + 主线程特化）。
//!
//! 铁律契约：
//! 1. **160 MB 字节口径预算**：按 `pixel_w * pixel_h * 4` 估算 GPU 纹理显存占用；
//! 2. **活跃 Slot `ref_count > 0` 绝对禁止淘汰**：仅可淘汰 `ref_count == 0` 的最旧非活跃条目；
//! 3. **`non_lru == true` 超大 CG 离场即毁**：当超大 CG 的最后一个 Slot 释放导致 `ref_count == 0` 时，
//!    立即从缓存移除并销毁 GPU 纹理对象，绝不留存 LRU；
//! 4. **`purge_unused()`**：一键释放所有 `ref_count == 0` 的未引用纹理（供内存警告与视频起播前调用）。

use std::collections::{HashMap, VecDeque};

use cs2_core::stage::AtsPatchAnchor;

/// 默认 GPU 纹理缓存预算上限：160 MB（iPhone 8 Plus 3GB RAM 安全水位红线）。
pub const DEFAULT_GPU_LRU_BUDGET_BYTES: usize = 160 * 1024 * 1024;

/// 缓存纹理的几何元数据（不含 CPU RGBA 像素，上传即 `drop`）。
#[derive(Debug, Clone)]
pub struct CachedTextureMeta {
    pub logical_w: u32,
    pub logical_h: u32,
    pub pixel_w: u32,
    pub pixel_h: u32,
    pub bbox_x: i32,
    pub bbox_y: i32,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub base_x: i32,
    pub base_y: i32,
    pub pixel_scale: f32,
    pub non_lru: bool,
    pub ats_anchors: Vec<AtsPatchAnchor>,
}

struct CacheEntry<T> {
    handle: T,
    meta: CachedTextureMeta,
    gpu_bytes: usize,
    ref_count: usize,
}

/// 字节级 GPU 纹理 LRU（泛型设计便于无 Godot 进程单测全覆盖）。
pub struct GpuTextureLru<T: Clone> {
    budget_bytes: usize,
    total_bytes: usize,
    entries: HashMap<String, CacheEntry<T>>,
    lru_order: VecDeque<String>,
    /// 记录每个舞台 Slot（如 `"bg_0"` / `"cg_0"`）当前引用的资产键，便于精准增减 `ref_count`。
    slot_bindings: HashMap<String, String>,
}

impl<T: Clone> GpuTextureLru<T> {
    /// 以指定字节预算构造 GPU LRU。
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            budget_bytes,
            total_bytes: 0,
            entries: HashMap::new(),
            lru_order: VecDeque::new(),
            slot_bindings: HashMap::new(),
        }
    }

    /// 返回当前常驻 + 活跃纹理总 GPU 字节数估算。
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// 返回当前缓存条目数。
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// 返回指定资产键的当前引用计数。
    pub fn ref_count(&self, asset_key: &str) -> usize {
        self.entries
            .get(&asset_key.to_ascii_lowercase())
            .map(|e| e.ref_count)
            .unwrap_or(0)
    }

    /// 查询缓存命中并绑定到指定 `slot_key`（自动处理旧绑定释放与 `ref_count` 维护）。
    pub fn get_for_slot(
        &mut self,
        slot_key: &str,
        asset_key: &str,
    ) -> Option<(T, CachedTextureMeta)> {
        let norm_asset = asset_key.trim().to_ascii_lowercase();
        if !self.entries.contains_key(&norm_asset) {
            return None;
        }
        self.bind_slot_to_existing(slot_key, &norm_asset);
        self.touch_lru(&norm_asset);
        let e = self.entries.get(&norm_asset)?;
        Some((e.handle.clone(), e.meta.clone()))
    }

    /// 插入新上传的 GPU 纹理并绑定到指定 `slot_key`。
    pub fn insert_for_slot(
        &mut self,
        slot_key: &str,
        asset_key: &str,
        handle: T,
        meta: CachedTextureMeta,
    ) {
        let norm_asset = asset_key.trim().to_ascii_lowercase();
        // 先解除该 slot 旧绑定（若与新资产不同）
        self.release_slot(slot_key);

        let gpu_bytes = (meta.pixel_w as usize)
            .saturating_mul(meta.pixel_h as usize)
            .saturating_mul(4);

        if let Some(old) = self.entries.remove(&norm_asset) {
            self.total_bytes = self.total_bytes.saturating_sub(old.gpu_bytes);
            self.lru_order.retain(|k| k != &norm_asset);
        }

        // 先尝试按预算淘汰 `ref_count == 0` 的冷条目（活跃 `ref_count > 0` 绝不淘汰）
        self.evict_to_fit(gpu_bytes);

        // 统计其余仍绑定到同一资产键的活跃槽位数，杜绝双槽同资产覆写时破坏 ref_count
        let other_refs = self
            .slot_bindings
            .values()
            .filter(|v| v.as_str() == norm_asset)
            .count();

        self.entries.insert(
            norm_asset.clone(),
            CacheEntry {
                handle,
                meta,
                gpu_bytes,
                ref_count: other_refs + 1,
            },
        );
        self.total_bytes = self.total_bytes.saturating_add(gpu_bytes);
        self.lru_order.push_back(norm_asset.clone());
        self.slot_bindings
            .insert(slot_key.to_string(), norm_asset);
    }

    /// 释放全部活跃槽位绑定（用于 `start_new_game`/`start_script` 切局，杜绝跨局显存锚定泄漏）。
    /// `non_lru == true` 超大 CG 将立即销毁，常规纹理保留在冷 LRU 供复盘命中或被 `purge_unused()` 回收。
    pub fn release_all_slots(&mut self) {
        let keys: Vec<String> = self.slot_bindings.keys().cloned().collect();
        for k in keys {
            self.release_slot(&k);
        }
    }

    /// 返回当前仍绑定在 LRU 中的全部舞台槽位键列表。
    pub fn bound_slot_keys(&self) -> Vec<String> {
        self.slot_bindings.keys().cloned().collect()
    }

    /// 统计缓存 `entries` 表中资产键含指定前缀的真实驻留 GPU 纹理数量（用于严密验证 Non-LRU 纹理彻底销毁）。
    pub fn count_entries_with_prefix(&self, prefix: &str) -> usize {
        let p = prefix.to_ascii_lowercase();
        self.entries
            .keys()
            .filter(|k| k.starts_with(&p))
            .count()
    }

    /// 释放某个舞台 Slot 的纹理引用。
    /// 若该纹理是 `non_lru == true` 超大 CG 且引用归零，立即离场即毁！
    pub fn release_slot(&mut self, slot_key: &str) {
        let Some(old_asset) = self.slot_bindings.remove(slot_key) else {
            return;
        };
        let mut destroy_now = false;
        if let Some(entry) = self.entries.get_mut(&old_asset) {
            entry.ref_count = entry.ref_count.saturating_sub(1);
            if entry.ref_count == 0 && entry.meta.non_lru {
                destroy_now = true;
            }
        }
        if destroy_now {
            self.remove_entry(&old_asset);
        }
    }

    /// 主动清理所有 `ref_count == 0` 的未引用纹理（保留所有活跃舞台 Slot），返回释放字节数。
    pub fn purge_unused(&mut self) -> usize {
        let unused_keys: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.ref_count == 0)
            .map(|(k, _)| k.clone())
            .collect();
        let mut freed = 0usize;
        for k in unused_keys {
            freed += self.remove_entry(&k);
        }
        freed
    }

    /// 完全清空所有缓存与绑定（仅在重置/销毁 Runtime 时调用）。
    pub fn clear_all(&mut self) {
        self.entries.clear();
        self.lru_order.clear();
        self.slot_bindings.clear();
        self.total_bytes = 0;
    }

    fn bind_slot_to_existing(&mut self, slot_key: &str, norm_asset: &str) {
        if let Some(prev) = self.slot_bindings.get(slot_key) {
            if prev == norm_asset {
                return;
            }
        }
        self.release_slot(slot_key);
        if let Some(entry) = self.entries.get_mut(norm_asset) {
            entry.ref_count += 1;
            self.slot_bindings
                .insert(slot_key.to_string(), norm_asset.to_string());
        }
    }

    fn touch_lru(&mut self, norm_asset: &str) {
        self.lru_order.retain(|k| k != norm_asset);
        self.lru_order.push_back(norm_asset.to_string());
    }

    fn remove_entry(&mut self, key: &str) -> usize {
        self.lru_order.retain(|k| k != key);
        if let Some(e) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(e.gpu_bytes);
            e.gpu_bytes
        } else {
            0
        }
    }

    fn evict_to_fit(&mut self, incoming_bytes: usize) {
        if self.total_bytes.saturating_add(incoming_bytes) <= self.budget_bytes {
            return;
        }
        let mut cursor = 0usize;
        while self.total_bytes.saturating_add(incoming_bytes) > self.budget_bytes
            && cursor < self.lru_order.len()
        {
            let cand = self.lru_order[cursor].clone();
            let can_evict = self
                .entries
                .get(&cand)
                .map(|e| e.ref_count == 0)
                .unwrap_or(true);
            if can_evict {
                self.remove_entry(&cand);
            } else {
                // 活跃 Slot ref_count > 0 绝对禁淘汰，跳过检查下一个
                cursor += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_meta(w: u32, h: u32, non_lru: bool) -> CachedTextureMeta {
        CachedTextureMeta {
            logical_w: w,
            logical_h: h,
            pixel_w: w,
            pixel_h: h,
            bbox_x: 0,
            bbox_y: 0,
            anchor_x: 0,
            anchor_y: 0,
            base_x: 0,
            base_y: 0,
            pixel_scale: 1.0,
            non_lru,
            ats_anchors: Vec::new(),
        }
    }

    #[test]
    fn test_gpu_lru_active_protection_non_lru_destroy_and_purge() {
        // 设定 1000 字节小预算便于精确边界验证
        let mut lru: GpuTextureLru<u32> = GpuTextureLru::new(1000);
        // 插入 10x10 = 400B 活跃纹理 A，绑定 bg_0
        lru.insert_for_slot("bg_0", "bg01", 1, mock_meta(10, 10, false));
        // 插入 10x10 = 400B 纹理 B，绑定 cg_0 后立即释放（变为冷条目）
        lru.insert_for_slot("cg_0", "spr_b", 2, mock_meta(10, 10, false));
        lru.release_slot("cg_0");
        assert_eq!(lru.ref_count("bg01"), 1);
        assert_eq!(lru.ref_count("spr_b"), 0);
        assert_eq!(lru.total_bytes(), 800);

        // 再插入 10x10 = 400B 纹理 C：总计 1200 > 1000，应精准淘汰冷条目 spr_b，保护活跃 bg01
        lru.insert_for_slot("cg_0", "spr_c", 3, mock_meta(10, 10, false));
        assert_eq!(lru.ref_count("bg01"), 1);
        assert_eq!(lru.ref_count("spr_b"), 0);
        assert!(lru.get_for_slot("tmp", "spr_b").is_none());
        assert_eq!(lru.total_bytes(), 800);

        // 插入 non_lru 超大 CG（400B），离场释放后必须立即销毁不留存 LRU
        lru.insert_for_slot("eg_0", "huge_cg", 4, mock_meta(10, 10, true));
        assert_eq!(lru.ref_count("huge_cg"), 1);
        lru.release_slot("eg_0");
        assert_eq!(lru.ref_count("huge_cg"), 0);
        assert!(lru.get_for_slot("eg_0", "huge_cg").is_none());

        // 释放 cg_0 后调用 purge_unused，仅清理冷条目 spr_c，保留活跃 bg01
        lru.release_slot("cg_0");
        let freed = lru.purge_unused();
        assert_eq!(freed, 400);
        assert_eq!(lru.total_bytes(), 400);
        assert_eq!(lru.ref_count("bg01"), 1);

        // 双槽共享同一资产再覆写 insert_for_slot：ref_count 必须为 2 而非被覆写为 1
        lru.insert_for_slot("fg_0", "bg01", 10, mock_meta(10, 10, false));
        assert_eq!(lru.ref_count("bg01"), 2);
        lru.release_slot("fg_0");
        assert_eq!(lru.ref_count("bg01"), 1);

        // 切局 release_all_slots：活跃超大 CG 离场即毁，常规纹理归零后 purge_unused 彻底清空
        lru.insert_for_slot("eg_0", "huge_cg2", 11, mock_meta(10, 10, true));
        assert_eq!(lru.ref_count("huge_cg2"), 1);
        lru.release_all_slots();
        assert_eq!(lru.ref_count("huge_cg2"), 0);
        assert!(lru.get_for_slot("tmp", "huge_cg2").is_none());
        assert_eq!(lru.ref_count("bg01"), 0);
        let freed_all = lru.purge_unused();
        assert_eq!(freed_all, 400);
        assert_eq!(lru.total_bytes(), 0);
    }

    #[test]
    fn test_gpu_lru_high_frequency_churn_respects_budget_and_active_slots() {
        // 模拟 160MB 预算下高频切换 200 张 4MB 纹理（总上传 800MB），同时保持 2 个 4MB 活跃 Slot
        let budget = DEFAULT_GPU_LRU_BUDGET_BYTES;
        let mut lru: GpuTextureLru<u32> = GpuTextureLru::new(budget);
        // 1024x1024x4 = 4MB
        lru.insert_for_slot("bg_0", "pinned_bg", 1, mock_meta(1024, 1024, false));
        lru.insert_for_slot("cg_0", "pinned_cg", 2, mock_meta(1024, 1024, false));

        for i in 0..200u32 {
            let key = format!("churn_{i:03}");
            lru.insert_for_slot("cg_1", &key, i + 10, mock_meta(1024, 1024, false));
            assert!(
                lru.total_bytes() <= budget,
                "第 {i} 次高频切换后 GPU 字节 {} 超过 160MB 预算 {}",
                lru.total_bytes(),
                budget
            );
            assert_eq!(lru.ref_count("pinned_bg"), 1);
            assert_eq!(lru.ref_count("pinned_cg"), 1);
        }
    }
}
