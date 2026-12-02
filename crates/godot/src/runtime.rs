//! Godot 4.3 单一真相源运行时节点 `Cs2Runtime`（No Double State）。
//!
//! 架构红线：
//! 1. **读写路径完全外部注入**：`init_engine(profile_id, assets_root_dir, user_save_dir)` 零硬编码盘符；
//! 2. **全入口 Panic 防火墙 + `runtime_error` 信号**：所有 `#[func]` 统一包裹 `std::panic::catch_unwind(AssertUnwindSafe(...))`；
//! 3. **主线程上传即 `drop(rgba)` + 160MB GPU LRU + `non_lru` 离场即毁 + `purge_unused_textures()`**；
//! 4. **1~2 条纯 Rust 后台预取线程**：仅持有 `Arc<Cs2Vfs>`，Wait 点前瞻预解码，严禁触碰 `godot::*` 对象；
//! 5. **优雅释放**：`exit_tree` 主动释放全部 `Gd<ImageTexture>` 与后台线程，确保 0 RID 泄漏。

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cs2_core::audio::AudioDelta;
use cs2_core::profile::{
    compute_g3_progress, mount_game_vfs, resolve_g3_title_bg_entry, GameId, GameMountConfig,
    GameProfile, G3_CG_TABS, G3_DAVE_EPISODES, G3_OMAKE_SYSVOICE_EXPORT_KEYS, G3_START_CHAPTERS,
    G3_SYSVOICE_CHARS, G3_SYSVOICE_EVENTS,
};
use cs2_core::richtext::{TextAlign, TextSpan};
use cs2_core::save::{GlobalState, SaveManager, SaveSlotId};
use cs2_core::stage::{
    compose_sprite_from_vfs, decode_cg_fullscreen_rgba, decode_cg_thumbnail_rgba,
    decode_hg3_entries_metadata, decode_hg3_entry_rgba, ColorMode,
    ComposedSprite, LayerKey, LayerSlotState, SlotMotionKind, StageCommitDelta, UiEntryRgba,
};
use cs2_core::text_fix::TextFixOverlay;
use cs2_core::vfs::{find_subdir_in_dir_ci, resolve_movie_ogv_path_ci, Cs2Vfs};
use cs2_core::vm::{CatSceneVm, EyecatchDelta, VmRunState, VmTickDelta};
use godot::classes::{image::Format, AudioStreamOggVorbis, INode, Image, ImageTexture, Node};
use godot::prelude::*;

use crate::prefetch::PrefetchWorker;
use crate::tex_cache::{CachedTextureMeta, GpuTextureLru, DEFAULT_GPU_LRU_BUDGET_BYTES};

#[derive(Clone)]
struct UiTexMeta {
    entry_id: u32,
    width: u32,
    height: u32,
    offset_x: i32,
    offset_y: i32,
    canvas_w: u32,
    canvas_h: u32,
}

struct EngineCore {
    profile: GameProfile,
    vfs: Arc<Cs2Vfs>,
    vm: CatSceneVm,
    save_mgr: SaveManager,
    prefetch: PrefetchWorker,
}

/// 灰色三部曲唯一真相源 Godot 运行时节点。
#[derive(GodotClass)]
#[class(base=Node)]
pub struct Cs2Runtime {
    base: Base<Node>,
    core: Option<EngineCore>,
    tex_lru: GpuTextureLru<Gd<ImageTexture>>,
    ui_tex_cache: HashMap<String, (Gd<ImageTexture>, UiTexMeta)>,
    wipe_mask_cache: HashMap<String, (Gd<ImageTexture>, usize)>,
    assets_root_dir: Option<PathBuf>,
    movie_ogv_dir: Option<PathBuf>,
    embedded_text_fix_json: Option<String>,
    text_fix_source: String,
    text_fix_is_external: bool,
    last_error: String,
}

#[godot_api]
impl INode for Cs2Runtime {
    fn init(base: Base<Node>) -> Self {
        Self {
            base,
            core: None,
            tex_lru: GpuTextureLru::new(DEFAULT_GPU_LRU_BUDGET_BYTES),
            ui_tex_cache: HashMap::new(),
            wipe_mask_cache: HashMap::new(),
            assets_root_dir: None,
            movie_ogv_dir: None,
            embedded_text_fix_json: None,
            text_fix_source: "none".to_string(),
            text_fix_is_external: false,
            last_error: String::new(),
        }
    }

    fn exit_tree(&mut self) {
        // 退出场景树时主动清空全部 GPU Texture 引用并停掉后台预取线程，保证 0 RID 泄漏
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref core) = self.core {
                let _ = core.save_mgr.save_global_state(&core.vm.global_state);
            }
            self.tex_lru.clear_all();
            self.ui_tex_cache.clear();
            self.wipe_mask_cache.clear();
            self.core = None;
        }));
    }
}

#[godot_api]
impl Cs2Runtime {
    /// 运行期错误或 Panic 拦截信号（表现层可绑定弹出友好提示或日志落盘）。
    #[signal]
    fn runtime_error(code: GString, message: GString);

    /// 标准外部注入初始化入口（平铺 BYOA 目录形态，零硬编码路径）。
    ///
    /// - `profile_id`: `"grisaia1"` / `"grisaia2"` / `"grisaia3"`
    /// - `assets_root_dir`: 只读游戏资产目录（含 `.int` / `UPDATE01.INT` / `uif_config.json` 等）
    /// - `user_save_dir`: 可写存档目录（如 `user://saves/grisaia1` 转换后的绝对路径）
    #[func]
    pub fn init_engine(
        &mut self,
        profile_id: GString,
        assets_root_dir: GString,
        user_save_dir: GString,
    ) -> bool {
        self.init_engine_with_patches(
            profile_id,
            assets_root_dir,
            GString::new(),
            GString::new(),
            user_save_dir,
        )
    }

