//! 第二部《灰色的迷宫》Batch 1 核心层全量验收测试套件。
//!
//! 覆盖蓝图全部 Batch 1 硬门禁：
//! 1. 全量 719 张 EVB 汉化 PNG 1:1 宽高校验与原 `.hg3` `stdinfo`/`ats` 100% 保留实测（多线程并行）；
//! 2. 11 路角色语音路由（修复 `("mob", 11)` 截胡与 `cid=2` `oth` 污染）、`nametable.csv` 163 对 `亂/亃` 归一、`$760..770` 开关同步；
//! 3. 6 处 `spline`/`mcspline` 实盘执行零贴图报错与连续动画求值；
//! 4. `window_mode`（`meswnd`/`meswnd02`/`novel`）状态流转、存读档恢复与 `dave_select_00.cst` 场景标题定向修复；
//! 5. 10 System Voice + `$814=1..29` + `$1001` 戴夫双语音切换 + `char_id==6` G1/G2 彻底解耦；
//! 6. 完整 G2 Profile（63 BGM / 8 影片 / 86 剧情回想 / 19 H 回想 / 33 短篇 / 22 页签 176 槽）+ `VarGte`/`VarBit`/`AnyOf`/`AllOf` 解锁谓词 + `#540` H 回想沙箱退出。

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use cs2_core::audio::VoiceChannelRouter;
use cs2_core::config::parse_nametable_csv;
use cs2_core::cst::{tokenize_cs2_command, CatScene, CstEntryKind};
use cs2_core::encoding::EncodingPolicy;
use cs2_core::evb::EvbArchive;
use cs2_core::hg3::{Hg3DecodeOptions, Hg3Image};
use cs2_core::profile::{mount_game_vfs, GameId, GameMountConfig, UnlockPredicate};
use cs2_core::save::{GlobalState, SaveSlotId};
use cs2_core::stage::{
    compose_sprite_from_vfs, decode_hg3_entry_rgba, decode_png_rgba8, ContinuousAnim, LayerGroup,
    LayerKey,
};
use cs2_core::text_fix::ControlCodeCheckMode;
use cs2_core::vfs::Cs2Vfs;
use cs2_core::vm::{CatSceneVm, VmRunState};

const G2_FULL_ROOT: &str = r"U:\anti\yz\raw_games\灰色的迷宫\灰色的迷宫";

fn mount_g2_full() -> Option<Arc<Cs2Vfs>> {
    let root = Path::new(G2_FULL_ROOT);
    if !root.join("Grisaia2_cn.cpk").is_file() || !root.join("image.int").is_file() {
        return None;
    }
    let (vfs, _) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia2,
        game_root: root.to_path_buf(),
        exe_path: None,
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: true,
    })
    .expect("第二部完整只读原盘挂载失败");
    Some(Arc::new(vfs))
}