    /// 注入来自 `res://patch/<profile>/text_fix.json` 的内存 JSON 字符串（兼容 iOS `.pck`，零磁盘落盘）。
    ///
    /// 优先级保证：外置 `assets_dir/patch/<profile>/text_fix.json` 与 `assets_dir/patch/text_fix.json`
    /// 永远优先于此内嵌 JSON，仅当外置文件均不存在时回退使用此内存 JSON。
    #[func]
    pub fn set_embedded_text_fix_json(&mut self, json_str: GString) -> bool {
        let raw = json_str.to_string();
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
            if raw.trim().is_empty() {
                self.embedded_text_fix_json = None;
                if let Some(ref mut core) = self.core {
                    if !self.text_fix_is_external {
                        core.vm.set_text_fix(None);
                        self.text_fix_source = "none".to_string();
                    }
                }
                return Ok(());
            }
            let parsed = TextFixOverlay::from_json_str(&raw)
                .map_err(|e| format!("解析内嵌 text_fix JSON 失败: {e}"))?;
            let count = parsed.total_entries();
            self.embedded_text_fix_json = Some(raw);
            if let Some(ref mut core) = self.core {
                if !self.text_fix_is_external {
                    let src = format!(
                        "embedded:res://patch/{}/text_fix.json(memory)",
                        core.profile.game_id.as_str()
                    );
                    core.vm.set_text_fix(Some(Arc::new(parsed)));
                    self.text_fix_source = src.clone();
                    godot_print!("[VFS_BOOT] text_fix={src} entries={count}");
                }
            }
            Ok(())
        }));
        match res {
            Ok(Ok(())) => true,
            Ok(Err(msg)) => {
                self.emit_error("TEXT_FIX_JSON", &msg);
                false
            }
            Err(_) => {
                self.emit_error("PANIC", "set_embedded_text_fix_json 发生 Panic 已被拦截");
                false
            }
        }
    }

    /// 扩展外部注入初始化入口（支持分离挂载独立汉化补丁包目录与外置 `text_fix.json` 路径）。
    #[func]
    pub fn init_engine_with_patches(
        &mut self,
        profile_id: GString,
        assets_root_dir: GString,
        patch_bundle_dir: GString,
        text_fix_path: GString,
        user_save_dir: GString,
    ) -> bool {
        let p_id = profile_id.to_string();
        let root_s = assets_root_dir.to_string();
        let patch_s = patch_bundle_dir.to_string();
        let fix_s = text_fix_path.to_string();
        let save_s = user_save_dir.to_string();

        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
            self.tex_lru.clear_all();
            self.ui_tex_cache.clear();
            self.wipe_mask_cache.clear();
            self.movie_ogv_dir = None;
            self.text_fix_source = "none".to_string();
            self.text_fix_is_external = false;
            self.core = None;

            let game_id = GameId::from_str_id(&p_id)
                .ok_or_else(|| format!("非法 profile_id: {p_id}"))?;
            let profile = game_id.profile();
            let root_path = PathBuf::from(&root_s);
            if !root_path.is_dir() {
                return Err(format!("资产目录不存在: {root_s}"));
            }
            self.assets_root_dir = Some(root_path.clone());

            let patch_dir = if patch_s.trim().is_empty() {
                None
            } else {
                let pb = PathBuf::from(&patch_s);
                pb.is_dir().then_some(pb)
            };

            // iOS APFS 大小写不敏感匹配 patch/ 子目录
            let outer_patch_dir = find_subdir_in_dir_ci(&root_path, "patch");

            let cfg = GameMountConfig {
                game_id,
                game_root: root_path.clone(),
                exe_path: None,
                v_code2_override: None,
                patch_bundle_dir: patch_dir.clone(),
                outer_patch_dir,
                mount_audio_archives: true,
            };
            let (vfs, _) =
                mount_game_vfs(&cfg).map_err(|e| format!("VFS 挂载失败: {e}"))?;
            let vfs = Arc::new(vfs);

            // 严格优先级加载 text_fix.json：
            // 1. 显式外部路径 -> 2. assets_dir/patch/<profile>/text_fix.json (CI)
            // -> 3. assets_dir/patch/text_fix.json (CI) -> 4. 内存直传 embedded_text_fix_json
            let explicit_fix_path = if fix_s.trim().is_empty() {
                None
            } else {
                Some(PathBuf::from(fix_s.trim()))
            };
            let (text_fix_opt, text_fix_src) = TextFixOverlay::resolve_with_priority(
                &root_path,
                game_id.as_str(),
                explicit_fix_path.as_deref(),
                self.embedded_text_fix_json.as_deref(),
            )
            .map_err(|e| format!("加载 text_fix.json 失败: {e}"))?;
            let text_fix_count = text_fix_opt.as_ref().map(|t| t.total_entries()).unwrap_or(0);
            self.text_fix_is_external =
                text_fix_src.starts_with("explicit:") || text_fix_src.starts_with("external:");
            self.text_fix_source = text_fix_src.clone();
            let text_fix = text_fix_opt.map(Arc::new);

            let save_mgr = SaveManager::new(PathBuf::from(&save_s), profile)
                .map_err(|e| format!("初始化存档目录失败: {e}"))?;
            let gs = save_mgr
                .load_global_state()
                .unwrap_or_else(|_| GlobalState::new(game_id));

            let vm = CatSceneVm::new(profile, Arc::clone(&vfs), text_fix, gs);
            let prefetch = PrefetchWorker::spawn(Arc::clone(&vfs), profile, 2);

            // 启动路径自证日志：完整输出每层 VFS 真实物理路径、UIF、movie 目录与 text_fix 来源
            let patch_bundle_desc = patch_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "none".to_string());
            let uif_desc = vfs
                .uif_source_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "none".to_string());
            let auto_movie_dir = find_subdir_in_dir_ci(&root_path, "movie")
                .or_else(|| find_subdir_in_dir_ci(&root_path, "movies"));
            let movie_dir_desc = auto_movie_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "none".to_string());

            godot_print!(
                "[VFS_BOOT] profile={} assets_root={} patch_bundle={} save_dir={}",
                game_id.as_str(),
                root_path.display(),
                patch_bundle_desc,
                save_s
            );
            godot_print!(
                "[VFS_BOOT] uif_table={} layers={} mapped_containers={} open_fds={}",
                uif_desc,
                vfs.layer_count(),
                vfs.mapped_container_count(),
                vfs.open_container_fds()
            );
            for (idx, info) in vfs.layer_infos().iter().enumerate() {
                let pfx = info.virtual_prefix.as_deref().unwrap_or("*");
                godot_print!(
                    "[VFS_LAYER] #{idx:02} name={} kind={} enc={:?} prefix={} path={}",
                    info.name,
                    info.kind,
                    info.encoding,
                    pfx,
                    info.source_path
                );
            }
            godot_print!("[VFS_BOOT] movie_dir={movie_dir_desc}");
            godot_print!("[VFS_BOOT] text_fix={text_fix_src} entries={text_fix_count}");

            self.core = Some(EngineCore {
                profile,
                vfs,
                vm,
                save_mgr,
                prefetch,
            });
            Ok(())
        }));

        match res {
            Ok(Ok(())) => true,
            Ok(Err(msg)) => {
                self.emit_error("INIT_FAILED", &msg);
                false
            }
            Err(_) => {
                self.emit_error("PANIC", "init_engine 发生未预期 Panic 已被防火墙拦截");
                false
            }
        }
    }

    /// 返回当前 VFS 挂载路径自证诊断字典（供自动化验证断言单目录零外部依赖）。
    #[func]
    pub fn get_mount_diagnostics(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            d.set(
                "assets_root",
                self.assets_root_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            );
            let effective_movie = self.movie_ogv_dir.clone().or_else(|| {
                self.assets_root_dir.as_ref().and_then(|r| {
                    find_subdir_in_dir_ci(r, "movie")
                        .or_else(|| find_subdir_in_dir_ci(r, "movies"))
                })
            });
            d.set(
                "movie_dir",
                effective_movie
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            );
            d.set("text_fix_source", self.text_fix_source.as_str());
            let mut layers_arr = Array::<Dictionary>::new();
            if let Some(ref core) = self.core {
                d.set(
                    "uif_path",
                    core.vfs
                        .uif_source_path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                );
                d.set("text_fix_entries", core.vm.text_fix_entries_count() as i64);
                d.set("mapped_containers", core.vfs.mapped_container_count() as i64);
                d.set("open_fds", core.vfs.open_container_fds() as i64);
                for info in core.vfs.layer_infos() {
                    let mut item = Dictionary::new();
                    item.set("name", info.name.as_str());
                    item.set("kind", info.kind);
                    item.set("path", info.source_path.as_str());
                    item.set("prefix", info.virtual_prefix.as_deref().unwrap_or("*"));
                    layers_arr.push(&item);
                }
            }
            d.set("layers", layers_arr.to_variant());
            d
        }))
        .unwrap_or_default()
    }

    /// 获取最近一次错误信息。
    #[func]
    pub fn get_last_error(&self) -> GString {
        catch_unwind(AssertUnwindSafe(|| GString::from(self.last_error.as_str())))
            .unwrap_or_default()
    }

    /// 返回当前逻辑画布分辨率 `{width, height}`。
    #[func]
    pub fn get_logical_resolution(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let (w, h) = self
                .core
                .as_ref()
                .map(|c| (c.profile.screen_width, c.profile.screen_height))
                .unwrap_or((1024, 576));
            d.set("width", w as i64);
            d.set("height", h as i64);
            d
        }))
        .unwrap_or_default()
    }

    /// 从默认入口脚本开启新局，返回首帧增量 Delta。
    #[func]
    pub fn start_new_game(&mut self) -> Dictionary {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.tex_lru.release_all_slots();
        }));
        self.run_vm_op("START_NEW_GAME", |core| core.vm.start_new_game())
    }

    /// 从指定脚本启动（可用于调试断点直跳或回想模式）。
    #[func]
    pub fn start_script(&mut self, script_name: GString) -> Dictionary {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.tex_lru.release_all_slots();
        }));
        let name = script_name.to_string();
        self.run_vm_op("START_SCRIPT", move |core| core.vm.start_script(&name))
    }

    /// `> Next` 跳至下一分支选项（Instant Commit 净舞台 Diff + 音频同步）。
    #[func]
    pub fn jump_to_next_choice(&mut self) -> Dictionary {
        self.run_vm_op("JUMP_NEXT_CHOICE", |core| core.vm.jump_to_next_choice())
    }

    /// 注入外部 `.ogv` 过场视频目录（如 BYOA `<root>/movie` 或本地转码输出目录）。
    #[func]
    pub fn set_movie_ogv_dir(&mut self, dir_path: GString) {
        let s = dir_path.to_string();
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                self.movie_ogv_dir = None;
            } else {
                let pb = PathBuf::from(trimmed);
                godot_print!("[VFS_BOOT] movie_dir_override={}", pb.display());
                self.movie_ogv_dir = Some(pb);
            }
        }));
    }

    /// 解析影片名到外部 `.ogv` 文件绝对路径（支持 iOS APFS 大小写不敏感目录/文件名匹配）；缺失时返回空串。
    #[func]
    pub fn resolve_movie_ogv_path(&self, movie_name: GString) -> GString {
        let raw = movie_name.to_string();
        catch_unwind(AssertUnwindSafe(|| {
            match resolve_movie_ogv_path_ci(
                &raw,
                self.movie_ogv_dir.as_deref(),
                self.assets_root_dir.as_deref(),
            ) {
                Some(p) => GString::from(p.to_string_lossy().as_ref()),
                None => GString::new(),
            }
        }))
        .unwrap_or_default()
    }

    /// 快速存档（循环写入 `QL` 槽位 `0..7` 并更新 `last_saved_slot`；回想沙箱下后端强制拦截）。
    #[func]
    pub fn quick_save(&mut self) -> bool {
        self.quick_save_with_thumb(PackedByteArray::new())
    }

    /// 带缩略图快速存档（回想沙箱下强制拒绝且不刷 ERROR 日志）。
    #[func]
    pub fn quick_save_with_thumb(&mut self, thumb_jpeg: PackedByteArray) -> bool {
        let thumb_vec: Vec<u8> = thumb_jpeg.as_slice().to_vec();
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<bool, String> {
            let core = self
                .core
                .as_mut()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            if core.vm.is_save_blocked() {
                return Ok(false);
            }
            let max_slots = (core.profile.slots_per_page as u8).max(1);
            let idx = core.vm.global_state.next_quick_index % max_slots;
            let slot_id = SaveSlotId::Quick { slot: idx };
            let data = core.vm.export_save_data(slot_id.key());
            core.vm.global_state.next_quick_index = (idx + 1) % max_slots;
            let thumb_opt = (!thumb_vec.is_empty()).then_some(thumb_vec.as_slice());
            core.save_mgr
                .save_slot_with_thumbnail(slot_id, &data, thumb_opt, &mut core.vm.global_state)
                .map_err(|e| e.to_string())?;
            Ok(true)
        }));
        match res {
            Ok(Ok(true)) => true,
            Ok(Ok(false)) => {
                self.last_error = "[RECOLLECTION_SAVE_BLOCKED] 回想模式下禁止快速存档".to_string();
                false
            }
            Ok(Err(e)) => {
                self.emit_error("QUICK_SAVE", &e);
                false
            }
            Err(_) => {
                self.emit_error("PANIC", "quick_save 发生 Panic 已被拦截");
                false
            }
        }
    }

    /// 显式写入 Auto 槽位（带缩略图；回想沙箱下后端强制拦截）。
    #[func]
    pub fn auto_save_with_thumb(&mut self, thumb_jpeg: PackedByteArray) -> bool {
        let thumb_vec: Vec<u8> = thumb_jpeg.as_slice().to_vec();
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<bool, String> {
            let core = self
                .core
                .as_mut()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            if core.vm.is_save_blocked() {
                return Ok(false);
            }
            let max_slots = (core.profile.slots_per_page as u8).max(1);
            let idx = core.vm.global_state.next_auto_index % max_slots;
            let slot_id = SaveSlotId::Auto { slot: idx };
            let data = core.vm.export_save_data(slot_id.key());
            core.vm.global_state.next_auto_index = (idx + 1) % max_slots;
            let thumb_opt = (!thumb_vec.is_empty()).then_some(thumb_vec.as_slice());
            core.save_mgr
                .save_slot_with_thumbnail(slot_id, &data, thumb_opt, &mut core.vm.global_state)
                .map_err(|e| e.to_string())?;
            Ok(true)
        }));
        match res {
            Ok(Ok(true)) => true,
            Ok(Ok(false)) => {
                self.last_error = "[RECOLLECTION_SAVE_BLOCKED] 回想模式下禁止自动存档".to_string();
                false
            }
            Ok(Err(e)) => {
                self.emit_error("AUTO_SAVE", &e);
                false
            }
            Err(_) => {
                self.emit_error("PANIC", "auto_save_with_thumb 发生 Panic 已被拦截");
                false
            }
        }
    }

    /// 快速读档（读取最新 `QL` 槽位，若尚无快存则返回 `ok = false`；回想沙箱下强制拦截）。
    #[func]
    pub fn quick_load(&mut self) -> Dictionary {
        let blocked = catch_unwind(AssertUnwindSafe(|| {
            self.core
                .as_ref()
                .map(|c| c.vm.is_save_blocked())
                .unwrap_or(false)
        }))
        .unwrap_or(false);
        if blocked {
            self.last_error = "[RECOLLECTION_LOAD_BLOCKED] 回想模式下禁止快速读档".to_string();
            let mut d = Dictionary::new();
            d.set("ok", false);
            d.set("error_code", "RECOLLECTION_LOAD_BLOCKED");
            d.set("error_message", "回想模式下禁止快速读档");
            d.set("dirty_mask", 0i64);
            return d;
        }
        let latest_idx = catch_unwind(AssertUnwindSafe(|| -> Option<u8> {
            let core = self.core.as_ref()?;
            if let Some(ref key) = core.vm.global_state.latest_quick_slot {
                if let Some(num_s) = key.strip_prefix("ql_s").or_else(|| key.strip_prefix("ql_")) {
                    if let Ok(n) = num_s.parse::<u8>() {
                        let sid = SaveSlotId::Quick { slot: n };
                        if core.save_mgr.slot_path(sid).is_file() {
                            return Some(n);
                        }
                    }
                }
            }
            // 回退按时间戳选择最近保存的存在快存槽
            let list = core
                .save_mgr
                .list_tab_summaries("QL", &core.vm.global_state);
            list.iter()
                .filter(|s| s.exists)
                .max_by_key(|s| (s.saved_at_unix, s.slot_index))
                .map(|s| s.slot_index)
        }))
        .ok()
        .flatten();

        let Some(idx) = latest_idx else {
            let mut d = Dictionary::new();
            d.set("ok", false);
            d.set("error_code", "NO_QUICK_SAVE");
            d.set("error_message", "尚无快速存档");
            d.set("dirty_mask", 0i64);
            return d;
        };
        self.load_from_slot(GString::from("QL"), idx as i64)
    }

    /// 查询当前用户偏好设置（单一真相源位于 Rust `GlobalState.prefs`）。
    #[func]
    pub fn get_preferences(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            let p = &core.vm.global_state.prefs;
            d.set("master_volume", p.master_volume as f64);
            d.set("bgm_volume", p.bgm_volume as f64);
            d.set("se_volume", p.se_volume as f64);
            d.set("voice_volume", p.voice_volume as f64);
            d.set("movie_volume", p.movie_volume as f64);
            d.set("sysvoice_volume", p.sysvoice_volume as f64);
            d.set("bgm_enabled", p.bgm_enabled);
            d.set("se_enabled", p.se_enabled);
            d.set("voice_enabled", p.voice_enabled);
            d.set("sysvoice_enabled", p.sysvoice_enabled);
            d.set("sysvoice_char_id", p.sysvoice_char_id as i64);
            d.set("cut_voice_on_advance", p.cut_voice_on_advance);
            d.set("movie_skip_enabled", p.movie_skip_enabled);
            d.set("text_speed_cps", p.text_speed_cps as i64);
            d.set("skip_speed_ms", p.skip_speed_ms as i64);
            d.set("auto_wait_ms", p.auto_wait_ms as i64);
            d.set("skip_read_only", p.skip_read_only);
            d.set("dialog_opacity", p.dialog_opacity as f64);
            d.set("skip_jump_confirm", p.skip_jump_confirm);
            d.set("confirm_to_title", p.confirm_to_title);
            d.set("confirm_game_end", p.confirm_game_end);
            d.set("confirm_save_overwrite", p.confirm_save_overwrite);
            d.set("confirm_load", p.confirm_load);
            d.set("confirm_delete", p.confirm_delete);
            d.set("skip_played_movie", p.skip_played_movie);
            d.set("fullscreen_mode", p.fullscreen_mode);
            d.set("preview_unlock_all", p.preview_unlock_all);
            d
        }))
        .unwrap_or_default()
    }

    /// 更新单项偏好设置并立即原子落盘 `global_state`。
    #[func]
    pub fn set_preference(&mut self, key: GString, value: Variant) -> bool {
        let k = key.to_string();
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref mut core) = self.core else {
                return false;
            };
            let p = &mut core.vm.global_state.prefs;
            match k.as_str() {
                "master_volume" => p.master_volume = (value.to::<f64>() as f32).clamp(0.0, 1.0),
                "bgm_volume" => p.bgm_volume = (value.to::<f64>() as f32).clamp(0.0, 1.0),
                "se_volume" => p.se_volume = (value.to::<f64>() as f32).clamp(0.0, 1.0),
                "voice_volume" => p.voice_volume = (value.to::<f64>() as f32).clamp(0.0, 1.0),
                "movie_volume" => p.movie_volume = (value.to::<f64>() as f32).clamp(0.0, 1.0),
                "sysvoice_volume" => p.sysvoice_volume = (value.to::<f64>() as f32).clamp(0.0, 1.0),
                "bgm_enabled" => p.bgm_enabled = value.to::<bool>(),
                "se_enabled" => p.se_enabled = value.to::<bool>(),
                "voice_enabled" => p.voice_enabled = value.to::<bool>(),
                "sysvoice_enabled" => p.sysvoice_enabled = value.to::<bool>(),
                "sysvoice_char_id" => {
                    let max_id = core.profile.sysvoice_chars.len().saturating_sub(1) as i64;
                    p.sysvoice_char_id = value.to::<i64>().clamp(0, max_id) as i32;
                }
                "cut_voice_on_advance" => p.cut_voice_on_advance = value.to::<bool>(),
                "movie_skip_enabled" => p.movie_skip_enabled = value.to::<bool>(),
                "text_speed_cps" => p.text_speed_cps = value.to::<i64>().clamp(0, 300) as u32,
                "skip_speed_ms" => p.skip_speed_ms = value.to::<i64>().clamp(10, 200) as u32,
                "auto_wait_ms" => p.auto_wait_ms = value.to::<i64>().clamp(200, 10_000) as u32,
                "skip_read_only" => p.skip_read_only = value.to::<bool>(),
                "dialog_opacity" => p.dialog_opacity = (value.to::<f64>() as f32).clamp(0.15, 1.0),
                "skip_jump_confirm" => p.skip_jump_confirm = value.to::<bool>(),
                "confirm_to_title" => p.confirm_to_title = value.to::<bool>(),
                "confirm_game_end" => p.confirm_game_end = value.to::<bool>(),
                "confirm_save_overwrite" => p.confirm_save_overwrite = value.to::<bool>(),
                "confirm_load" => p.confirm_load = value.to::<bool>(),
                "confirm_delete" => p.confirm_delete = value.to::<bool>(),
                "skip_played_movie" => p.skip_played_movie = value.to::<bool>(),
                "fullscreen_mode" => p.fullscreen_mode = value.to::<bool>(),
                "preview_unlock_all" => p.preview_unlock_all = value.to::<bool>(),
                _ => return false,
            }
            let _ = core.save_mgr.save_global_state(&core.vm.global_state);
            true
        }))
        .unwrap_or(false)
    }

    /// 返回 Profile 驱动的 Sound 配置元数据（G1: 7 位 System Voice + 8 路角色音量；G2: 10 位 + 11 路含 `$760..770` 开关与 `$1001` 戴夫双语音）。
    #[func]
    pub fn get_sound_profile(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            let gvars = &core.vm.global_state.global_vars;
            let mut sv_arr = Array::<Dictionary>::new();
            for sc in core.profile.sysvoice_chars {
                let mut item = Dictionary::new();
                item.set("char_id", sc.char_id as i64);
                item.set("display_name", sc.display_name);
                item.set("voice_prefix", sc.effective_prefix(gvars));
                item.set("avatar_hg3", sc.avatar_hg3_asset);
                item.set("avatar_entry_normal", sc.avatar_entry_normal as i64);
                item.set("avatar_entry_selected", sc.avatar_entry_selected as i64);
                item.set("sample_voice", sc.effective_sample_voice(gvars));
                sv_arr.push(&item);
            }
            d.set("sysvoice_chars", sv_arr.to_variant());

            let mut cv_arr = Array::<Dictionary>::new();
            for cv in core.profile.char_volumes {
                let mut item = Dictionary::new();
                let vol = core
                    .vm
                    .global_state
                    .prefs
                    .char_volumes
                    .get(&cv.char_id)
                    .copied()
                    .unwrap_or(1.0);
                let enabled = core
                    .vm
                    .global_state
                    .prefs
                    .char_enabled
                    .get(&cv.char_id)
                    .copied()
                    .unwrap_or(true);
                item.set("char_id", cv.char_id as i64);
                item.set("display_name", cv.display_name);
                item.set("global_var_idx", cv.global_var_idx as i64);
                item.set(
                    "enable_global_var_idx",
                    cv.enable_global_var_idx.map(|v| v as i64).unwrap_or(-1),
                );
                item.set("sample_voice", cv.effective_sample_voice(gvars));
                item.set("volume", vol as f64);
                item.set("enabled", enabled);
                cv_arr.push(&item);
            }
            d.set("char_volumes", cv_arr.to_variant());
            d
        }))
        .unwrap_or_default()
    }

    /// 解析当前 System Voice 角色在指定语义事件下的精确 `se.int` 文件名（系统语音关闭时返回空串，自动响应 `$1001` 戴夫双语音）。
    #[func]
    pub fn resolve_sysvoice_asset(&self, event_id: GString) -> GString {
        let ev = event_id.to_string();
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref core) = self.core else {
                return GString::new();
            };
            if !core.vm.global_state.prefs.sysvoice_enabled {
                return GString::new();
            }
            let cid = core.vm.global_state.prefs.sysvoice_char_id;
            match core.profile.resolve_sysvoice_asset_with_vars(
                cid,
                &ev,
                &core.vm.global_state.global_vars,
            ) {
                Some(name) => {
                    if core.vfs.exists(&format!("se/{name}.ogg"))
                        || core.vfs.exists(&format!("{name}.ogg"))
                    {
                        GString::from(name.as_str())
                    } else if ev.eq_ignore_ascii_case("voltest") {
                        // G3 原盘 se.int 仅含 asa/kaz 的 _022，其余角色按 conf_sound.fes 回退至 *_se_01 或 _023
                        let prefix = core
                            .profile
                            .sysvoice_chars
                            .iter()
                            .find(|c| c.char_id == cid)
                            .map(|c| c.voice_prefix)
                            .unwrap_or("");
                        let fb1 = format!("{prefix}_se_01");
                        let fb2 = format!("se_{prefix}_023");
                        if !prefix.is_empty()
                            && (core.vfs.exists(&format!("pcm/{fb1}.ogg"))
                                || core.vfs.exists(&format!("se/{fb1}.ogg"))
                                || core.vfs.exists(&format!("{fb1}.ogg")))
                        {
                            GString::from(fb1.as_str())
                        } else if !prefix.is_empty()
                            && core.vfs.exists(&format!("se/{fb2}.ogg"))
                        {
                            GString::from(fb2.as_str())
                        } else {
                            GString::from(name.as_str())
                        }
                    } else {
                        GString::from(name.as_str())
                    }
                }
                None => GString::new(),
            }
        }))
        .unwrap_or_default()
    }

    /// 返回当前已初始化作品的完整静态 Profile 元数据（供表现层零硬编码渲染启动图、标题图层、标题曲、存档页数与新增界面开关）。
    #[func]
    pub fn get_profile_metadata(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            let p = &core.profile;
            d.set("game_id", p.game_id.as_str());
            d.set("screen_width", p.screen_width as i64);
            d.set("screen_height", p.screen_height as i64);
            d.set("title_bgm", p.title_bgm);
            d.set("default_start_script", p.default_start_script);
            d.set("save_normal_pages", p.save_normal_pages as i64);
            d.set("slots_per_page", p.slots_per_page as i64);
            d.set("save_total_tabs", (p.save_normal_pages + 2) as i64);
            d.set("title_hg3_asset", p.title_hg3_asset);
            d.set("has_dynamic_title_bg", p.has_dynamic_title_bg);
            d.set("has_scenario_select", p.has_scenario_select);
            d.set("start_select_mode", p.start_select_mode);
            d.set("has_short_stories", p.has_short_stories);
            d.set("has_dave_channel", p.has_dave_channel);
            d.set("has_hscene_tab", p.has_hscene_tab);
            d.set("has_cg_tabs", p.has_cg_tabs);
            d.set("has_sysvoice_gallery", p.has_sysvoice_gallery);
            d.set("has_progress_tab", p.has_progress_tab);
            d.set("progress_mode", p.progress_mode);
            d.set("short_story_count", p.short_stories.len() as i64);
            d.set("recollection_count", p.recollections.len() as i64);
            d.set("h_recollection_count", p.h_recollections.len() as i64);
            d.set("bgm_count", p.bgm_tracks.len() as i64);
            d.set("movie_count", p.movies.len() as i64);

            let mut splash = PackedStringArray::new();
            for &s in p.splash_assets {
                splash.push(&GString::from(s));
            }
            d.set("splash_assets", splash.to_variant());

            let mut title_entries = PackedInt32Array::new();
            for &eid in p.title_bg_entries {
                title_entries.push(eid);
            }
            d.set("title_bg_entries", title_entries.to_variant());
            d
        }))
        .unwrap_or_default()
    }

    /// 返回当前作品的短篇集完整目录（第二部 33 篇，含解锁状态、已读标记与 `ss_title` 汉化贴图 Entry 映射）。
    #[func]
    pub fn get_short_stories(&self) -> Array<Dictionary> {
        catch_unwind(AssertUnwindSafe(|| {
            let mut arr = Array::<Dictionary>::new();
            let Some(ref core) = self.core else {
                return arr;
            };
            let gs = &core.vm.global_state;
            for ss in core.profile.short_stories {
                let mut item = Dictionary::new();
                item.set("id", ss.id as i64);
                item.set("script_name", ss.script_name);
                item.set("title", ss.title);
                item.set("unlocked", gs.is_short_story_unlocked(ss));
                item.set("is_read", gs.is_short_story_read(ss));
                item.set("read_global_var", ss.read_global_var as i64);
                item.set("read_bit", ss.read_bit as i64);
                item.set("btn_hg3_asset", ss.btn_hg3_asset);
                item.set("btn_entry_normal", ss.btn_entry_normal as i64);
                item.set("btn_entry_hover", ss.btn_entry_hover as i64);
                item.set("btn_entry_read", ss.btn_entry_read as i64);
                item.set("btn_entry_locked", ss.btn_entry_locked as i64);
                arr.push(&item);
            }
            arr
        }))
        .unwrap_or_default()
    }

    /// 读取持久全局整型变量（如 `$1001`、`$710..718`、`$716`、`$525`；未设置返回 `0`）。
    #[func]
    pub fn get_global_var(&self, var_idx: i64) -> i64 {
        catch_unwind(AssertUnwindSafe(|| {
            if var_idx < 0 {
                return 0;
            }
            self.core
                .as_ref()
                .map(|c| c.vm.get_global_var(var_idx as usize) as i64)
                .unwrap_or(0)
        }))
        .unwrap_or(0)
    }

    /// 写入持久全局整型变量并立即原子保存 `global_state.json`（仅允许写入 Profile 持久号段 `512..=1023`）。
    #[func]
    pub fn set_global_var(&mut self, var_idx: i64, value: i64) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            if var_idx < 0 {
                return false;
            }
            let Some(ref mut core) = self.core else {
                return false;
            };
            if !core.vm.set_global_var(var_idx as usize, value as i32) {
                return false;
            }
            core.save_mgr.save_global_state(&core.vm.global_state).is_ok()
        }))
        .unwrap_or(false)
    }

    /// 批量读取多个持久全局整型变量（减少跨 FFI 调用次数，供攻略进度页一次拉取 `$710..718`）。
    #[func]
    pub fn get_global_vars_batch(&self, var_indices: PackedInt32Array) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            for &raw_idx in var_indices.as_slice() {
                if raw_idx >= 0 {
                    let v = core.vm.get_global_var(raw_idx as usize) as i64;
                    d.set(raw_idx as i64, v);
                }
            }
            d
        }))
        .unwrap_or_default()
    }

    /// 查询全部可用存档页签名（第一部精确返回 11 页签：`01..09`, `QL`, `Auto`）。
    #[func]
    pub fn get_save_tabs(&self) -> PackedStringArray {
        catch_unwind(AssertUnwindSafe(|| {
            let mut arr = PackedStringArray::new();
            let Some(ref core) = self.core else {
                return arr;
            };
            for tab in SaveSlotId::all_tabs(&core.profile) {
                arr.push(&GString::from(tab.as_str()));
            }
            arr
        }))
        .unwrap_or_default()
    }

    /// 返回当前 VM 只读状态快照（供 UI 按钮状态与标题页检查，消除 GDScript 双份状态）。
    #[func]
    pub fn get_vm_state(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                d.set("initialized", false);
                return d;
            };
            d.set("initialized", true);
            let (script, pc) = core.vm.current_location();
            d.set("script_name", script.as_str());
            d.set("pc", pc as i64);
            d.set("chapter_title", core.vm.chapter_title());
            d.set("skip_mode", core.vm.is_skip_mode());
            d.set("auto_mode", core.vm.is_auto_mode());
            d.set("novel_mode", core.vm.is_novel_mode());
            let wmode = core.vm.window_mode();
            d.set("window_mode", wmode.as_str());
            d.set("is_meswnd02", core.vm.is_meswnd02());
            d.set("is_hmwnd", core.vm.is_hmwnd());
            d.set("game_id", core.profile.game_id.as_str());
            d.set("title_bgm", core.profile.title_bgm);
            d.set("rollback_len", core.vm.rollback_len() as i64);
            let has_ql = core
                .save_mgr
                .list_tab_summaries("QL", &core.vm.global_state)
                .iter()
                .any(|s| s.exists);
            let has_any = has_ql || core.save_mgr.has_any_save();
            d.set("has_quick_save", has_ql);
            d.set("has_any_save", has_any);
            d.set(
                "last_saved_slot",
                core.vm.global_state.last_saved_slot.as_deref().unwrap_or(""),
            );
            d.set("recollection_mode", core.vm.is_recollection_mode());
            d.set("dave_sandbox_mode", core.vm.is_dave_sandbox_mode());
            d.set("save_blocked", core.vm.is_save_blocked());
            d.set("extra_unlocked", core.vm.global_state.is_extra_unlocked());
            d.set("startselect_unlocked", core.vm.global_state.is_startselect_unlocked());
            d.set("preview_unlock_all", core.vm.global_state.prefs.preview_unlock_all);
            d.set("bgm_name", core.vm.audio_state().bgm_name.as_deref().unwrap_or(""));
            d.set(
                "last_voice_name",
                core.vm
                    .audio_state()
                    .last_voice_name
                    .as_deref()
                    .unwrap_or(""),
            );
            d.set(
                "last_voice_channel",
                core.vm.audio_state().last_voice_channel as i64,
            );
            d.set("has_active_stage_anims", core.vm.has_active_stage_anims());
            let state_str = match core.vm.run_state() {
                VmRunState::Idle => "idle",
                VmRunState::WaitingClick => "waiting_click",
                VmRunState::WaitingChoice { .. } => "waiting_choice",
                VmRunState::WaitingTimer { .. } => "waiting_timer",
                VmRunState::WaitingMovie { .. } => "waiting_movie",
                VmRunState::WaitingEyecatch(_) => "waiting_eyecatch",
                VmRunState::WaitingFes { .. } => "waiting_fes",
                VmRunState::EndedToTitle => "ended_to_title",
                VmRunState::EndedRecollection => "ended_recollection",
                VmRunState::EndedToDaveSelect => "ended_to_dave_select",
            };
            d.set("state", state_str);
            d
        }))
        .unwrap_or_default()
    }

    /// 进入 Extra `#900` 场景回想沙箱模式（后端强制硬锁存盘，绝不污染 `global_state`）。
    #[func]
    pub fn start_recollection(&mut self, script_name: GString, kaisou_id: i64) -> Dictionary {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.tex_lru.release_all_slots();
        }));
        let name = script_name.to_string();
        let kid = kaisou_id as i32;
        self.run_vm_op("START_RECOLLECTION", move |core| {
            core.vm.start_recollection(&name, kid)
        })
    }

    /// 原子退出回想沙箱并清理全部舞台纹理与预取缓存。
    #[func]
    pub fn exit_recollection(&mut self) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref mut core) = self.core {
                core.vm.exit_recollection();
                core.prefetch.clear_ready();
            }
            self.tex_lru.release_all_slots();
            let _ = self.tex_lru.purge_unused();
            true
        }))
        .unwrap_or(false)
    }

    /// 查询当前是否处于 `#900` 回想沙箱模式。
    #[func]
    pub fn is_recollection_mode(&self) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            self.core
                .as_ref()
                .map(|c| c.vm.is_recollection_mode())
                .unwrap_or(false)
        }))
        .unwrap_or(false)
    }

    /// 进入第三部戴夫冲冲频道沙箱（`prologue_mode`: `<0` 继承 `$999`，`0` 关闭前戏，`>0` 开启前戏；锁死主线存读档与自动存档）。
    #[func]
    pub fn start_dave_channel(&mut self, script_name: GString, prologue_mode: i64) -> Dictionary {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.tex_lru.release_all_slots();
        }));
        let name = script_name.to_string();
        let prologue_opt = if prologue_mode < 0 {
            None
        } else {
            Some(prologue_mode > 0)
        };
        self.run_vm_op("START_DAVE_CHANNEL", move |core| {
            core.vm.start_dave_sandbox(&name, prologue_opt)
        })
    }

    /// 原子退出第三部戴夫频道沙箱：清零 `#540` 与 `#999`、清空舞台与视频纹理缓存并原子落盘 `global_state`。
    #[func]
    pub fn exit_dave_channel(&mut self) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref mut core) = self.core {
                core.vm.exit_dave_sandbox();
                core.prefetch.clear_ready();
                let _ = core.save_mgr.save_global_state(&core.vm.global_state);
            }
            self.tex_lru.release_all_slots();
            let _ = self.tex_lru.purge_unused();
            true
        }))
        .unwrap_or(false)
    }

    /// 查询当前是否处于第三部戴夫频道沙箱模式。
    #[func]
    pub fn is_dave_sandbox_mode(&self) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            self.core
                .as_ref()
                .map(|c| c.vm.is_dave_sandbox_mode())
                .unwrap_or(false)
        }))
        .unwrap_or(false)
    }

    /// 查询当前会话是否禁止主线存读档与自动存档（回想沙箱或戴夫频道沙箱均返回 `true`）。
    #[func]
    pub fn is_save_blocked(&self) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            self.core
                .as_ref()
                .map(|c| c.vm.is_save_blocked())
                .unwrap_or(false)
        }))
        .unwrap_or(false)
    }

    /// 返回第三部标题/选章界面按 `$525` 与 `$710` 计算的底图 Entry ID（`10..=13`）。
    #[func]
    pub fn resolve_g3_title_bg_entry(&self) -> i64 {
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref core) = self.core else {
                return 10;
            };
            let v525 = core.vm.get_global_var(525);
            let v710 = core.vm.get_global_var(710);
            resolve_g3_title_bg_entry(v525, v710) as i64
        }))
        .unwrap_or(10)
    }

    /// 返回第三部 `startselect` 4 栏开篇选择状态（还原原版首周目 `$525==0` 仅开 `bla_001A` + 一键全解锁无损放行）。
    #[func]
    pub fn get_g3_start_select_info(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            let gs = &core.vm.global_state;
            let raw_525 = core.vm.get_global_var(525);
            let raw_710 = core.vm.get_global_var(710);
            let unlocked_all = gs.is_startselect_unlocked();
            d.set("unlocked", unlocked_all);
            d.set("preview_unlock_all", gs.prefs.preview_unlock_all);
            d.set("raw_525", raw_525 as i64);
            d.set("raw_710", raw_710 as i64);
            d.set(
                "title_bg_entry",
                resolve_g3_title_bg_entry(if unlocked_all { 1 } else { raw_525 }, raw_710) as i64,
            );
            let mut arr = Array::<Dictionary>::new();
            for ch in G3_START_CHAPTERS {
                let mut item = Dictionary::new();
                item.set("index", ch.index as i64);
                item.set("id", ch.id);
                item.set("label", ch.label);
                item.set("script_name", ch.script_name);
                item.set("requires_clear", ch.requires_clear);
                item.set("unlocked", !ch.requires_clear || unlocked_all);
                item.set("btn_entry_normal", ch.btn_entry_normal as i64);
                item.set("btn_entry_hover", ch.btn_entry_hover as i64);
                arr.push(&item);
            }
            d.set("chapters", arr.to_variant());
            d
        }))
        .unwrap_or_default()
    }

    /// 返回第三部 `dave_select` 戴夫频道 8 选篇目录与 31 篇前戏进度状态。
    #[func]
    pub fn get_g3_dave_catalog(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            let gs = &core.vm.global_state;
            let v721 = core.vm.get_global_var(721);
            let v722 = core.vm.get_global_var(722);
            let v999 = core.vm.get_global_var(999);
            d.set("prologue_enabled", v999 != 0);
            d.set("prologue_seen_count", v722.clamp(0, 31) as i64);
            d.set("prologue_total", 31i64);
            d.set("raw_721", v721 as i64);
            let mut arr = Array::<Dictionary>::new();
            for ep in G3_DAVE_EPISODES {
                let mut item = Dictionary::new();
                let is_read = (v721 & (1i32 << ep.read_bit_721)) != 0;
                item.set("index", ep.index as i64);
                item.set("script_name", ep.script_name);
                item.set("title", ep.title);
                item.set("read_bit_721", ep.read_bit_721 as i64);
                item.set("is_read", is_read);
                item.set("unlocked", gs.is_dave_episode_unlocked(ep.unlock_predicate));
                item.set("btn_entry_normal", ep.btn_entry_normal as i64);
                item.set("btn_entry_hover", ep.btn_entry_hover as i64);
                item.set("btn_entry_locked", ep.btn_entry_locked as i64);
                item.set("read_badge_entry", ep.read_badge_entry as i64);
                item.set("desc_text_entry", ep.desc_text_entry as i64);
                arr.push(&item);
            }
            d.set("episodes", arr.to_variant());
            d
        }))
        .unwrap_or_default()
    }

    /// 返回第三部 4 页签 CG 鉴赏分组元数据（`bla`/`aft`/`pro`/`dav`，共 145 组）。
    #[func]
    pub fn get_g3_cg_tabs(&self) -> Array<Dictionary> {
        catch_unwind(AssertUnwindSafe(|| {
            let mut arr = Array::<Dictionary>::new();
            for tab in G3_CG_TABS {
                let mut d = Dictionary::new();
                d.set("tab_index", tab.tab_index as i64);
                d.set("id", tab.id);
                d.set("label", tab.label);
                d.set("thumb_hg3_asset", tab.thumb_hg3_asset);
                d.set("cg_start_index", tab.cg_start_index as i64);
                d.set("cg_count", tab.cg_count as i64);
                d.set("pages", tab.pages as i64);
                arr.push(&d);
            }
            arr
        }))
        .unwrap_or_default()
    }

    /// 返回第三部 `conf_progless.fes` 字节级加权攻略进度统计。
    #[func]
    pub fn get_g3_progress_summary(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            let gs = &core.vm.global_state;
            let p = compute_g3_progress(&gs.global_vars);
            d.set("unlocked_all_routes", gs.is_startselect_unlocked());
            d.set("raw_525", core.vm.get_global_var(525) as i64);
            d.set("main_pct", p.main_pct as i64);
            d.set("pro_pct", p.pro_pct as i64);
            d.set("bla_pct", p.bla_pct as i64);
            d.set("aft_pct", p.aft_pct as i64);
            d.set("dav_pct", p.dav_pct as i64);
            d.set("scene_total_pct", p.scene_total_pct as i64);
            d.set("overall_pct", p.overall_pct as i64);
            d
        }))
        .unwrap_or_default()
    }

    /// 返回第三部系统语音鉴赏目录（10 位角色 × 29 事件，含 `sys_secret` 贴图索引与精确 `se_<prefix>_XXX` 试听列表）。
    #[func]
    pub fn get_g3_sysvoice_gallery(&self) -> Array<Dictionary> {
        catch_unwind(AssertUnwindSafe(|| {
            let mut arr = Array::<Dictionary>::new();
            for (idx, sc) in G3_SYSVOICE_CHARS.iter().enumerate() {
                let (export_key, label) = G3_OMAKE_SYSVOICE_EXPORT_KEYS
                    .get(idx)
                    .copied()
                    .unwrap_or((sc.voice_prefix, sc.display_name));
                let mut cd = Dictionary::new();
                cd.set("char_id", sc.char_id as i64);
                cd.set("display_name", label);
                cd.set("voice_prefix", sc.voice_prefix);
                cd.set("export_key", export_key);
                cd.set("btn_hg3_asset", "sys_secret");
                cd.set("btn_entry_normal", 200 + idx as i64);
                cd.set("btn_entry_hover", 230 + idx as i64);
                cd.set("btn_entry_disabled", 260 + idx as i64);
                cd.set("desc_text_entry", 300 + idx as i64);
                let mut ev_arr = Array::<Dictionary>::new();
                for ev in G3_SYSVOICE_EVENTS {
                    let mut ed = Dictionary::new();
                    ed.set("event_id", ev.event_id);
                    ed.set("raw_814", ev.raw_814 as i64);
                    let primary = format!("se_{}_{}", sc.voice_prefix, ev.default_suffix);
                    let resolved = if let Some(ref core) = self.core {
                        if core.vfs.exists(&format!("se/{primary}.ogg"))
                            || core.vfs.exists(&format!("{primary}.ogg"))
                        {
                            primary
                        } else if ev.event_id == "voltest" {
                            // G3 原盘 se.int 仅含 asa/kaz 的 _022；其余 8 位角色优先回退至 conf_sound.fes 音量测试音 *_se_01 或 _023
                            let fb1 = format!("{}_se_01", sc.voice_prefix);
                            let fb2 = format!("se_{}_023", sc.voice_prefix);
                            if core.vfs.exists(&format!("pcm/{fb1}.ogg"))
                                || core.vfs.exists(&format!("se/{fb1}.ogg"))
                                || core.vfs.exists(&format!("{fb1}.ogg"))
                            {
                                fb1
                            } else if core.vfs.exists(&format!("se/{fb2}.ogg")) {
                                fb2
                            } else {
                                primary
                            }
                        } else {
                            primary
                        }
                    } else {
                        primary
                    };
                    ed.set("asset_name", resolved.as_str());
                    ev_arr.push(&ed);
                }
                cd.set("events", ev_arr.to_variant());
                arr.push(&cd);
            }
            arr
        }))
        .unwrap_or_default()
    }

    /// 帧步进入口：推进 VM 定时等待/Skip 与转场，返回批处理增量 Delta。
    #[func]
    pub fn tick(&mut self, dt_ms: i64) -> Dictionary {
        let dt = dt_ms.clamp(0, 10_000) as u32;
        self.run_vm_op("TICK", move |core| core.vm.tick(dt))
    }

    /// 玩家点击推进一句。
    #[func]
    pub fn advance_click(&mut self) -> Dictionary {
        self.run_vm_op("ADVANCE_CLICK", |core| core.vm.advance_user_click())
    }

    /// 提交分支选择。
    #[func]
    pub fn submit_choice(&mut self, choice_seq: i64, option_index: i64) -> Dictionary {
        if choice_seq < 0 || option_index < 0 {
            return self.error_delta("INVALID_CHOICE", "choice_seq 或 option_index 为负数");
        }
        self.run_vm_op("SUBMIT_CHOICE", move |core| {
            core.vm
                .submit_choice(choice_seq as u64, option_index as usize)
        })
    }

    /// `< Prev` 确定性回退一步（0 耗时 Instant Commit 恢复舞台与 NVL 文本）。
    #[func]
    pub fn step_back(&mut self) -> Dictionary {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<Option<VmTickDelta>, String> {
            let core = self
                .core
                .as_mut()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            core.vm.step_back().map_err(|e| e.to_string())
        }));
        match res {
            Ok(Ok(Some(delta))) => self.post_process_delta(delta),
            Ok(Ok(None)) => {
                let mut d = Dictionary::new();
                d.set("ok", true);
                d.set("dirty_mask", 0i64);
                d.set("rolled_back", false);
                d
            }
            Ok(Err(e)) => self.error_delta("STEP_BACK", &e),
            Err(_) => self.error_delta("PANIC", "step_back 发生 Panic 已被拦截"),
        }
    }

    /// 影片播放结束通知。
    #[func]
    pub fn notify_movie_finished(&mut self) -> Dictionary {
        self.run_vm_op("MOVIE_FINISHED", |core| core.vm.notify_movie_finished())
    }

    /// Eyecatch 演完或单击跳过结束通知（严禁在期间压入 Prev 快照）。
    #[func]
    pub fn notify_eyecatch_finished(&mut self) -> Dictionary {
        self.run_vm_op("EYECATCH_FINISHED", |core| {
            core.vm.notify_eyecatch_finished()
        })
    }

    /// 每帧推进舞台持续循环动效（`mcmove`/`mcarc`/`mcscalecos`）与 `pl` 父子 2D 仿射变换，返回轻量平铺 `stage_delta`。
    #[func]
    pub fn tick_stage_animations(&mut self, dt_ms: i64) -> Dictionary {
        let dt = dt_ms.clamp(0, 1000) as u32;
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref mut core) = self.core else {
                let mut d = Dictionary::new();
                d.set("changed", false);
                return d;
            };
            let sd = core.vm.tick_stage_continuous(dt);
            stage_delta_to_godot_dict(&sd)
        }))
        .unwrap_or_else(|_| {
            let mut d = Dictionary::new();
            d.set("changed", false);
            d
        })
    }

    /// 动态读取当前作品 Profile 与 `sys_mwnd.hg3` 的 HUD / 头像布局参数（零硬编码，三部曲通用）。
    #[func]
    pub fn get_hud_layout_metrics(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                d.set("ok", false);
                return d;
            };
            let sw = core.profile.screen_width as i64;
            let sh = core.profile.screen_height as i64;
            let entries = decode_hg3_entries_metadata(
                &core.vfs,
                "sys_mwnd",
                &[
                    0, 1, 2, 3, 10, 11, 13, 600,
                    100, 101, 102, 103, 104, 105, 106, 107, 108,
                    200, 201, 202, 203, 204, 205, 206, 207, 208,
                    300, 301, 302, 303, 304, 305, 306, 307, 308,
                ],
            )
            .unwrap_or_default();

            let canvas_w = entries
                .get(&0)
                .map(|m| m.canvas_w.max(m.width) as i64)
                .unwrap_or(sw);
            let canvas_h = entries
                .get(&0)
                .map(|m| m.canvas_h.max(m.height) as i64)
                .unwrap_or(254);
            let py = sh - canvas_h;

            let (fbase_x, fbase_y) = entries
                .get(&600)
                .map(|m| (m.offset_x as i64, m.offset_y as i64))
                .unwrap_or((96, 1));
            let (fpl_x, fpl_y, fpl_w, fpl_h) = entries
                .get(&3)
                .map(|m| {
                    (
                        m.offset_x as i64,
                        m.offset_y as i64,
                        m.width as i64,
                        m.height as i64,
                    )
                })
                .unwrap_or((0, 3, 231, 251));
            let (str_x, str_y, str_w, str_h) = entries
                .get(&10)
                .map(|m| {
                    (
                        m.offset_x as i64,
                        m.offset_y as i64,
                        m.width as i64,
                        m.height as i64,
                    )
                })
                .unwrap_or((246, 142, 648, 102));
            let (name_x, name_y, name_w, name_h) = entries
                .get(&11)
                .map(|m| {
                    (
                        m.offset_x as i64,
                        m.offset_y as i64,
                        m.width as i64,
                        m.height as i64,
                    )
                })
                .unwrap_or((238, 116, 312, 27));
            let (click_x, click_y, click_w, click_h) = entries
                .get(&13)
                .map(|m| {
                    (
                        m.offset_x as i64,
                        m.offset_y as i64,
                        m.width as i64,
                        m.height as i64,
                    )
                })
                .unwrap_or((877, 208, 37, 37));

            d.set("ok", true);
            d.set("screen_w", sw);
            d.set("screen_h", sh);
            d.set("mwnd_canvas_w", canvas_w);
            d.set("mwnd_canvas_h", canvas_h);
            d.set("py", py);
            d.set("fw_y_bias", core.profile.fw_y_bias as i64);
            d.set("fbase_x", fbase_x);
            d.set("fbase_y", fbase_y);
            d.set("fpl_x", fpl_x);
            d.set("fpl_y", fpl_y);
            d.set("fpl_w", fpl_w);
            d.set("fpl_h", fpl_h);
            d.set("str_x", str_x);
            d.set("str_y", str_y);
            d.set("str_w", str_w);
            d.set("str_h", str_h);
            d.set("name_x", name_x);
            d.set("name_y", name_y);
            d.set("name_w", name_w);
            d.set("name_h", name_h);
            d.set("click_x", click_x);
            d.set("click_y", click_y);
            d.set("click_w", click_w);
            d.set("click_h", click_h);

            // 同步下发 sys_mwnd.hg3 按钮三态原厂几何元数据（100..108 / 200..208 / 300..308），支持 G3 第 9 键 _SYS_SAVE
            let mut btn_meta = Dictionary::new();
            for eid in [
                100, 101, 102, 103, 104, 105, 106, 107, 108,
                200, 201, 202, 203, 204, 205, 206, 207, 208,
                300, 301, 302, 303, 304, 305, 306, 307, 308,
            ] {
                if let Some(m) = entries.get(&eid) {
                    let mut bd = Dictionary::new();
                    bd.set("x", m.offset_x as i64);
                    bd.set("y", m.offset_y as i64);
                    bd.set("w", m.width as i64);
                    bd.set("h", m.height as i64);
                    btn_meta.set(eid.to_string(), bd.to_variant());
                }
            }
            d.set("btn_metrics", btn_meta.to_variant());
            d.set("btn_count", if entries.contains_key(&108) { 9i64 } else { 8i64 });
            d.set("has_hmwnd", core.vfs.exists("image/sys_hmwnd.hg3"));
            d
        }))
        .unwrap_or_else(|_| {
            let mut d = Dictionary::new();
            d.set("ok", false);
            d
        })
    }

    /// 以 **Non-LRU** 模式加载 Eyecatch 专用 `.hg3` Entry（如 `eyecatch.hg3` 的 26 帧 `hamon` / 数字 / 地点），
    /// 绑定至临时 `eyecatch_<slot_tag>` 槽位；切帧覆写或调用 `release_eyecatch_textures()` 时立刻销毁释放 GPU 纹理。
    #[func]
    pub fn load_eyecatch_entry(
        &mut self,
        slot_tag: GString,
        asset_name: GString,
        entry_id: i64,
    ) -> Dictionary {
        let tag = slot_tag.to_string();
        let name = asset_name.to_string();
        let eid = entry_id as i32;
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<Dictionary, String> {
            let core = self
                .core
                .as_ref()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            let slot_key = format!("eyecatch_{tag}");
            let asset_key = format!("eyecatch_nonlru:{}#{eid}", name.trim().to_ascii_lowercase());
            if let Some((tex, meta)) = self.tex_lru.get_for_slot(&slot_key, &asset_key) {
                let mut d = Dictionary::new();
                d.set("ok", true);
                d.set("texture", tex.to_variant());
                d.set("entry_id", eid as i64);
                d.set("width", meta.logical_w as i64);
                d.set("height", meta.logical_h as i64);
                d.set("offset_x", meta.bbox_x as i64);
                d.set("offset_y", meta.bbox_y as i64);
                d.set("canvas_w", meta.base_x as i64);
                d.set("canvas_h", meta.base_y as i64);
                return Ok(d);
            }
            let decoded = decode_hg3_entry_rgba(&core.vfs, &name, eid)
                .map_err(|e| format!("Eyecatch HG-3 加载失败 ({name}#{eid}): {e}"))?;
            let (tex, ui_meta) = upload_ui_entry_and_drop_cpu(decoded)
                .ok_or_else(|| format!("Eyecatch 纹理上传失败 ({name}#{eid})"))?;
            let cached_meta = CachedTextureMeta {
                logical_w: ui_meta.width,
                logical_h: ui_meta.height,
                pixel_w: ui_meta.width,
                pixel_h: ui_meta.height,
                bbox_x: ui_meta.offset_x,
                bbox_y: ui_meta.offset_y,
                anchor_x: 0,
                anchor_y: 0,
                base_x: ui_meta.canvas_w as i32,
                base_y: ui_meta.canvas_h as i32,
                pixel_scale: 1.0,
                non_lru: true,
                ats_anchors: Vec::new(),
            };
            self.tex_lru
                .insert_for_slot(&slot_key, &asset_key, tex.clone(), cached_meta);
            Ok(build_ui_tex_response(tex, &ui_meta))
        }));
        match res {
            Ok(Ok(d)) => d,
            Ok(Err(e)) => {
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error", e.as_str());
                d
            }
            Err(_) => {
                self.emit_error("PANIC", "load_eyecatch_entry 发生 Panic 已被拦截");
                let mut d = Dictionary::new();
                d.set("ok", false);
                d
            }
        }
    }

    /// 以 **Non-LRU** 模式加载 Eyecatch `$str50` 背景图（如 `BG13`），演出结束立刻释放。
    #[func]
    pub fn load_eyecatch_bg(&mut self, bg_name: GString) -> Dictionary {
        let name = bg_name.to_string();
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<Dictionary, String> {
            let core = self
                .core
                .as_ref()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            if name.trim().is_empty() {
                return Err("Eyecatch 背景名为空".to_string());
            }
            let slot_key = "eyecatch_bg";
            let asset_key = format!("eyecatch_bg_nonlru:{}", name.trim().to_ascii_lowercase());
            let mut composed = compose_sprite_from_vfs(&core.vfs, &name, None, &core.profile)
                .map_err(|e| format!("Eyecatch 背景加载失败 ({name}): {e}"))?;
            composed.non_lru = true;
            let (tex, meta) = upload_and_drop_cpu_pixels(composed)
                .ok_or_else(|| format!("Eyecatch 背景上传失败 ({name})"))?;
            self.tex_lru
                .insert_for_slot(slot_key, &asset_key, tex.clone(), meta.clone());
            Ok(build_texture_response(tex, &meta, false))
        }));
        match res {
            Ok(Ok(d)) => d,
            Ok(Err(e)) => {
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error", e.as_str());
                d
            }
            Err(_) => {
                self.emit_error("PANIC", "load_eyecatch_bg 发生 Panic 已被拦截");
                let mut d = Dictionary::new();
                d.set("ok", false);
                d
            }
        }
    }

    /// 立即释放全部 Eyecatch Non-LRU 纹理（确保离场/跳过后驻留 Eyecatch 纹理数与显存归零）。
    #[func]
    pub fn release_eyecatch_textures(&mut self) -> i64 {
        catch_unwind(AssertUnwindSafe(|| {
            let keys: Vec<String> = self
                .tex_lru
                .bound_slot_keys()
                .into_iter()
                .filter(|k| k.starts_with("eyecatch_"))
                .collect();
            let n = keys.len() as i64;
            for k in keys {
                self.tex_lru.release_slot(&k);
            }
            n
        }))
        .unwrap_or(0)
    }

    /// 查询当前驻留在 GPU 缓存中的 Eyecatch Non-LRU 纹理数量（同时核查槽位绑定与底层 entries 表，供 5 连转场内存归零断言）。
    #[func]
    pub fn get_eyecatch_texture_count(&self) -> i64 {
        catch_unwind(AssertUnwindSafe(|| {
            let bound = self
                .tex_lru
                .bound_slot_keys()
                .into_iter()
                .filter(|k| k.starts_with("eyecatch_"))
                .count();
            let alive_entries = self.tex_lru.count_entries_with_prefix("eyecatch_");
            bound.max(alive_entries) as i64
        }))
        .unwrap_or(0)
    }

    /// 开关快进模式（Skip 模式下自动拦截 `pcm` 语音解码、强制 0 耗时 Instant Commit）。
    #[func]
    pub fn set_skip_mode(&mut self, enabled: bool) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref mut core) = self.core {
                core.vm.set_skip_mode(enabled);
            }
        }));
    }

    /// 开关自动播放模式。
    #[func]
    pub fn set_auto_mode(&mut self, enabled: bool) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref mut core) = self.core {
                core.vm.set_auto_mode(enabled);
            }
        }));
    }

    /// 写入指定页签与槽位单局存档（`tab`: `"01"`..`"09"` / `"QL"` / `"Auto"`，`slot_index`: `0..7`；回想沙箱硬锁拦截）。
    #[func]
    pub fn save_to_slot(&mut self, tab: GString, slot_index: i64) -> bool {
        let d = self.save_to_slot_with_thumb(tab, slot_index, PackedByteArray::new());
        d.get("ok").map(|v| v.to::<bool>()).unwrap_or(false)
    }

    /// 写入指定页签与槽位单局存档及 `192×108` JPEG 缩略图（回想沙箱下强制拒绝且不打印 ERROR）。
    #[func]
    pub fn save_to_slot_with_thumb(
        &mut self,
        tab: GString,
        slot_index: i64,
        thumb_jpeg: PackedByteArray,
    ) -> Dictionary {
        let tab_s = tab.to_string();
        let thumb_vec: Vec<u8> = thumb_jpeg.as_slice().to_vec();
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<Result<(), (&'static str, String)>, String> {
            let core = self
                .core
                .as_mut()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            if core.vm.is_save_blocked() {
                return Ok(Err((
                    "RECOLLECTION_SAVE_BLOCKED",
                    "回想或戴夫频道模式下禁止存档".to_string(),
                )));
            }
            if slot_index < 0 || slot_index > 255 {
                return Err(format!("非法槽位下标: {slot_index}"));
            }
            let slot_id = SaveSlotId::from_tab(&tab_s, slot_index as u8, &core.profile)
                .ok_or_else(|| format!("非法存档页签或槽位: {tab_s}[{slot_index}]"))?;
            let data = core.vm.export_save_data(slot_id.key());
            let thumb_opt = (!thumb_vec.is_empty()).then_some(thumb_vec.as_slice());
            core.save_mgr
                .save_slot_with_thumbnail(slot_id, &data, thumb_opt, &mut core.vm.global_state)
                .map_err(|e| e.to_string())?;
            Ok(Ok(()))
        }));
        match res {
            Ok(Ok(Ok(()))) => {
                let mut d = Dictionary::new();
                d.set("ok", true);
                d
            }
            Ok(Ok(Err((code, msg)))) => {
                // 回想沙箱拦截属于预期安全门禁，记录 last_error 但不刷 godot_error!
                self.last_error = format!("[{code}] {msg}");
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error_code", code);
                d.set("error_message", msg.as_str());
                d
            }
            Ok(Err(e)) => {
                self.emit_error("SAVE_FAILED", &e);
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error_code", "SAVE_FAILED");
                d.set("error_message", e.as_str());
                d
            }
            Err(_) => {
                self.emit_error("PANIC", "save_to_slot_with_thumb 发生 Panic 已被拦截");
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error_code", "PANIC");
                d.set("error_message", "save_to_slot_with_thumb 发生 Panic");
                d
            }
        }
    }

    /// 读取指定页签与槽位单局存档（Instant Commit 补绘，严禁覆盖 `GlobalState`；回想沙箱下禁止直接读档）。
    #[func]
    pub fn load_from_slot(&mut self, tab: GString, slot_index: i64) -> Dictionary {
        let tab_s = tab.to_string();
        let blocked = catch_unwind(AssertUnwindSafe(|| {
            self.core
                .as_ref()
                .map(|c| c.vm.is_save_blocked())
                .unwrap_or(false)
        }))
        .unwrap_or(false);
        if blocked {
            self.last_error = "[RECOLLECTION_LOAD_BLOCKED] 回想模式下禁止读档".to_string();
            let mut d = Dictionary::new();
            d.set("ok", false);
            d.set("error_code", "RECOLLECTION_LOAD_BLOCKED");
            d.set("error_message", "回想模式下禁止读档");
            d.set("dirty_mask", 0i64);
            return d;
        }
        self.run_vm_op("LOAD_FAILED", move |core| {
            if slot_index < 0 || slot_index > 255 {
                return Err(cs2_core::Cs2Error::InvalidFormat(format!(
                    "非法槽位下标: {slot_index}"
                )));
            }
            let slot_id = SaveSlotId::from_tab(&tab_s, slot_index as u8, &core.profile).ok_or_else(
                || {
                    cs2_core::Cs2Error::InvalidFormat(format!(
                        "非法存档页签或槽位: {tab_s}[{slot_index}]"
                    ))
                },
            )?;
            let data = core.save_mgr.load_slot(slot_id)?;
            core.vm.load_save_data(data)
        })
    }

    /// 删除单槽存档（同步清除缩略图与 `last_saved_slot` `New` 标记）。
    #[func]
    pub fn delete_save_slot(&mut self, tab: GString, slot_index: i64) -> bool {
        let tab_s = tab.to_string();
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref mut core) = self.core else {
                return false;
            };
            if slot_index < 0 || slot_index > 255 {
                return false;
            }
            let Some(slot_id) = SaveSlotId::from_tab(&tab_s, slot_index as u8, &core.profile)
            else {
                return false;
            };
            core.save_mgr
                .delete_slot_with_gs(slot_id, &mut core.vm.global_state)
                .unwrap_or(false)
        }))
        .unwrap_or(false)
    }

    /// 一键清空全部常规存档（不触碰 `GlobalState` 进度与偏好），返回删除条数。
    #[func]
    pub fn delete_all_normal_saves(&mut self) -> i64 {
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref mut core) = self.core else {
                return 0;
            };
            core.save_mgr
                .delete_all_normal(&mut core.vm.global_state)
                .unwrap_or(0) as i64
        }))
        .unwrap_or(0)
    }

    /// 一键清空全部存档槽（常规 `01..09` + `QL` + `Auto` 及其 `.jpg`），绝不动 `GlobalState` 通关/CG/已读/设置。
    #[func]
    pub fn delete_all_saves(&mut self) -> i64 {
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref mut core) = self.core else {
                return 0;
            };
            core.save_mgr
                .delete_all_saves(&mut core.vm.global_state)
                .unwrap_or(0) as i64
        }))
        .unwrap_or(0)
    }

    /// 按页拉取存档槽位轻量摘要与当前页 8 槽 `192×108` JPEG 缩略图字节（`tab`: `"01"`..`"09"` / `"QL"` / `"Auto"`）。
    #[func]
    pub fn get_save_page(&self, tab: GString) -> Array<Dictionary> {
        let tab_s = tab.to_string();
        catch_unwind(AssertUnwindSafe(|| {
            let mut arr = Array::new();
            let Some(ref core) = self.core else {
                return arr;
            };
            for s in core
                .save_mgr
                .list_tab_summaries(&tab_s, &core.vm.global_state)
            {
                let mut d = Dictionary::new();
                d.set("slot_key", s.slot_key.as_str());
                d.set("tab", s.tab.as_str());
                d.set("slot_index", s.slot_index as i64);
                d.set("exists", s.exists);
                d.set("is_latest", s.is_latest);
                d.set("is_new", s.is_latest);
                d.set("saved_at_unix", s.saved_at_unix as i64);
                d.set("chapter_title", s.chapter_title.as_str());
                d.set("preview_text", s.preview_text.as_str());
                d.set("script_name", s.script_name.as_str());
                let mut thumb_arr = PackedByteArray::new();
                if s.exists {
                    if let Some(sid) = SaveSlotId::from_tab(&tab_s, s.slot_index, &core.profile) {
                        if let Some(bytes) = core.save_mgr.read_slot_thumbnail(sid) {
                            thumb_arr = PackedByteArray::from(bytes.as_slice());
                        }
                    }
                }
                d.set("thumb_jpeg", thumb_arr.to_variant());
                arr.push(&d);
            }
            arr
        }))
        .unwrap_or_default()
    }

    /// 按页拉取履历条目（从最新倒序分页）。
    #[func]
    pub fn get_backlog_page(&self, offset: i64, limit: i64) -> Array<Dictionary> {
        catch_unwind(AssertUnwindSafe(|| {
            let mut arr = Array::new();
            let Some(ref core) = self.core else {
                return arr;
            };
            let off = offset.max(0) as usize;
            let lim = limit.clamp(1, 100) as usize;
            for item in core.vm.get_backlog_page(off, lim) {
                let mut d = Dictionary::new();
                d.set("script_name", item.script_name.as_str());
                d.set("entry_index", item.entry_index as i64);
                d.set("speaker", item.speaker.as_str());
                d.set("plain_text", item.plain_text.as_str());
                d.set(
                    "voice_name",
                    item.voice_name.as_deref().unwrap_or(""),
                );
                d.set("voice_channel", item.voice_channel as i64);
                arr.push(&d);
            }
            arr
        }))
        .unwrap_or_default()
    }

    /// 拉取 Extra 四大鉴赏解锁汇总（CG / BGM / 影片 / 通关路线计数与页签清单）。
    #[func]
    pub fn get_extra_summary(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            let gs = &core.vm.global_state;
            d.set("unlocked_cg_count", gs.unlocked_cgs.len() as i64);
            d.set("unlocked_bgm_count", gs.unlocked_bgms.len() as i64);
            d.set("unlocked_movie_count", gs.unlocked_movies.len() as i64);
            d.set("cleared_route_count", gs.cleared_routes.len() as i64);
            d.set("backlog_total", core.vm.backlog_len() as i64);
            d
        }))
        .unwrap_or_default()
    }

    /// 拉取 Extra 四大鉴赏完整目录（CG 165组/568差分 + BGM 41曲 + 影片 13条 + 场景回想 16段）。
    #[func]
    pub fn get_extra_catalog(&self) -> Dictionary {
        catch_unwind(AssertUnwindSafe(|| {
            let mut d = Dictionary::new();
            let Some(ref core) = self.core else {
                return d;
            };
            let gs = &core.vm.global_state;
            d.set("extra_unlocked", gs.is_extra_unlocked());
            d.set("preview_unlock_all", gs.prefs.preview_unlock_all);
            d.set("real_unlocked_cg_count", gs.unlocked_cgs.len() as i64);
            d.set("real_cleared_route_count", gs.cleared_routes.len() as i64);

            // 1. CG 分组与差分（源自实盘 cglist.dat）
            let mut cg_arr = Array::<Dictionary>::new();
            let mut total_variants: i64 = 0;
            if let Some(cglist) = core.vm.cg_list() {
                for (idx, g) in cglist.groups.iter().enumerate() {
                    let mut gd = Dictionary::new();
                    gd.set("index", idx as i64);
                    gd.set("flag_id", g.flag_id as i64);
                    gd.set("base_name", g.base_name.as_str());
                    gd.set("unlocked", gs.is_cg_group_unlocked(g));
                    let mut var_names = PackedStringArray::new();
                    let mut var_flags = Array::<bool>::new();
                    if g.variants.is_empty() {
                        var_names.push(&GString::from(g.base_name.as_str()));
                        var_flags.push(gs.is_cg_variant_unlocked(&g.base_name));
                        total_variants += 1;
                    } else {
                        for v in &g.variants {
                            var_names.push(&GString::from(v.as_str()));
                            var_flags.push(gs.is_cg_variant_unlocked(v));
                            total_variants += 1;
                        }
                    }
                    gd.set("variants", var_names.to_variant());
                    gd.set("unlocked_variants", var_flags.to_variant());
                    cg_arr.push(&gd);
                }
            }
            d.set("cg_groups", cg_arr.to_variant());
            d.set("cg_total_variants", total_variants);

            // 2. BGM 曲目（G1: 41 曲；G2: 63 曲含 `bgmsel2`/`bgmsel` 贴图按钮）
            let mut bgm_arr = Array::<Dictionary>::new();
            for (idx, tr) in core.profile.bgm_tracks.iter().enumerate() {
                let mut bd = Dictionary::new();
                bd.set("index", idx as i64);
                bd.set("track_no", tr.track_no as i64);
                bd.set("asset_name", tr.asset_name);
                bd.set("title", tr.title);
                bd.set("unlocked", gs.is_bgm_track_unlocked(tr));
                bd.set("btn_hg3_asset", tr.btn_hg3_asset);
                bd.set("btn_entry_normal", tr.btn_entry_normal as i64);
                bd.set("btn_entry_hover", tr.btn_entry_hover as i64);
                bd.set("btn_entry_active", tr.btn_entry_active as i64);
                bgm_arr.push(&bd);
            }
            d.set("bgm_tracks", bgm_arr.to_variant());

            // 3. 影片条目（G1: 13 条；G2: 8 条含 `moviemode` 贴图按钮）
            let mut mv_arr = Array::<Dictionary>::new();
            for (idx, mv) in core.profile.movies.iter().enumerate() {
                let mut md = Dictionary::new();
                let ogv_path = self.resolve_movie_ogv_path(GString::from(mv.asset_name));
                md.set("index", idx as i64);
                md.set("id", mv.id as i64);
                md.set("asset_name", mv.asset_name);
                md.set("title", mv.title);
                md.set("unlocked", gs.is_movie_entry_unlocked(mv));
                md.set("has_ogv", !ogv_path.is_empty());
                md.set("btn_hg3_asset", mv.btn_hg3_asset);
                md.set("btn_entry_normal", mv.btn_entry_normal as i64);
                md.set("btn_entry_hover", mv.btn_entry_hover as i64);
                md.set("btn_entry_locked", mv.btn_entry_locked as i64);
                mv_arr.push(&md);
            }
            d.set("movies", mv_arr.to_variant());

            // 4. 剧情/场景回想（G1: 16 段；G2: 86 段含 `scnselbtn01..06`/`dave_select`/`ss_title` 贴图映射）
            let mut rec_arr = Array::<Dictionary>::new();
            for (idx, rc) in core.profile.recollections.iter().enumerate() {
                let mut rd = Dictionary::new();
                rd.set("index", idx as i64);
                rd.set("id", rc.id as i64);
                rd.set("hero_group", rc.hero_group);
                rd.set("title", rc.title);
                rd.set("script_name", rc.script_name);
                rd.set("kaisou_id", rc.kaisou_id as i64);
                rd.set("thumb_cg_hint", rc.thumb_cg_hint);
                rd.set("btn_hg3_asset", rc.btn_hg3_asset);
                rd.set("btn_entry_normal", rc.btn_entry_normal as i64);
                rd.set("btn_entry_hover", rc.btn_entry_hover as i64);
                rd.set("is_hscene", rc.is_hscene);
                rd.set("unlocked", gs.is_recollection_unlocked(rc));
                rec_arr.push(&rd);
            }
            d.set("recollections", rec_arr.to_variant());

            // 5. H 场景回想（第二部独立第 5 页签：19 段含 `cg_thum_*` 缩略图映射）
            let mut hrec_arr = Array::<Dictionary>::new();
            for (idx, rc) in core.profile.h_recollections.iter().enumerate() {
                let mut rd = Dictionary::new();
                rd.set("index", idx as i64);
                rd.set("id", rc.id as i64);
                rd.set("hero_group", rc.hero_group);
                rd.set("title", rc.title);
                rd.set("script_name", rc.script_name);
                rd.set("kaisou_id", rc.kaisou_id as i64);
                rd.set("thumb_cg_hint", rc.thumb_cg_hint);
                rd.set("btn_hg3_asset", rc.btn_hg3_asset);
                rd.set("btn_entry_normal", rc.btn_entry_normal as i64);
                rd.set("btn_entry_hover", rc.btn_entry_hover as i64);
                rd.set("is_hscene", rc.is_hscene);
                rd.set("unlocked", gs.is_recollection_unlocked(rc));
                hrec_arr.push(&rd);
            }
            d.set("h_recollections", hrec_arr.to_variant());
            d.set("has_hscene_tab", core.profile.has_hscene_tab);
            d
        }))
        .unwrap_or_default()
    }

    /// CPU 侧解码 CG 并当场等比缩至 `<= max_w × max_h`（默认 `208×117`），立即释放原图 RGBA，绝不进入 LRU。
    #[func]
    pub fn load_cg_thumbnail_texture(
        &self,
        asset_name: GString,
        max_w: i64,
        max_h: i64,
    ) -> Option<Gd<ImageTexture>> {
        let name = asset_name.to_string();
        let mw = max_w.clamp(32, 512) as u32;
        let mh = max_h.clamp(18, 288) as u32;
        catch_unwind(AssertUnwindSafe(|| {
            let core = self.core.as_ref()?;
            let (w, h, rgba) =
                decode_cg_thumbnail_rgba(&core.vfs, &name, mw, mh, &core.profile).ok()?;
            upload_rgba_and_drop_cpu(w, h, rgba)
        }))
        .ok()
        .flatten()
    }

    /// 解码单张全屏 CG 差分并直接上传为临时 `ImageTexture`（强制不入 LRU，切图/退出即毁）。
    #[func]
    pub fn load_cg_fullscreen_texture(&self, asset_name: GString) -> Dictionary {
        let name = asset_name.to_string();
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<Dictionary, String> {
            let core = self
                .core
                .as_ref()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            let sprite = decode_cg_fullscreen_rgba(&core.vfs, &name, &core.profile)
                .map_err(|e| format!("全屏 CG 解码失败 ({name}): {e}"))?;
            let pw = sprite.pixel_w;
            let ph = sprite.pixel_h;
            let lw = sprite.logical_w;
            let lh = sprite.logical_h;
            let tex = upload_rgba_and_drop_cpu(pw, ph, sprite.rgba)
                .ok_or_else(|| format!("全屏 CG 上传失败 ({name})"))?;
            let mut d = Dictionary::new();
            d.set("ok", true);
            d.set("texture", tex.to_variant());
            d.set("pixel_w", pw as i64);
            d.set("pixel_h", ph as i64);
            d.set("logical_w", lw as i64);
            d.set("logical_h", lh as i64);
            Ok(d)
        }));
        match res {
            Ok(Ok(d)) => d,
            Ok(Err(e)) => {
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error", e.as_str());
                d
            }
            Err(_) => {
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error", "load_cg_fullscreen_texture 发生 Panic");
                d
            }
        }
    }

    /// 设置指定角色语音独立音量，同步写入全局 `#670..=695` 并原子落盘。
    #[func]
    pub fn set_char_volume(&mut self, char_id: i64, volume: f64) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref mut core) = self.core {
                let cid = char_id as i32;
                let v = (volume as f32).clamp(0.0, 1.0);
                core.vm.global_state.prefs.char_volumes.insert(cid, v);
                core.vm
                    .global_state
                    .sync_char_volumes_to_global_vars(&core.profile);
                let _ = core.save_mgr.save_global_state(&core.vm.global_state);
            }
        }));
    }

    /// 设置指定角色语音独立开关，同步写入全局 `#760..=770`（如当前 Profile 绑定）并原子落盘。
    #[func]
    pub fn set_char_enabled(&mut self, char_id: i64, enabled: bool) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref mut core) = self.core {
                core.vm
                    .global_state
                    .prefs
                    .char_enabled
                    .insert(char_id as i32, enabled);
                core.vm
                    .global_state
                    .sync_char_volumes_to_global_vars(&core.profile);
                let _ = core.save_mgr.save_global_state(&core.vm.global_state);
            }
        }));
    }

    /// 查询指定角色音轨当前有效音量（`master * voice * char_vol`，供表现层设置音量）。
    #[func]
    pub fn get_effective_voice_volume(&self, char_id: i64) -> f64 {
        catch_unwind(AssertUnwindSafe(|| {
            self.core
                .as_ref()
                .map(|c| c.vm.global_state.effective_voice_volume(char_id as i32) as f64)
                .unwrap_or(1.0)
        }))
        .unwrap_or(1.0)
    }

    /// 为分支挂起刚写入的最新 Auto 槽补写 `192×108` 纯舞台 JPEG 缩略图（不重复占槽、不改 `last_saved_slot`）。
    #[func]
    pub fn update_latest_auto_thumbnail(&mut self, thumb_jpeg: PackedByteArray) -> bool {
        let thumb_vec: Vec<u8> = thumb_jpeg.as_slice().to_vec();
        if thumb_vec.is_empty() {
            return false;
        }
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref core) = self.core else {
                return false;
            };
            if core.vm.is_save_blocked() {
                return false;
            }
            let Some(ref key) = core.vm.global_state.latest_auto_slot else {
                return false;
            };
            let Some(num_s) = key.strip_prefix("auto_s").or_else(|| key.strip_prefix("auto_")) else {
                return false;
            };
            let Ok(idx) = num_s.parse::<u8>() else {
                return false;
            };
            core.save_mgr
                .write_slot_thumbnail(SaveSlotId::Auto { slot: idx }, &thumb_vec)
                .unwrap_or(false)
        }))
        .unwrap_or(false)
    }

    /// 设置“切句中断语音”开关并立即原子落盘。
    #[func]
    pub fn set_cut_voice_on_advance(&mut self, enabled: bool) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref mut core) = self.core {
                core.vm.global_state.prefs.cut_voice_on_advance = enabled;
                let _ = core.save_mgr.save_global_state(&core.vm.global_state);
            }
        }));
    }

    /// 立即落盘保存 `GlobalState`（供“结束游戏”或设置页关闭前调用）。
    #[func]
    pub fn save_global_state(&mut self) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            let Some(ref core) = self.core else {
                return false;
            };
            core.save_mgr
                .save_global_state(&core.vm.global_state)
                .is_ok()
        }))
        .unwrap_or(false)
    }

    /// 原生进程级立即退出（用于 iOS / TrollStore 平台规避 Godot `get_tree().quit()` 空操作与 `OS.kill()` 不可靠问题）。
    ///
    /// 调用前会再次同步原子落盘 `GlobalState`，确认进度无损后直接调用标准 POSIX `std::process::exit(code)`。
    #[func]
    pub fn force_exit_process(&mut self, code: i32) {
        let _ = self.save_global_state();
        std::process::exit(code);
    }

    /// 主线程纹理获取/上传接口（优先命中 160MB GPU LRU → 命中后台预取池 → 同步解码，上传即 `drop(rgba)`）。
    #[func]
    pub fn acquire_slot_texture(&mut self, slot_key: GString, asset_spec: GString) -> Dictionary {
        let slot_s = slot_key.to_string();
        let asset_s = asset_spec.to_string();
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<Dictionary, String> {
            let core = self
                .core
                .as_ref()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;

            // 若当前已提交舞台为该槽位声明了自定义尺寸纯色块（如 `$80000000 512 288`），
            // 透传其尺寸并构造含尺寸后缀的独立缓存键，避免与全屏纯色块串图。
            let solid_rect = LayerKey::from_id_string(&slot_s)
                .and_then(|k| core.vm.stage().committed.get(&k))
                .filter(|st| st.asset.eq_ignore_ascii_case(&asset_s))
                .and_then(|st| st.solid_rect);
            let cache_key = match solid_rect {
                Some((argb, w, h)) => format!("{}#{argb:08x}_{w}x{h}", asset_s.trim()),
                None => asset_s.clone(),
            };

            // 1. 先查主线程 GPU LRU
            if let Some((tex, meta)) = self.tex_lru.get_for_slot(&slot_s, &cache_key) {
                return Ok(build_texture_response(tex, &meta, true));
            }

            // 2. 尝试零等待取走纯 Rust 后台预取线程已完成合成的 ComposedSprite
            let composed = if solid_rect.is_none() {
                if let Some(ready) = core.prefetch.take_ready(&asset_s) {
                    ready
                } else {
                    compose_sprite_from_vfs(&core.vfs, &asset_s, None, &core.profile)
                        .map_err(|e| format!("图像合成失败 ({asset_s}): {e}"))?
                }
            } else {
                compose_sprite_from_vfs(&core.vfs, &asset_s, solid_rect, &core.profile)
                    .map_err(|e| format!("图像合成失败 ({asset_s}): {e}"))?
            };

            // 4. 在主线程构造 Godot ImageTexture 后立即 `drop(rgba)` 释放 CPU 像素缓冲
            let (tex, meta) = upload_and_drop_cpu_pixels(composed)
                .ok_or_else(|| format!("GPU ImageTexture 上传失败: {asset_s}"))?;
            self.tex_lru
                .insert_for_slot(&slot_s, &cache_key, tex.clone(), meta.clone());
            Ok(build_texture_response(tex, &meta, false))
        }));

        match res {
            Ok(Ok(dict)) => dict,
            Ok(Err(e)) => {
                self.emit_error("TEXTURE_LOAD", &e);
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error", e.as_str());
                d
            }
            Err(_) => {
                self.emit_error("PANIC", "acquire_slot_texture 发生 Panic 已被拦截");
                let mut d = Dictionary::new();
                d.set("ok", false);
                d
            }
        }
    }

    /// 加载 UI `.hg3` 中指定 `entry_id` 的纹理与原始画布偏移（优先命中 `UPDATE01.INT` 汉化 UI 覆写）。
    #[func]
    pub fn load_ui_hg3_entry(&mut self, asset_name: GString, entry_id: i64) -> Dictionary {
        let name = asset_name.to_string();
        let eid = entry_id as i32;
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<Dictionary, String> {
            let core = self
                .core
                .as_ref()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            let cache_key = format!("{}#{eid}", name.trim().to_ascii_lowercase());
            if let Some((tex, meta)) = self.ui_tex_cache.get(&cache_key) {
                return Ok(build_ui_tex_response(tex.clone(), meta));
            }
            let decoded = decode_hg3_entry_rgba(&core.vfs, &name, eid)
                .map_err(|e| format!("UI HG-3 加载失败 ({name}#{eid}): {e}"))?;
            let (tex, meta) = upload_ui_entry_and_drop_cpu(decoded)
                .ok_or_else(|| format!("UI 纹理上传失败 ({name}#{eid})"))?;
            self.ui_tex_cache
                .insert(cache_key, (tex.clone(), meta.clone()));
            Ok(build_ui_tex_response(tex, &meta))
        }));
        match res {
            Ok(Ok(d)) => d,
            Ok(Err(e)) => {
                let mut d = Dictionary::new();
                d.set("ok", false);
                d.set("error", e.as_str());
                d
            }
            Err(_) => {
                self.emit_error("PANIC", "load_ui_hg3_entry 发生 Panic 已被拦截");
                let mut d = Dictionary::new();
                d.set("ok", false);
                d
            }
        }
    }

    /// 加载灰度擦除遮罩纹理（如 `wipe03b` -> `image/wipe03b.hg3`），供 `gl_compatibility` 转场 Shader 采样。
    #[func]
    pub fn load_wipe_mask_texture(&mut self, mask_name: GString) -> Option<Gd<ImageTexture>> {
        let name = mask_name.to_string().trim().to_ascii_lowercase();
        if name.is_empty() {
            return None;
        }
        catch_unwind(AssertUnwindSafe(|| {
            if let Some((tex, _)) = self.wipe_mask_cache.get(&name) {
                return Some(tex.clone());
            }
            let core = self.core.as_ref()?;
            let decoded = decode_hg3_entry_rgba(&core.vfs, &name, -1).ok()?;
            let bytes_est = (decoded.width as usize)
                .saturating_mul(decoded.height as usize)
                .saturating_mul(4);
            let (tex, _) = upload_ui_entry_and_drop_cpu(decoded)?;
            self.wipe_mask_cache
                .insert(name, (tex.clone(), bytes_est));
            Some(tex)
        }))
        .ok()
        .flatten()
    }

    /// 释放指定舞台 Slot 对纹理的引用（超大 CG `non_lru == true` 在 `ref_count == 0` 时立即销毁）。
    #[func]
    pub fn release_slot_texture(&mut self, slot_key: GString) {
        let s = slot_key.to_string();
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.tex_lru.release_slot(&s);
        }));
    }

    /// 主动清理全部 `ref_count == 0` 的未引用 GPU 纹理与 CPU 预取缓冲（视频起播前 / iOS 内存警告），返回释放 GPU 字节数。
    #[func]
    pub fn purge_unused_textures(&mut self) -> i64 {
        catch_unwind(AssertUnwindSafe(|| {
            if let Some(ref core) = self.core {
                core.prefetch.clear_ready();
            }
            let mask_freed: usize = self.wipe_mask_cache.values().map(|(_, b)| *b).sum();
            self.wipe_mask_cache.clear();
            let lru_freed = self.tex_lru.purge_unused();
            (lru_freed.saturating_add(mask_freed)) as i64
        }))
        .unwrap_or(0)
    }

    /// 返回当前 GPU LRU 估算显存字节数。
    #[func]
    pub fn get_gpu_cache_bytes(&self) -> i64 {
        catch_unwind(AssertUnwindSafe(|| self.tex_lru.total_bytes() as i64)).unwrap_or(0)
    }

    /// 主线程加载音频流（`category`: `"bgm"` / `"se"` / `"pcm"`），BGM 自动启用整曲循环。
    #[func]
    pub fn load_audio_stream(
        &mut self,
        category: GString,
        asset_name: GString,
    ) -> Option<Gd<AudioStreamOggVorbis>> {
        let cat = category.to_string().trim().to_ascii_lowercase();
        let name = asset_name.to_string().trim().to_ascii_lowercase();
        catch_unwind(AssertUnwindSafe(|| {
            let core = self.core.as_ref()?;
            let mut candidates = Vec::new();
            let with_ext = if name.ends_with(".ogg") {
                name.clone()
            } else {
                format!("{name}.ogg")
            };
            if !cat.is_empty() {
                candidates.push(format!("{cat}/{with_ext}"));
            }
            candidates.push(with_ext);
            let bytes = candidates
                .iter()
                .find_map(|p| core.vfs.read_bytes(p).ok())?;
            let packed = PackedByteArray::from(bytes.as_slice());
            let mut stream = AudioStreamOggVorbis::load_from_buffer(&packed)?;
            if cat == "bgm" {
                stream.set_loop(true);
            }
            Some(stream)
        }))
        .ok()
        .flatten()
    }

    /// 内部公共执行封装：统一包裹 Panic 防火墙、自动存档与 Wait 点前瞻预取。
    fn run_vm_op<F>(&mut self, code: &str, op: F) -> Dictionary
    where
        F: FnOnce(&mut EngineCore) -> cs2_core::Result<VmTickDelta>,
    {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<VmTickDelta, String> {
            let core = self
                .core
                .as_mut()
                .ok_or_else(|| "引擎尚未初始化".to_string())?;
            op(core).map_err(|e| e.to_string())
        }));

        match res {
            Ok(Ok(delta)) => self.post_process_delta(delta),
            Ok(Err(e)) => self.error_delta(code, &e),
            Err(_) => self.error_delta("PANIC", &format!("{code} 发生 Panic 已被防火墙拦截")),
        }
    }

    fn post_process_delta(&mut self, delta: VmTickDelta) -> Dictionary {
        if let Some(ref mut core) = self.core {
            // 1. 分支挂起自动写入 Auto-Save 槽（回想与戴夫沙箱下强制跳过，严防串档）
            if delta.auto_save_requested && !core.vm.is_save_blocked() {
                let idx = core.vm.global_state.next_auto_index % (core.profile.slots_per_page as u8);
                let slot_id = SaveSlotId::Auto { slot: idx };
                let data = core.vm.export_save_data(slot_id.key());
                core.vm.global_state.next_auto_index =
                    (idx + 1) % (core.profile.slots_per_page as u8);
                let _ = core
                    .save_mgr
                    .save_slot(slot_id, &data, &mut core.vm.global_state);
            }

            // 2. 自动释放本帧被移除或已不在当前 committed 舞台中的过时槽位纹理引用（触发 non_lru 超大 CG 离场即毁）
            for removed_key in &delta.stage_delta.removed {
                let id_s = removed_key.id_string();
                self.tex_lru.release_slot(&id_s);
            }
            let committed = &core.vm.stage().committed;
            for bound_slot in self.tex_lru.bound_slot_keys() {
                if let Some(lk) = LayerKey::from_id_string(&bound_slot) {
                    if !committed.contains_key(&lk) {
                        self.tex_lru.release_slot(&bound_slot);
                    }
                }
            }

            // 3. 在 Wait 点安全前瞻 5~12 条指令，投递给纯 Rust 后台线程预解码
            if matches!(
                delta.state,
                Some(VmRunState::WaitingClick) | Some(VmRunState::WaitingChoice { .. })
            ) {
                let upcoming = core.vm.peek_upcoming_image_assets(12);
                core.prefetch.enqueue_assets(&upcoming);
            }
        }

        delta_to_godot_dict(&delta, self.core.as_ref().map(|c| c.vm.chapter_title()).unwrap_or(""))
    }

    fn emit_error(&mut self, code: &str, message: &str) {
        self.last_error = format!("[{code}] {message}");
        godot_error!("Cs2Runtime::{code}: {message}");
        let c = GString::from(code);
        let m = GString::from(message);
        self.base_mut()
            .emit_signal("runtime_error", &[c.to_variant(), m.to_variant()]);
    }

    fn error_delta(&mut self, code: &str, message: &str) -> Dictionary {
        self.emit_error(code, message);
        let mut d = Dictionary::new();
        d.set("ok", false);
        d.set("error_code", code);
        d.set("error_message", message);
        d.set("dirty_mask", 0i64);
        d
    }
}

fn upload_rgba_and_drop_cpu(width: u32, height: u32, rgba: Vec<u8>) -> Option<Gd<ImageTexture>> {
    if width == 0 || height == 0 || rgba.is_empty() {
        return None;
    }
    let packed = PackedByteArray::from(rgba.as_slice());
    drop(rgba);
    let img = Image::create_from_data(width as i32, height as i32, false, Format::RGBA8, &packed)?;
    drop(packed);
    ImageTexture::create_from_image(&img)
}

fn upload_ui_entry_and_drop_cpu(entry: UiEntryRgba) -> Option<(Gd<ImageTexture>, UiTexMeta)> {
    let UiEntryRgba {
        entry_id,
        width,
        height,
        offset_x,
        offset_y,
        canvas_w,
        canvas_h,
        rgba,
    } = entry;
    let tex = upload_rgba_and_drop_cpu(width, height, rgba)?;
    Some((
        tex,
        UiTexMeta {
            entry_id,
            width,
            height,
            offset_x,
            offset_y,
            canvas_w,
            canvas_h,
        },
    ))
}

fn build_ui_tex_response(tex: Gd<ImageTexture>, meta: &UiTexMeta) -> Dictionary {
    let mut d = Dictionary::new();
    d.set("ok", true);
    d.set("texture", tex.to_variant());
    d.set("entry_id", meta.entry_id as i64);
    d.set("width", meta.width as i64);
    d.set("height", meta.height as i64);
    d.set("offset_x", meta.offset_x as i64);
    d.set("offset_y", meta.offset_y as i64);
    d.set("canvas_w", meta.canvas_w as i64);
    d.set("canvas_h", meta.canvas_h as i64);
    d
}