/// 门禁 1：多线程全量验收 `Grisaia2_cn.cpk` 内全部 719 张汉化 PNG 覆写：
/// - 尺寸与原 `.hg3` `stdinfo` 1:1 匹配；
/// - `decode_hg3_entry_rgba` 与 `compose_sprite_from_vfs` 100% 保留原 `.hg3` `stdinfo`（含 416 张 `offset!=0` 与 442 张 `base!=0`）与 `atsXXXX` 锚点；
/// - RGBA 像素与 EVB 汉化 PNG 100% 一致。
#[test]
fn test_g2_evb_all_719_png_overrides_preserve_hg3_stdinfo_and_ats() {
    let Some(vfs) = mount_g2_full() else {
        eprintln!("[跳过] 未检测到第二部原盘目录: {G2_FULL_ROOT}");
        return;
    };
    assert_eq!(vfs.open_container_fds(), 0, "运行期常驻容器 FD 必须恒为 0");
    assert!(
        vfs.mapped_container_count() >= 18,
        "完整原盘应映射 >=18 个容器，实际 {}",
        vfs.mapped_container_count()
    );

    let evb = Arc::new(EvbArchive::open(&Path::new(G2_FULL_ROOT).join("Grisaia2_cn.cpk")).unwrap());
    let png_entries: Vec<(usize, String, String, u32, usize)> = evb
        .entries()
        .iter()
        .enumerate()
        .filter_map(|(idx, e)| {
            if !e.key.starts_with("_pic/") || !e.key.ends_with(".png") {
                return None;
            }
            let parts: Vec<&str> = e.key.split('/').collect();
            if parts.len() != 3 {
                return None;
            }
            let asset = parts[1].to_string();
            let fname = parts[2].strip_suffix(".png")?;
            let prefix = format!("{asset}_");
            let rest = fname.strip_prefix(&prefix)?;
            let (eid_s, frame_s) = rest.rsplit_once('_')?;
            let eid: u32 = eid_s.parse().ok()?;
            let frame: usize = frame_s.parse().ok()?;
            Some((idx, e.key.clone(), asset, eid, frame))
        })
        .collect();

    assert_eq!(
        png_entries.len(),
        719,
        "第二部 EVB 汉化 PNG 总数应精确为 719 张"
    );

    let profile = GameId::Grisaia2.profile();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let chunk_sz = (png_entries.len() + threads - 1) / threads;

    let mut total_offset_nonzero = 0usize;
    let mut total_base_nonzero = 0usize;
    let mut total_composed_checked = 0usize;
    let mut errors: Vec<String> = Vec::new();

    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for chunk in png_entries.chunks(chunk_sz.max(1)) {
            let vfs_c = Arc::clone(&vfs);
            let evb_c = Arc::clone(&evb);
            handles.push(scope.spawn(move || {
                let mut local_errs = Vec::new();
                let mut local_off_nz = 0usize;
                let mut local_base_nz = 0usize;
                let mut local_comp = 0usize;
                let meta_opts = Hg3DecodeOptions {
                    decode_pixels: false,
                    downsample_oversized: false,
                };
                for (evb_idx, key, asset, eid, frame) in chunk {
                    if *frame != 0 {
                        local_errs.push(format!("{key}: 发现非 0 帧 frame={frame}"));
                        continue;
                    }
                    let png_slice = evb_c.slice_by_index(*evb_idx).unwrap();
                    let (pw, ph, png_rgba) = match decode_png_rgba8(png_slice) {
                        Ok(v) => v,
                        Err(e) => {
                            local_errs.push(format!("{key}: PNG 解码失败: {e}"));
                            continue;
                        }
                    };

                    // 读取原盘 .hg3 元数据作为真源参照
                    let hg3_bytes = match vfs_c.read_bytes(&format!("image/{asset}.hg3")) {
                        Ok(b) => b,
                        Err(e) => {
                            local_errs.push(format!("{key}: 缺少原盘 image/{asset}.hg3: {e}"));
                            continue;
                        }
                    };
                    let meta_img = match Hg3Image::decode_with_options(&hg3_bytes, meta_opts) {
                        Ok(im) => im,
                        Err(e) => {
                            local_errs.push(format!("{key}: HG-3 元数据解析失败: {e}"));
                            continue;
                        }
                    };
                    let Some(orig_entry) = meta_img.entries.iter().find(|e| e.entry_id == *eid)
                    else {
                        local_errs.push(format!("{key}: 原 HG-3 缺少 entry_id={eid}"));
                        continue;
                    };
                    let st = orig_entry.stdinfo;
                    if pw != st.width || ph != st.height {
                        local_errs.push(format!(
                            "{key}: 尺寸不匹配 png={pw}x{ph} vs hg3={}x{}",
                            st.width, st.height
                        ));
                        continue;
                    }
                    if st.offset_x != 0 || st.offset_y != 0 {
                        local_off_nz += 1;
                    }
                    if st.base_x != 0 || st.base_y != 0 {
                        local_base_nz += 1;
                    }

                    // 1. 校验 decode_hg3_entry_rgba：像素 100% 为 EVB PNG 且 stdinfo 100% 保留
                    match decode_hg3_entry_rgba(&vfs_c, asset, *eid as i32) {
                        Ok(ui) => {
                            if ui.width != pw
                                || ui.height != ph
                                || ui.offset_x != st.offset_x
                                || ui.offset_y != st.offset_y
                                || ui.canvas_w != st.canvas_width
                                || ui.canvas_h != st.canvas_height
                                || ui.rgba != png_rgba
                            {
                                local_errs.push(format!(
                                    "{key}: decode_hg3_entry_rgba 元数据或像素覆写不匹配"
                                ));
                            }
                        }
                        Err(e) => {
                            local_errs.push(format!("{key}: decode_hg3_entry_rgba 失败: {e}"));
                        }
                    }

                    // 2. 对首 Entry 命中的资产，校验 compose_sprite_from_vfs 也保留 stdinfo + ats 锚点
                    if meta_img.entries.first().map(|e| e.entry_id) == Some(*eid) {
                        match compose_sprite_from_vfs(&vfs_c, asset, None, &profile) {
                            Ok(sp) => {
                                let orig_ats_cnt = orig_entry
                                    .tags
                                    .iter()
                                    .filter(|t| {
                                        t.tag_name.starts_with("ats") && t.head_bytes.len() >= 20
                                    })
                                    .count();
                                if sp.bbox_x != st.offset_x
                                    || sp.bbox_y != st.offset_y
                                    || sp.base_x != st.base_x
                                    || sp.base_y != st.base_y
                                    || sp.canvas_w != st.canvas_width
                                    || sp.canvas_h != st.canvas_height
                                    || sp.ats_anchors.len() != orig_ats_cnt
                                    || sp.rgba != png_rgba
                                {
                                    local_errs.push(format!(
                                        "{key}: compose_sprite_from_vfs 元数据/ats/像素不匹配"
                                    ));
                                }
                                local_comp += 1;
                            }
                            Err(e) => {
                                local_errs.push(format!(
                                    "{key}: compose_sprite_from_vfs 失败: {e}"
                                ));
                            }
                        }
                    }
                }
                (local_errs, local_off_nz, local_base_nz, local_comp)
            }));
        }
        for h in handles {
            let (le, off_nz, base_nz, comp) = h.join().unwrap();
            errors.extend(le);
            total_offset_nonzero += off_nz;
            total_base_nonzero += base_nz;
            total_composed_checked += comp;
        }
    });

    assert!(
        errors.is_empty(),
        "719 张 EVB PNG 覆写存在 {} 个错误，前 5 个: {:?}",
        errors.len(),
        &errors[..errors.len().min(5)]
    );
    assert_eq!(total_offset_nonzero, 416, "实盘应有 416 张 offset!=0 贴图原样保留");
    assert_eq!(total_base_nonzero, 442, "实盘应有 442 张 base!=0 贴图原样保留");
    assert!(total_composed_checked >= 100, "应通过 compose_sprite_from_vfs 校验 >=100 项首 Entry 资产");
}