/// 在 Godot 主线程把 `ComposedSprite.rgba` 上传为 `ImageTexture`，并立刻显式 `drop(rgba)` 释放 CPU 内存！
fn upload_and_drop_cpu_pixels(
    sprite: ComposedSprite,
) -> Option<(Gd<ImageTexture>, CachedTextureMeta)> {
    let ComposedSprite {
        bbox_x,
        bbox_y,
        logical_w,
        logical_h,
        anchor_x,
        anchor_y,
        base_x,
        base_y,
        pixel_w,
        pixel_h,
        pixel_scale,
        non_lru,
        ats_anchors,
        rgba,
        ..
    } = sprite;

    if pixel_w == 0 || pixel_h == 0 || rgba.is_empty() {
        return None;
    }
    let packed = PackedByteArray::from(rgba.as_slice());
    // CPU 原始像素立即释放，严禁与 GPU 纹理双份滞留内存
    drop(rgba);

    let img = Image::create_from_data(
        pixel_w as i32,
        pixel_h as i32,
        false,
        Format::RGBA8,
        &packed,
    )?;
    drop(packed);

    let tex = ImageTexture::create_from_image(&img)?;
    let meta = CachedTextureMeta {
        logical_w,
        logical_h,
        pixel_w,
        pixel_h,
        bbox_x,
        bbox_y,
        anchor_x,
        anchor_y,
        base_x,
        base_y,
        pixel_scale,
        non_lru,
        ats_anchors,
    };
    Some((tex, meta))
}

fn build_texture_response(
    tex: Gd<ImageTexture>,
    meta: &CachedTextureMeta,
    cache_hit: bool,
) -> Dictionary {
    let mut d = Dictionary::new();
    d.set("ok", true);
    d.set("cache_hit", cache_hit);
    d.set("texture", tex.to_variant());
    d.set("logical_w", meta.logical_w as i64);
    d.set("logical_h", meta.logical_h as i64);
    d.set("pixel_w", meta.pixel_w as i64);
    d.set("pixel_h", meta.pixel_h as i64);
    d.set("bbox_x", meta.bbox_x as i64);
    d.set("bbox_y", meta.bbox_y as i64);
    d.set("anchor_x", meta.anchor_x as i64);
    d.set("anchor_y", meta.anchor_y as i64);
    d.set("base_x", meta.base_x as i64);
    d.set("base_y", meta.base_y as i64);
    d.set("pixel_scale", meta.pixel_scale as f64);
    d.set("non_lru", meta.non_lru);

    let mut ats_arr = Array::<Dictionary>::new();
    for a in &meta.ats_anchors {
        let mut ad = Dictionary::new();
        ad.set("tag_name", a.tag_name.as_str());
        ad.set("ats_id", a.ats_id as i64);
        ad.set("canvas_x", a.canvas_x as i64);
        ad.set("canvas_y", a.canvas_y as i64);
        ad.set("local_x", a.local_x as i64);
        ad.set("local_y", a.local_y as i64);
        ad.set("width", a.width as i64);
        ad.set("height", a.height as i64);
        ats_arr.push(&ad);
    }
    d.set("ats_anchors", ats_arr.to_variant());
    d
}