/// 门禁 2：第二部 `nametable.csv` 163 对 `0x8179/7A` 归一、11 路全量语音路由（含全部 `mob1/mob2/nya/osu` 语音）与 `$760..770` 开关同步。
#[test]
fn test_g2_voice_routing_all_mob_oth_isolation_and_760_770_sync() {
    let Some(vfs) = mount_g2_full() else {
        eprintln!("[跳过] 未检测到第二部原盘目录: {G2_FULL_ROOT}");
        return;
    };
    let g2_profile = GameId::Grisaia2.profile();
    let g1_profile = GameId::Grisaia1.profile();

    // 1. 验证 EVB nametable.csv 163 对 亂/亃 全部归一为 【/】
    let nt_res = vfs.read_resolved("config/nametable.csv").unwrap();
    assert_eq!(nt_res.encoding, EncodingPolicy::Gb18030);
    let entries = parse_nametable_csv(&nt_res.bytes, nt_res.encoding, None);
    assert!(!entries.is_empty());
    let bracketed_cnt = entries
        .iter()
        .filter(|e| e.display_name.starts_with('【') && e.display_name.ends_with('】'))
        .count();
    let mojibake_cnt = entries
        .iter()
        .filter(|e| e.display_name.contains('亂') || e.display_name.contains('亃'))
        .count();
    assert_eq!(mojibake_cnt, 0, "nametable.csv 不应再残留任何 亂/亃 括号乱码");
    assert_eq!(bracketed_cnt, 163, "nametable.csv 应精准归一全部 163 对 【...】");

    // 2. 验证 VoiceChannelRouter 隔离：cid=2 的 oth 不污染全局，无 ("mob", 11) 截胡
    let router = VoiceChannelRouter::from_profile_and_nametable(&g2_profile, &entries);
    assert_eq!(router.resolve_channel("oth_dummy_001", "奥斯陆"), 9);
    assert_eq!(router.resolve_channel("oth_dummy_002", "【戴夫教授】"), 9);
    assert_eq!(router.resolve_channel("oth_dummy_003", "黑猫"), 10);
    assert_eq!(router.resolve_channel("mob1_amaness1_004", ""), 9);
    assert_eq!(router.resolve_channel("mob2_amaness1_001", ""), 10);
    assert_eq!(router.resolve_channel("nya_makinass4_001", ""), 10);
    assert_eq!(router.resolve_channel("osu_yuj_003_001", ""), 10);
    assert_eq!(router.resolve_channel("jb_ama_001_001", ""), 6);
    assert_eq!(router.resolve_channel("asa_yuj_004_001", ""), 7);
    assert_eq!(router.resolve_channel("kaz_amaness1_001", ""), 8);

    // 3. 扫遍 EVB 全部 216 .cst 内所有 pcm 指令，验证 0 条误落 11 通道，且 mob1/mob2/nya/osu 100% 精准路由
    let evb = EvbArchive::open(&Path::new(G2_FULL_ROOT).join("Grisaia2_cn.cpk")).unwrap();
    let mut total_pcm = 0usize;
    let mut mob_related_count = 0usize;
    for (i, e) in evb.entries().iter().enumerate() {
        if !e.key.ends_with(".cst") {
            continue;
        }
        let raw = evb.slice_by_index(i).unwrap();
        let cst = CatScene::parse(
            &e.raw_path,
            raw,
            EncodingPolicy::Gb18030,
            None,
            None,
            ControlCodeCheckMode::Strict,
        )
        .unwrap();
        for ent in &cst.entries {
            if ent.kind != CstEntryKind::Command {
                continue;
            }
            let toks = tokenize_cs2_command(ent.text.trim());
            if toks.len() >= 2 && toks[0].eq_ignore_ascii_case("pcm") && toks[1] != "0" {
                let vname = toks[1].to_ascii_lowercase();
                let ch = router.resolve_channel(&vname, "");
                assert!(
                    (0..=10).contains(&ch),
                    "G2 语音 {vname} 误落非法通道 {ch}（应在 0..=10）"
                );
                let head = vname.split('_').next().unwrap_or("");
                match head {
                    "yum" => assert_eq!(ch, 0),
                    "ama" => assert_eq!(ch, 1),
                    "mic" => assert_eq!(ch, 2),
                    "mak" => assert_eq!(ch, 3),
                    "sac" => assert_eq!(ch, 4),
                    "chi" => assert_eq!(ch, 5),
                    "jb" => assert_eq!(ch, 6),
                    "asa" => assert_eq!(ch, 7),
                    "kaz" => assert_eq!(ch, 8),
                    "mob1" => {
                        assert_eq!(ch, 9);
                        mob_related_count += 1;
                    }
                    "mob2" | "nya" | "osu" => {
                        assert_eq!(ch, 10);
                        mob_related_count += 1;
                    }
                    _ => {}
                }
                total_pcm += 1;
            }
        }
    }
    assert!(total_pcm >= 13_000, "应扫描 >=13,000 条 G2 语音指令，实际 {total_pcm}");
    assert!(
        mob_related_count >= 2470,
        "mob1/mob2/nya/osu 语音数应 >=2,470，实际 {mob_related_count}"
    );

    // 4. 验证 $670..680 音量与 $760..770 开关同步（且 G1 不写入 $760..770）
    let mut gs2 = GlobalState::new(GameId::Grisaia2);
    gs2.prefs.char_volumes.insert(9, 0.65);
    gs2.prefs.char_enabled.insert(9, false);
    gs2.prefs.char_enabled.insert(10, true);
    gs2.sync_char_volumes_to_global_vars(&g2_profile);
    assert_eq!(gs2.global_vars.get(&679), Some(&65));
    assert_eq!(gs2.global_vars.get(&769), Some(&0));
    assert_eq!(gs2.global_vars.get(&770), Some(&1));
    assert_eq!(gs2.effective_voice_volume(9), 0.0);
    assert!(gs2.effective_voice_volume(10) > 0.9);
    for idx in 760..=770 {
        assert!(gs2.global_vars.contains_key(&idx), "G2 应同步开关变量 ${idx}");
    }

    let mut gs1 = GlobalState::new(GameId::Grisaia1);
    gs1.sync_char_volumes_to_global_vars(&g1_profile);
    for idx in 760..=770 {
        assert!(!gs1.global_vars.contains_key(&idx), "G1 不应被污染写入 ${idx}");
    }
}