fn delta_to_godot_dict(delta: &VmTickDelta, chapter_title: &str) -> Dictionary {
    let mut d = Dictionary::new();
    d.set("ok", true);
    d.set("dirty_mask", delta.dirty_mask as i64);
    d.set("chapter_title", chapter_title);
    d.set("speaker", delta.speaker.as_str());
    d.set("plain_text", delta.richtext.plain_text.as_str());
    d.set("novel_mode", delta.novel_mode);
    d.set("window_mode", delta.window_mode.as_str());
    d.set(
        "is_meswnd02",
        !delta.novel_mode && delta.window_mode.eq_ignore_ascii_case("meswnd02"),
    );
    d.set(
        "is_hmwnd",
        !delta.novel_mode && delta.window_mode.eq_ignore_ascii_case("meswnd_h"),
    );
    d.set("frame_visible", delta.frame_visible);
    d.set("is_current_read", delta.is_current_read);
    d.set("auto_save_requested", delta.auto_save_requested);
    if let Some(ref fes) = delta.fes_event {
        d.set("fes_event", fes.as_str());
    }
    if let Some(ref ec) = delta.eyecatch {
        d.set("eyecatch", eyecatch_to_dict(ec).to_variant());
    }

    // 状态字段编码
    match &delta.state {
        Some(VmRunState::Idle) | None => d.set("state", "idle"),
        Some(VmRunState::WaitingClick) => d.set("state", "waiting_click"),
        Some(VmRunState::WaitingChoice {
            choice_seq,
            fes_name,
            options,
        }) => {
            d.set("state", "waiting_choice");
            d.set("choice_seq", *choice_seq as i64);
            d.set("choice_fes", fes_name.as_deref().unwrap_or(""));
            let mut carr = Array::<Dictionary>::new();
            for (idx, opt) in options.iter().enumerate() {
                let mut cd = Dictionary::new();
                cd.set("index", idx as i64);
                cd.set("raw_id", opt.raw_id as i64);
                cd.set("target_script", opt.target_script.as_str());
                cd.set("label", opt.label.as_str());
                carr.push(&cd);
            }
            d.set("choices", carr.to_variant());
        }
        Some(VmRunState::WaitingTimer {
            remaining_ms,
            skippable,
        }) => {
            d.set("state", "waiting_timer");
            d.set("remaining_ms", *remaining_ms as i64);
            d.set("skippable", *skippable);
        }
        Some(VmRunState::WaitingMovie {
            name,
            skippable,
            volume,
        }) => {
            d.set("state", "waiting_movie");
            d.set("movie_name", name.as_str());
            d.set("movie_skippable", *skippable);
            d.set("movie_volume", *volume as i64);
        }
        Some(VmRunState::WaitingEyecatch(ec)) => {
            d.set("state", "waiting_eyecatch");
            d.set("eyecatch", eyecatch_to_dict(ec).to_variant());
        }
        Some(VmRunState::WaitingFes { name }) => {
            d.set("state", "waiting_fes");
            d.set("fes_name", name.as_str());
        }
        Some(VmRunState::EndedToTitle) => d.set("state", "ended_to_title"),
        Some(VmRunState::EndedRecollection) => d.set("state", "ended_recollection"),
        Some(VmRunState::EndedToDaveSelect) => d.set("state", "ended_to_dave_select"),
    }

    // 富文本 IR spans
    let mut spans_arr = Array::<Dictionary>::new();
    for sp in &delta.richtext.spans {
        let mut sd = Dictionary::new();
        match sp {
            TextSpan::Text {
                text,
                color_rgb,
                font_size_delta,
                align,
            } => {
                sd.set("kind", "text");
                sd.set("text", text.as_str());
                if let Some(rgb) = color_rgb {
                    sd.set("color_rgb", *rgb as i64);
                }
                sd.set("font_size_delta", *font_size_delta as i64);
                let align_s = match align {
                    TextAlign::Left => "left",
                    TextAlign::Center => "center",
                    TextAlign::Right => "right",
                };
                sd.set("align", align_s);
            }
            TextSpan::Ruby {
                base,
                ruby,
                color_rgb,
                font_size_delta,
            } => {
                sd.set("kind", "ruby");
                sd.set("base", base.as_str());
                sd.set("ruby", ruby.as_str());
                if let Some(rgb) = color_rgb {
                    sd.set("color_rgb", *rgb as i64);
                }
                sd.set("font_size_delta", *font_size_delta as i64);
            }
            TextSpan::NewLine => sd.set("kind", "newline"),
            TextSpan::WaitClick => sd.set("kind", "wait_click"),
            TextSpan::PauseMs(ms) => {
                sd.set("kind", "pause");
                sd.set("ms", *ms as i64);
            }
            TextSpan::ClearPage => sd.set("kind", "clear_page"),
        }
        spans_arr.push(&sd);
    }
    d.set("richtext_spans", spans_arr.to_variant());

    // 舞台增量 Delta
    d.set(
        "stage_delta",
        stage_delta_to_godot_dict(&delta.stage_delta).to_variant(),
    );

    // 音频增量队列
    let mut audio_arr = Array::<Dictionary>::new();
    for ad in &delta.audio_deltas {
        let mut m = Dictionary::new();
        match ad {
            AudioDelta::PlayBgm {
                name,
                volume,
                fade_ms,
                loop_all,
            } => {
                m.set("op", "play_bgm");
                m.set("name", name.as_str());
                m.set("volume", *volume as f64);
                m.set("fade_ms", *fade_ms as i64);
                m.set("loop_all", *loop_all);
            }
            AudioDelta::StopBgm { fade_ms } => {
                m.set("op", "stop_bgm");
                m.set("fade_ms", *fade_ms as i64);
            }
            AudioDelta::SetBgmVolume { volume, fade_ms } => {
                m.set("op", "set_bgm_volume");
                m.set("volume", *volume as f64);
                m.set("fade_ms", *fade_ms as i64);
            }
            AudioDelta::PlaySe {
                slot,
                name,
                looping,
                volume,
                fade_ms,
            } => {
                m.set("op", "play_se");
                m.set("slot", *slot as i64);
                m.set("name", name.as_str());
                m.set("looping", *looping);
                m.set("volume", *volume as f64);
                m.set("fade_ms", *fade_ms as i64);
            }
            AudioDelta::StopSe { slot, fade_ms } => {
                m.set("op", "stop_se");
                m.set("slot", slot.map(|s| s as i64).unwrap_or(-1));
                m.set("fade_ms", *fade_ms as i64);
            }
            AudioDelta::SetSeVolume {
                slot,
                volume,
                fade_ms,
            } => {
                m.set("op", "set_se_volume");
                m.set("slot", *slot as i64);
                m.set("volume", *volume as f64);
                m.set("fade_ms", *fade_ms as i64);
            }
            AudioDelta::PlayVoice {
                name,
                channel_id,
                interrupt_prev,
            } => {
                m.set("op", "play_voice");
                m.set("name", name.as_str());
                m.set("channel_id", *channel_id as i64);
                m.set("interrupt_prev", *interrupt_prev);
            }
            AudioDelta::StopVoice => {
                m.set("op", "stop_voice");
            }
        }
        audio_arr.push(&m);
    }
    d.set("audio_deltas", audio_arr.to_variant());

    d
}

fn eyecatch_to_dict(ec: &EyecatchDelta) -> Dictionary {
    let mut d = Dictionary::new();
    d.set("style", ec.style.as_str());
    d.set("kind", ec.kind.as_str());
    d.set("bg_name", ec.bg_name.as_str());
    d.set("minute", ec.minute as i64);
    d.set("hour", ec.hour as i64);
    d.set("day", ec.day as i64);
    d.set("month", ec.month as i64);
    d.set("year", ec.year as i64);
    d.set("bg_overlay_id", ec.bg_overlay_id as i64);
    d.set("year_display", ec.year_display as i64);
    d.set("place_id", ec.place_id as i64);
    d.set("card_index", ec.card_index as i64);
    d.set("se_name", ec.se_name.as_deref().unwrap_or(""));
    d
}

fn stage_delta_to_godot_dict(sd: &StageCommitDelta) -> Dictionary {
    let mut stage_d = Dictionary::new();
    stage_d.set("changed", sd.changed);
    stage_d.set("continuous_tick", sd.continuous_tick);
    let mut upserted_arr = Array::<Dictionary>::new();
    for (k, st) in &sd.upserted {
        upserted_arr.push(&layer_slot_to_dict(&k.id_string(), st));
    }
    stage_d.set("upserted", upserted_arr.to_variant());
    let mut removed_arr = Array::<GString>::new();
    for rk in &sd.removed {
        removed_arr.push(&GString::from(rk.id_string().as_str()));
    }
    stage_d.set("removed", removed_arr.to_variant());
    if let Some(ref tr) = sd.transition {
        let mut td = Dictionary::new();
        td.set("kind", tr.kind.as_str());
        td.set("mask_name", tr.mask_name.as_deref().unwrap_or(""));
        td.set("duration_ms", tr.duration_ms as i64);
        td.set("reversed", tr.reversed);
        stage_d.set("transition", td.to_variant());
    }
    let mut motions_arr = Array::<Dictionary>::new();
    for m in &sd.motions {
        let mut md = Dictionary::new();
        md.set("slot_key", m.slot_key.id_string().as_str());
        md.set("duration_ms", m.duration_ms as i64);
        match &m.kind {
            SlotMotionKind::Move {
                from_x,
                from_y,
                to_x,
                to_y,
                ease,
            } => {
                md.set("kind", "move");
                md.set("from_x", *from_x as i64);
                md.set("from_y", *from_y as i64);
                md.set("to_x", *to_x as i64);
                md.set("to_y", *to_y as i64);
                md.set("ease", ease.as_str());
            }
            SlotMotionKind::Fade {
                from_alpha,
                to_alpha,
            } => {
                md.set("kind", "fade");
                md.set("from_alpha", *from_alpha as i64);
                md.set("to_alpha", *to_alpha as i64);
            }
            SlotMotionKind::Scale {
                from_sx,
                from_sy,
                to_sx,
                to_sy,
            } => {
                md.set("kind", "scale");
                md.set("from_sx", *from_sx as f64);
                md.set("from_sy", *from_sy as f64);
                md.set("to_sx", *to_sx as f64);
                md.set("to_sy", *to_sy as f64);
            }
            SlotMotionKind::Rot { from_deg, to_deg } => {
                md.set("kind", "rot");
                md.set("from_deg", *from_deg as f64);
                md.set("to_deg", *to_deg as f64);
            }
            SlotMotionKind::Shake {
                amp_x,
                amp_y,
                cycles,
            } => {
                md.set("kind", "shake");
                md.set("amp_x", *amp_x as i64);
                md.set("amp_y", *amp_y as i64);
                md.set("cycles", *cycles as i64);
            }
        }
        motions_arr.push(&md);
    }
    stage_d.set("motions", motions_arr.to_variant());
    stage_d
}