/// 门禁 3：验证 6 处 `spline` / `mcspline` 实盘执行零贴图加载误判，且动画状态与求值正确。
#[test]
fn test_g2_spline_mcspline_6_occurrences_zero_texture_error() {
    // 构造包含第二部全部 6 处真实 spline / mcspline 指令的合成脚本
    let temp_dir = std::env::temp_dir().join(format!("g2_spline_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();

    let cst_bytes = build_synthetic_cst(&[
        (0x30, "cg 3 black 0 0"),
        (0x30, "cg 3 spline 50,480,220 30,230,450 30,260,190 30,512+256,288"),
        (0x30, "rdraw 0"),
        (0x20, "第一段 spline 完成"),
        (0x02, ""),
        (0x30, "cg 3 spline 60,180,190 30,320,150 30,450,450 30,1280,-550"),
        (0x30, "bg 0 black 0 0"),
        (0x30, "bg 0 mcspline 60,-110,-100 60,-115,-105 60,-105,-95 60,-115,-105"),
        (0x30, "rdraw 0"),
        (0x20, "mcspline1 启动"),
        (0x02, ""),
        (0x30, "bg 0 mcspline 60,5,5 60,-5,-5 60,5,-5 60,-5,5"),
        (0x30, "bg 0 mcspline 60,-508,5 60,-517,-5 60,-508,-5 60,-517,5"),
        (0x30, "bg 0 mcspline 60,-508,5 60,-517,-5 60,-508,-5 60,-517,5"),
        (0x30, "rdraw 0"),
        (0x20, "全部 6 处执行完毕"),
        (0x02, ""),
    ]);
    std::fs::write(temp_dir.join("spline_case.cst"), cst_bytes).unwrap();

    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("scene", &temp_dir, EncodingPolicy::Utf8, Some("scene"));
    let profile = GameId::Grisaia2.profile();
    let mut vm = CatSceneVm::new(profile, Arc::new(vfs), None, GlobalState::new(GameId::Grisaia2));

    let d1 = vm.start_script("spline_case").unwrap();
    assert!(d1.unknown_commands_seen.is_empty());
    let cg3 = vm
        .stage()
        .committed
        .get(&LayerKey::new(LayerGroup::Cg, 3))
        .expect("cg 3 应存在");
    assert_eq!(cg3.asset, "black", "spline 绝不能被误判为贴图资产名");
    assert_eq!((cg3.x, cg3.y), (768, 288), "512+256 表达式应正确求值为 768");
    assert!(
        !d1.stage_delta.motions.is_empty(),
        "spline 应推送平滑位移动画"
    );

    let d2 = vm.advance_user_click().unwrap();
    assert!(d2.unknown_commands_seen.is_empty());
    let cg3_2 = vm
        .stage()
        .committed
        .get(&LayerKey::new(LayerGroup::Cg, 3))
        .unwrap();
    assert_eq!(cg3_2.asset, "black");
    assert_eq!((cg3_2.x, cg3_2.y), (1280, -550));

    let bg0 = vm
        .stage()
        .committed
        .get(&LayerKey::new(LayerGroup::Bg, 0))
        .unwrap();
    assert_eq!(bg0.asset, "black", "mcspline 绝不能被误判为贴图资产名");
    assert!(
        bg0.continuous_anims
            .iter()
            .any(|a| matches!(a, ContinuousAnim::Spline { points, .. } if points.len() == 4)),
        "bg 0 应挂入 4 控制点 ContinuousAnim::Spline"
    );
    assert!(vm.has_active_stage_anims());
    let tick_d = vm.tick_stage_continuous(500);
    assert!(tick_d.changed, "mcspline 在 tick 推进时应产生平滑坐标变化");

    let d3 = vm.advance_user_click().unwrap();
    assert!(d3.unknown_commands_seen.is_empty());
    assert!(vm.unknown_command_log.is_empty());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

/// 门禁 4：验证 `dave_select_00.cst` 场景标题定向修复与 `window_mode`（`meswnd`/`meswnd02`/`novel`）状态流转与存读档。
#[test]
fn test_g2_window_mode_and_dave_select_00_title_fix() {
    let Some(vfs) = mount_g2_full() else {
        eprintln!("[跳过] 未检测到第二部原盘目录: {G2_FULL_ROOT}");
        return;
    };
    let profile = GameId::Grisaia2.profile();
    let mut vm = CatSceneVm::new(profile, vfs, None, GlobalState::new(GameId::Grisaia2));

    let d = vm.start_script("dave_select_00").unwrap();
    assert_eq!(
        vm.chapter_title(),
        "戴夫教授的冲冲频道",
        "dave_select_00.cst 场景标题应被定向修复为中文且不动原盘"
    );
    assert_eq!(d.window_mode, "meswnd02");
    assert!(vm.is_meswnd02());
    match d.state {
        Some(VmRunState::WaitingChoice {
            fes_name, options, ..
        }) => {
            assert_eq!(fes_name.as_deref(), Some("dave_select"));
            assert_eq!(options.len(), 6);
        }
        other => panic!("期望停在 dave_select 选择态，实际 {other:?}"),
    }

    // 存档与读档往返验证 window_mode 与 choice_fes 完整保留
    let save_data = vm.export_save_data("p01_s00");
    assert_eq!(save_data.active_view, "meswnd02");
    assert_eq!(save_data.pending_choice_fes.as_deref(), Some("dave_select"));
    let restored = vm.load_save_data(save_data).unwrap();
    assert_eq!(restored.window_mode, "meswnd02");
    assert!(vm.is_meswnd02());

    // 全局变量读写边界验证（合法号段 512..=1023 成功，局部号段拒绝）
    assert!(!vm.set_global_var(100, 99));
    assert!(vm.set_global_var(1001, 1));
    assert_eq!(vm.get_global_var(1001), 1);
    assert!(vm.set_global_var(716, 0b101));
    assert_eq!(vm.get_global_var(716), 5);

    // 测试 meswnd / meswnd02 / novel 三态流转
    let temp_dir = std::env::temp_dir().join(format!("g2_wmode_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    let cst = build_synthetic_cst(&[
        (0x30, "view 1 meswnd02"),
        (0x20, "在 meswnd02 中"),
        (0x02, ""),
        (0x30, "novel on"),
        (0x20, "进入小说模式"),
        (0x02, ""),
        (0x30, "novel off"),
        (0x30, "view 1 meswnd"),
        (0x20, "回到 meswnd"),
        (0x02, ""),
    ]);
    std::fs::write(temp_dir.join("wm.cst"), cst).unwrap();
    let mut tvfs = Cs2Vfs::new();
    tvfs.mount_dir("scene", &temp_dir, EncodingPolicy::Utf8, Some("scene"));
    let mut vm2 = CatSceneVm::new(profile, Arc::new(tvfs), None, GlobalState::new(GameId::Grisaia2));
    let s1 = vm2.start_script("wm").unwrap();
    assert_eq!(s1.window_mode, "meswnd02");
    assert!(vm2.is_meswnd02());
    let s2 = vm2.advance_user_click().unwrap();
    assert_eq!(s2.window_mode, "novel");
    assert!(!vm2.is_meswnd02());
    let s3 = vm2.advance_user_click().unwrap();
    assert_eq!(s3.window_mode, "meswnd");
    assert!(!vm2.is_meswnd02());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

/// 门禁 5：验证第二部 10 System Voice + `$1001` 戴夫双语音切换 + `char_id==6` G1/G2 彻底解耦。
#[test]
fn test_g2_sysvoice_10_chars_1001_dave_switch_and_g1_decoupling() {
    let g1 = GameId::Grisaia1.profile();
    let g2 = GameId::Grisaia2.profile();

    assert_eq!(g2.sysvoice_chars.len(), 10);
    assert_eq!(g2.char_volumes.len(), 11);

    // G1 JB (char_id == 6) 在 menu_open / delete_confirm 下仍保持 se_jb_014（零回归）
    assert_eq!(g1.resolve_sysvoice_asset(6, "menu_open").as_deref(), Some("se_jb_014"));
    assert_eq!(g1.resolve_sysvoice_asset(6, "delete_confirm").as_deref(), Some("se_jb_014"));

    // G2 JB (char_id == 6) 在 delete_confirm ($814=24) 下为 se_jb_024，绝不被 G1 硬编码污染
    assert_eq!(g2.resolve_sysvoice_asset(6, "delete_confirm").as_deref(), Some("se_jb_024"));
    assert_eq!(g2.resolve_sysvoice_asset(7, "logo").as_deref(), Some("se_asa_001"));
    assert_eq!(g2.resolve_sysvoice_asset(8, "progress_tab").as_deref(), Some("se_kaz_029"));

    // G2 戴夫 (char_id == 9) 受 $1001 双语音切换控制：0 -> dav02，1 -> dav01
    let mut vars_off = BTreeMap::new();
    vars_off.insert(1001, 0);
    assert_eq!(
        g2.resolve_sysvoice_asset_with_vars(9, "title", &vars_off)
            .as_deref(),
        Some("se_dav02_002")
    );
    assert_eq!(
        g2.resolve_sysvoice_asset_with_vars(9, "select_char", &vars_off)
            .as_deref(),
        Some("se_dav02_021")
    );
    assert_eq!(g2.char_volumes[9].effective_sample_voice(&vars_off), "se_dav02_023");

    let mut vars_on = BTreeMap::new();
    vars_on.insert(1001, 1);
    assert_eq!(
        g2.resolve_sysvoice_asset_with_vars(9, "title", &vars_on)
            .as_deref(),
        Some("se_dav01_002")
    );
    assert_eq!(
        g2.resolve_sysvoice_asset_with_vars(9, "select_char", &vars_on)
            .as_deref(),
        Some("se_dav01_021")
    );
    assert_eq!(g2.char_volumes[9].effective_sample_voice(&vars_on), "se_dav01_023");

    // 若本机存在第二部原盘，强验证 se.int 真实包含 dav01/dav02 与 10 位角色音频
    if let Some(vfs) = mount_g2_full() {
        for name in [
            "se_dav02_002",
            "se_dav01_002",
            "se_dav02_021",
            "se_dav01_021",
            "se_dav02_023",
            "se_dav01_023",
            "se_asa_001",
            "se_kaz_029",
        ] {
            assert!(
                vfs.exists(&format!("se/{name}.ogg")),
                "se.int 中应真实存在 {name}.ogg"
            );
        }
    }
}

/// 门禁 6：验证 G2 完整元数据、贴图存在性、`VarGte`/`VarBit`/`AnyOf`/`AllOf` 解锁谓词与 `#540` 回想沙箱退出。
#[test]
fn test_g2_profile_metadata_unlock_predicates_and_recollection_540_sandbox() {
    let g2 = GameId::Grisaia2.profile();
    assert_eq!(g2.title_bgm, "bgm67");
    assert_eq!(g2.default_start_script, "yuj_001");
    assert_eq!(g2.save_normal_pages, 20);
    assert_eq!(SaveSlotId::all_tabs(&g2).len(), 22);
    assert_eq!(SaveSlotId::all_tabs(&g2).len() * g2.slots_per_page, 176);
    assert_eq!(g2.bgm_tracks.len(), 63);
    assert_eq!(g2.movies.len(), 8);
    assert_eq!(g2.recollections.len(), 86);
    assert_eq!(g2.h_recollections.len(), 19);
    assert_eq!(g2.short_stories.len(), 33);
    assert!(g2.has_scenario_select && g2.has_short_stories && g2.has_hscene_tab && g2.has_progress_tab);

    // 1. 谓词边界单测
    let mut gs = GlobalState::new(GameId::Grisaia2);
    assert!(!gs.is_recollection_unlocked(&g2.recollections[0])); // yuj_001 需 $710 >= 1
    gs.global_vars.insert(710, 1);
    assert!(gs.is_recollection_unlocked(&g2.recollections[0]));
    assert!(!gs.is_recollection_unlocked(&g2.recollections[1])); // yuj_002 需 $710 >= 2

    // H 回想 yuj_h03 (id=2): $719 bit 2 或 bit 3 任一解锁
    assert!(!gs.is_recollection_unlocked(&g2.h_recollections[2]));
    gs.global_vars.insert(719, 1 << 3);
    assert!(gs.is_recollection_unlocked(&g2.h_recollections[2]));
    assert!(!gs.is_recollection_unlocked(&g2.h_recollections[0]));

    // 短篇 33 篇：0..28 默认解锁，29/30 需 $713>=100，31 需 $714>=100，32 需 $714>=100 && $711>=100
    assert!(gs.is_short_story_unlocked(&g2.short_stories[0]));
    assert!(!gs.is_short_story_unlocked(&g2.short_stories[29]));
    assert!(!gs.is_short_story_unlocked(&g2.short_stories[30]));
    assert!(!gs.is_short_story_unlocked(&g2.short_stories[31]));
    assert!(!gs.is_short_story_unlocked(&g2.short_stories[32]));
    gs.global_vars.insert(713, 100);
    assert!(gs.is_short_story_unlocked(&g2.short_stories[29]));
    assert!(gs.is_short_story_unlocked(&g2.short_stories[30]));
    gs.global_vars.insert(714, 100);
    assert!(gs.is_short_story_unlocked(&g2.short_stories[31]));
    assert!(!gs.is_short_story_unlocked(&g2.short_stories[32]));
    gs.global_vars.insert(711, 100);
    assert!(gs.is_short_story_unlocked(&g2.short_stories[32]));

    // 短篇已读位掩码 ($717 bit 0 与 $718 bit 1 -> 短篇 0 和短篇 32)
    assert!(!gs.is_short_story_read(&g2.short_stories[0]));
    assert!(!gs.is_short_story_read(&g2.short_stories[32]));
    gs.global_vars.insert(717, 1);
    gs.global_vars.insert(718, 1 << 1);
    assert!(gs.is_short_story_read(&g2.short_stories[0]));
    assert!(gs.is_short_story_read(&g2.short_stories[32]));
    assert!(!gs.is_short_story_read(&g2.short_stories[31]));

    // BGM 26/27 (4女主任一>=100) 与 32 ($727!=0)
    assert!(gs.is_bgm_track_unlocked(&g2.bgm_tracks[26])); // $711=100 已满足
    assert!(!gs.is_bgm_track_unlocked(&g2.bgm_tracks[32]));
    gs.global_vars.insert(727, 1);
    assert!(gs.is_bgm_track_unlocked(&g2.bgm_tracks[32]));

    // 影片 8 条：0 (opmovie) 默认开放，1 (yuuji_ed) 需 $710>=100
    assert!(gs.is_movie_entry_unlocked(&g2.movies[0]));
    assert!(!gs.is_movie_entry_unlocked(&g2.movies[1]));
    gs.global_vars.insert(710, 100);
    assert!(gs.is_movie_entry_unlocked(&g2.movies[1]));
    assert!(gs.is_movie_entry_unlocked(&g2.movies[7])); // rakuen_yokoku

    // preview_unlock_all 无损预览测试
    let gs_clean = GlobalState::new(GameId::Grisaia2);
    let mut gs_prev = gs_clean.clone();
    gs_prev.prefs.preview_unlock_all = true;
    assert!(gs_prev.is_recollection_unlocked(&g2.h_recollections[0]));
    assert!(gs_prev.is_short_story_unlocked(&g2.short_stories[32]));
    assert!(gs_prev.is_bgm_track_unlocked(&g2.bgm_tracks[32]));
    assert!(gs_prev.is_movie_entry_unlocked(&g2.movies[6]));
    gs_prev.prefs.preview_unlock_all = false;
    assert_eq!(gs_prev.global_vars, gs_clean.global_vars);
    assert!(!gs_prev.is_recollection_unlocked(&g2.h_recollections[0]));

    // 2. 实盘核验：全部贴图资产存在 + H 回想 #540 沙箱退出且不污染 global_state
    let Some(vfs) = mount_g2_full() else {
        return;
    };
    let mut checked_assets = HashSet::new();
    for tr in g2.bgm_tracks {
        assert!(vfs.exists(&format!("bgm/{}.ogg", tr.asset_name)), "缺少 {}", tr.asset_name);
        if checked_assets.insert((tr.btn_hg3_asset, tr.btn_entry_normal)) {
            assert!(
                decode_hg3_entry_rgba(&vfs, tr.btn_hg3_asset, tr.btn_entry_normal).is_ok(),
                "BGM 贴图缺失: {}#{}",
                tr.btn_hg3_asset,
                tr.btn_entry_normal
            );
        }
    }
    for mv in g2.movies {
        if checked_assets.insert((mv.btn_hg3_asset, mv.btn_entry_normal)) {
            assert!(
                decode_hg3_entry_rgba(&vfs, mv.btn_hg3_asset, mv.btn_entry_normal).is_ok(),
                "影片贴图缺失: {}#{}",
                mv.btn_hg3_asset,
                mv.btn_entry_normal
            );
        }
    }
    for rc in g2.recollections {
        assert!(
            vfs.exists(&format!("scene/{}.cst", rc.script_name)),
            "缺少剧情回想脚本 {}",
            rc.script_name
        );
        if checked_assets.insert((rc.btn_hg3_asset, rc.btn_entry_normal)) {
            assert!(
                decode_hg3_entry_rgba(&vfs, rc.btn_hg3_asset, rc.btn_entry_normal).is_ok(),
                "剧情回想贴图缺失: {}#{}",
                rc.btn_hg3_asset,
                rc.btn_entry_normal
            );
        }
    }
    for hr in g2.h_recollections {
        assert!(
            vfs.exists(&format!("scene/{}.cst", hr.script_name)),
            "缺少 H 回想脚本 {}",
            hr.script_name
        );
        if checked_assets.insert((hr.btn_hg3_asset, hr.btn_entry_normal)) {
            assert!(
                decode_hg3_entry_rgba(&vfs, hr.btn_hg3_asset, hr.btn_entry_normal).is_ok(),
                "H 回想贴图缺失: {}#{}",
                hr.btn_hg3_asset,
                hr.btn_entry_normal
            );
        }
    }
    for ss in g2.short_stories {
        assert!(
            vfs.exists(&format!("scene/{}.cst", ss.script_name)),
            "缺少短篇脚本 {}",
            ss.script_name
        );
        if checked_assets.insert((ss.btn_hg3_asset, ss.btn_entry_normal)) {
            assert!(
                decode_hg3_entry_rgba(&vfs, ss.btn_hg3_asset, ss.btn_entry_normal).is_ok(),
                "短篇贴图缺失: {}#{}",
                ss.btn_hg3_asset,
                ss.btn_entry_normal
            );
        }
    }

    // H 回想沙箱：yuj_h01 ($540=100) 与 sac_001h ($540=105) 推进至末尾应返回 EndedRecollection 且零污染
    for (script_name, kid) in [("yuj_h01", 100), ("sac_001h", 105)] {
        let mut vm = CatSceneVm::new(g2, Arc::clone(&vfs), None, GlobalState::new(GameId::Grisaia2));
        let mut delta = vm.start_recollection(script_name, kid).unwrap();
        vm.set_skip_mode(true);
        let mut guard = 0usize;
        while !matches!(delta.state, Some(VmRunState::EndedRecollection)) && guard < 10_000 {
            match delta.state {
                Some(VmRunState::WaitingClick) => {
                    delta = vm.advance_user_click().unwrap();
                }
                Some(VmRunState::WaitingTimer { .. }) => {
                    delta = vm.tick(1000).unwrap();
                }
                Some(VmRunState::WaitingMovie { .. }) => {
                    delta = vm.notify_movie_finished().unwrap();
                }
                Some(VmRunState::WaitingEyecatch(_)) => {
                    delta = vm.notify_eyecatch_finished().unwrap();
                }
                Some(VmRunState::WaitingChoice { choice_seq, .. }) => {
                    delta = vm.submit_choice(choice_seq, 0).unwrap();
                }
                _ => break,
            }
            guard += 1;
        }
        assert_eq!(
            delta.state,
            Some(VmRunState::EndedRecollection),
            "G2 H 回想 {script_name} (kaisou_id={kid}) 应精确命中 end_of_kaisou 返回 EndedRecollection"
        );
        assert_eq!(
            vm.global_state.global_vars.get(&719).copied().unwrap_or(0),
            0,
            "回想沙箱绝不可污染真实 global_vars"
        );
        assert_eq!(
            vm.global_state.global_vars.get(&724).copied().unwrap_or(0),
            0,
            "回想沙箱绝不可污染真实 global_vars"
        );
    }

    // 验证 UnlockPredicate::VarBit 越界位安全返回 false
    let gs_empty = GlobalState::new(GameId::Grisaia2);
    assert!(!gs_empty.eval_unlock_predicate(UnlockPredicate::VarBit(717, 32)));
}

/// 门禁 7：实盘冒烟第二部 `start_new_game()` (`yuj_001`) 推进前 40 步零未知核心指令，并核查全部 216 `.cst` 实盘 6 处 `spline`/`mcspline` 数量与零遗漏。
#[test]
fn test_g2_start_new_game_yuj001_and_all_216_cst_spline_audit() {
    let Some(vfs) = mount_g2_full() else {
        return;
    };
    let evb = EvbArchive::open(&Path::new(G2_FULL_ROOT).join("Grisaia2_cn.cpk")).unwrap();
    let mut spline_hits = 0usize;
    let mut mcspline_hits = 0usize;
    for (i, e) in evb.entries().iter().enumerate() {
        if !e.key.ends_with(".cst") {
            continue;
        }
        let raw = evb.slice_by_index(i).unwrap();
        let cst = CatScene::parse(
            &e.raw_path,
            raw,
            EncodingPolicy::Gb18030,
            None,
            None,
            ControlCodeCheckMode::Strict,
        )
        .unwrap();
        for ent in &cst.entries {
            if ent.kind != CstEntryKind::Command {
                continue;
            }
            let toks = tokenize_cs2_command(ent.text.trim());
            if toks.len() >= 3
                && matches!(
                    toks[0].to_ascii_lowercase().as_str(),
                    "bg" | "cg" | "eg" | "fg" | "fw" | "pl"
                )
            {
                let sub = toks[2].to_ascii_lowercase();
                if sub == "spline" {
                    spline_hits += 1;
                } else if sub == "mcspline" {
                    mcspline_hits += 1;
                }
            }
        }
    }
    assert_eq!(spline_hits, 2, "G2 原盘应精确存在 2 处 spline 指令");
    assert_eq!(mcspline_hits, 4, "G2 原盘应精确存在 4 处 mcspline 指令");

    let g2 = GameId::Grisaia2.profile();
    let mut vm = CatSceneVm::new(g2, vfs, None, GlobalState::new(GameId::Grisaia2));
    let mut delta = vm.start_new_game().unwrap();
    assert_eq!(vm.current_location().0, "yuj_001.cst");
    assert_eq!(vm.chapter_title(), "任性之茧＃１");
    for _ in 0..40 {
        match delta.state {
            Some(VmRunState::WaitingClick) => delta = vm.advance_user_click().unwrap(),
            Some(VmRunState::WaitingTimer { .. }) => delta = vm.tick(1000).unwrap(),
            Some(VmRunState::WaitingMovie { .. }) => delta = vm.notify_movie_finished().unwrap(),
            Some(VmRunState::WaitingEyecatch(_)) => delta = vm.notify_eyecatch_finished().unwrap(),
            _ => break,
        }
    }
    assert!(
        vm.unknown_command_log.is_empty(),
        "yuj_001 冒烟不应出现未知核心指令: {:?}",
        vm.unknown_command_log
    );
}

/// 构造最小合法 CatScene (`.cst`) 字节流（UTF-8，供确定性单测使用）。
fn build_synthetic_cst(items: &[(u8, &str)]) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    let mut offsets = Vec::with_capacity(items.len() * 4);
    let mut strings = Vec::new();
    for &(kind, txt) in items {
        let off = strings.len() as u32;
        offsets.extend_from_slice(&off.to_le_bytes());
        strings.push(0x01);
        strings.push(kind);
        strings.extend_from_slice(txt.as_bytes());
        strings.push(0x00);
    }
    let script_len = (16 + offsets.len() + strings.len()) as u32;
    let mut body = Vec::with_capacity(script_len as usize);
    body.extend_from_slice(&script_len.to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    body.extend_from_slice(&(offsets.len() as u32).to_le_bytes());
    body.extend_from_slice(&offsets);
    body.extend_from_slice(&strings);

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&body).unwrap();
    let comp = enc.finish().unwrap();

    let mut out = Vec::with_capacity(16 + comp.len());
    out.extend_from_slice(b"CatScene");
    out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&comp);
    out
}