fn layer_slot_to_dict(slot_key: &str, st: &LayerSlotState) -> Dictionary {
    let mut d = Dictionary::new();
    d.set("slot_key", slot_key);
    d.set("asset", st.asset.as_str());
    d.set("x", st.x as i64);
    d.set("y", st.y as i64);
    d.set("base_x", st.base_x as i64);
    d.set("base_y", st.base_y as i64);
    d.set("scale_x", st.scale_x as f64);
    d.set("scale_y", st.scale_y as f64);
    d.set("rot_deg", st.rot_deg as f64);
    d.set("alpha", st.alpha as i64);
    d.set("visible", st.visible);
    d.set("z_order", st.z_order as i64);
    d.set("tone_r", st.tone_rgb[0] as f64);
    d.set("tone_g", st.tone_rgb[1] as f64);
    d.set("tone_b", st.tone_rgb[2] as f64);
    let cm_str = match st.color_mode {
        ColorMode::Normal => "normal",
        ColorMode::Sepia => "sepia",
        ColorMode::Mono => "mono",
        ColorMode::Negative => "negative",
    };
    d.set("color_mode", cm_str);
    d.set("blur_x", st.blur.0 as i64);
    d.set("blur_y", st.blur.1 as i64);
    d.set(
        "has_parent_plane",
        st.parent_plane.map(|p| p > 0).unwrap_or(false),
    );
    if let Some((argb, w, h)) = st.solid_rect {
        d.set("solid_argb", argb as i64);
        d.set("solid_w", w as i64);
        d.set("solid_h", h as i64);
    }
    if let Some(ref vid) = st.video_asset {
        d.set("video_asset", vid.as_str());
    }
    d.set("video_playing", st.video_playing);
    d.set("video_loop", st.video_loop);
    if let Some([cx, cy, cw, ch]) = st.clip_rect {
        d.set("has_clip_rect", true);
        d.set("clip_x", cx as f64);
        d.set("clip_y", cy as f64);
        d.set("clip_w", cw as f64);
        d.set("clip_h", ch as f64);
    } else {
        d.set("has_clip_rect", false);
    }
    d
}

/// 避免未用 import 警告
#[allow(dead_code)]
fn _keep_path(_p: &Path) {}
