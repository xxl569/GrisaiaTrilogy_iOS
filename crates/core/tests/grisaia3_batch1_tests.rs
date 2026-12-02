//! 第三部《灰色的乐园》Batch B1 核心全量适配单元测试与实盘回归套件。
//!
//! 覆盖：
//! 1. T1 超大竖图 `max(w, h) <= 1920` 等比降采样 + `non_lru` + 逻辑坐标不变（含 G1 2 张竖图回归 + G3 最大竖图）；
//! 2. VFS 缺失 `image.lst` 时的 `image00/01.int` 双卷兜底挂载 + 心愿屋 V1 37B `0x8179/0x817A` 解码；
//! 3. `audio.rs` 核心前缀写保护（防 `nametable.csv` L20/L438/L462 劫持）+ 2 字母回退覆盖全作 38 种语音前缀；
//! 4. 全作 136 个 `.cst` 111 处章名中文译表（零乱码）+ 32 句 `project/patch/grisaia3/text_fix.json` `orig_crc16` 严格命中；
//! 5. `fade2` 双点、`pl video` + `vcom` + `StageState` 存读档恢复、默认 `#849==0`、分屏 `clip_rect` 继承与 `delt_planeR`/`raster_x`；
//! 6. `eyecatch` `EyecatchStyle::Grisaia3` / `$154<0` / `$154>=1000` 与 G1/G2 零退化；
//! 7. 戴夫沙箱 `Go_DaveSelect` 拦截、存读档硬锁与退出原子清零 + `startselect` `$525` 与一键全解锁 + `conf_progless` 进度计算。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cs2_core::audio::VoiceChannelRouter;
use cs2_core::config::parse_nametable_csv;
use cs2_core::crypto::{cs2_hash, extract_pe_keys_from_file};
use cs2_core::cst::{CatScene, CstEntryKind};
use cs2_core::encoding::{decode_gb18030_wishhouse_v1, decode_with_policy, EncodingPolicy};
use cs2_core::hg3::{Hg3DecodeOptions, Hg3Image, OVERSIZED_TARGET_WIDTH};
use cs2_core::kif::KifArchive;
use cs2_core::profile::{
    compute_g3_progress, mount_game_vfs, resolve_g3_title_bg_entry, translate_g3_chapter_title,
    GameId, GameMountConfig, G3_BGM_TRACKS, G3_CG_TABS, G3_CHAPTER_TITLE_MAP, G3_CHAR_VOLUMES,
    G3_DAVE_EPISODES, G3_H_RECOLLECTIONS, G3_MOVIES, G3_RECOLLECTIONS, G3_START_CHAPTERS,
    G3_SYSVOICE_CHARS, G3_SYSVOICE_EVENTS,
};
use cs2_core::save::{GlobalState, SaveSlotData};
use cs2_core::stage::{compose_sprite_from_vfs, LayerGroup, LayerKey, SlotMotionKind};
use cs2_core::text_fix::{ControlCodeCheckMode, TextFixOverlay};
use cs2_core::vfs::{resolve_movie_ogv_path_ci, Cs2Vfs};
use cs2_core::vm::{CatSceneVm, EyecatchStyle, SessionMode, VmRunState};

const G1_ROOT: &str = r"U:\anti\yz\raw_games\灰色的果实";
const G3_ROOT: &str = r"U:\anti\yz\raw_games\灰色的乐园";
const G3_PURE_BYOA: &str = r"U:\anti\yz\raw_games\乐园";

/// 构造无压缩单块合成 `.cst` 字节流（纯内存测试用）。
fn build_synthetic_cst(entries: &[(u8, u8, &str)]) -> Vec<u8> {
    let mut string_pool = Vec::new();
    let mut offsets = Vec::with_capacity(entries.len());
    for &(hi, lo, text) in entries {
        offsets.push(string_pool.len() as u32);
        string_pool.push(hi);
        string_pool.push(lo);
        string_pool.extend_from_slice(text.as_bytes());
        string_pool.push(0);
    }
    let input_count = 1u32;
    let entry_table_off = input_count * 8;
    let string_table_off = entry_table_off + (entries.len() as u32) * 4;
    let mut body = Vec::new();
    let data_size = string_table_off + string_pool.len() as u32;
    body.extend_from_slice(&data_size.to_le_bytes());
    body.extend_from_slice(&input_count.to_le_bytes());
    body.extend_from_slice(&entry_table_off.to_le_bytes());
    body.extend_from_slice(&string_table_off.to_le_bytes());
    body.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    for off in offsets {
        body.extend_from_slice(&off.to_le_bytes());
    }
    body.extend_from_slice(&string_pool);

    let mut raw = Vec::with_capacity(16 + body.len());
    raw.extend_from_slice(b"CatScene");
    raw.extend_from_slice(&0u32.to_le_bytes()); // comp_size == 0 => 明文
    raw.extend_from_slice(&(body.len() as u32).to_le_bytes());
    raw.extend_from_slice(&body);
    raw
}

/// 构造无加密最小 KIF 容器（用于测试双卷兜底挂载）。
fn build_plain_kif(files: &[(&str, &[u8])]) -> Vec<u8> {
    let count = files.len() as u32;
    let header_len = 8 + files.len() * 72;
    let mut data_off = header_len as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"KIF\0");
    out.extend_from_slice(&count.to_le_bytes());
    for &(name, data) in files {
        let mut name_buf = [0u8; 64];
        let nb = name.as_bytes();
        let n = nb.len().min(63);
        name_buf[..n].copy_from_slice(&nb[..n]);
        out.extend_from_slice(&name_buf);
        out.extend_from_slice(&data_off.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        data_off += data.len() as u32;
    }
    for &(_, data) in files {
        out.extend_from_slice(data);
    }
    out
}

fn make_temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("cs2_g3_b1_{}_{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn test_g1_two_vertical_oversized_cgs_and_g3_vertical_t1_contract() {
    // 1. G1 原盘受 T1 影响的 2 张超大竖图：bg15L.hg3 & bg15bL.hg3 (2560x2880 -> 1707x1920, non_lru=true, 逻辑坐标不变)
    let g1_img_int = Path::new(G1_ROOT).join("image.int");
    if g1_img_int.is_file() {
        let g1_profile = GameId::Grisaia1.profile();
        let vhash1 = cs2_hash(g1_profile.v_code2_fallback.as_bytes());
        let kif1 = Arc::new(KifArchive::open(&g1_img_int, Some(vhash1)).unwrap());
        let mut vfs1 = Cs2Vfs::new();
        vfs1.mount_kif("image", Arc::clone(&kif1), EncodingPolicy::RawShiftJis, Some("image"));

        for name in ["bg15L.hg3", "bg15bL.hg3"] {
            let bytes = kif1.read(name).unwrap();
            let img = Hg3Image::decode_with_options(&bytes, Hg3DecodeOptions::default()).unwrap();
            let f = &img.entries[0].frames[0];
            assert_eq!((f.logical_w, f.logical_h), (2560, 2880), "G1 {name} 逻辑尺寸不可改变");
            assert_eq!(f.pixel_w, 1707, "G1 {name} 按最长边等比缩放宽应为 1707");
            assert_eq!(f.pixel_h, OVERSIZED_TARGET_WIDTH, "G1 {name} 按最长边等比缩放高应为 1920");
            assert!(f.pixel_w <= 1920 && f.pixel_h <= 1920);
            assert!((f.pixel_scale - (1920.0 / 2880.0)).abs() < 1e-6);
            assert!(f.non_lru, "G1 {name} 必须标记 non_lru=true");

            let stem = name.strip_suffix(".hg3").unwrap();
            let composed = compose_sprite_from_vfs(&vfs1, stem, None, &g1_profile).unwrap();
            assert_eq!((composed.logical_w, composed.logical_h), (2560, 2880));
            assert_eq!((composed.pixel_w, composed.pixel_h), (1707, 1920));
            assert!(composed.non_lru);
        }
    }

    // 2. G3 原盘最大竖图 bg15eL.hg3 (3072x3456 -> 1707x1920) 与 6 张 2560x2880 竖图
    let g3_img01 = Path::new(G3_ROOT).join("image01.int");
    if g3_img01.is_file() {
        let g3_profile = GameId::Grisaia3.profile();
        let vhash3 = cs2_hash(g3_profile.v_code2_fallback.as_bytes());
        let kif3 = KifArchive::open(&g3_img01, Some(vhash3)).unwrap();
        let bytes = kif3.read("bg15eL.hg3").unwrap();
        let img = Hg3Image::decode_with_options(&bytes, Hg3DecodeOptions::default()).unwrap();
        let f = &img.entries[0].frames[0];
        assert_eq!((f.logical_w, f.logical_h), (3072, 3456));
        assert_eq!((f.pixel_w, f.pixel_h), (1707, 1920));
        assert!(f.pixel_w <= 1920 && f.pixel_h <= 1920);
        assert!((f.pixel_scale - (1920.0 / 3456.0)).abs() < 1e-6);
        assert!(f.non_lru);
    }
}

#[test]
fn test_g3_vfs_dual_volume_fallback_and_wishhouse_v1_37b_decoding() {
    // 1. 缺失 image.lst 时，mount_game_vfs 自动兜底挂载 image00.int + image01.int 双卷
    let tmp = make_temp_dir("dual_vol_fallback");
    fs::write(tmp.join("image00.int"), build_plain_kif(&[("vol0_dummy.bin", b"V0")])).unwrap();
    fs::write(tmp.join("image01.int"), build_plain_kif(&[("vol1_dummy.bin", b"V1")])).unwrap();

    let (vfs, _) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia3,
        game_root: tmp.clone(),
        exe_path: None,
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: false,
    })
    .unwrap();
    assert_eq!(vfs.read_bytes("image/vol0_dummy.bin").unwrap(), b"V0");
    assert_eq!(vfs.read_bytes("image/vol1_dummy.bin").unwrap(), b"V1");
    assert_eq!(vfs.open_container_fds(), 0);
    let _ = fs::remove_dir_all(&tmp);

    // 2. 心愿屋 V1 37B 补丁解码：CP932 0x8179/0x817A -> GBK 【】；同时保护正常双字节尾字节不误判
    let mut raw = Vec::new();
    raw.extend_from_slice(&[0x81, 0x79]); // CP932 【
    raw.extend_from_slice(&encoding_rs::GB18030.encode("雄二").0);
    raw.extend_from_slice(&[0x81, 0x7A]); // CP932 】
    let decoded = decode_gb18030_wishhouse_v1(&raw);
    assert_eq!(decoded, "【雄二】");
    assert_eq!(
        decode_with_policy(&raw, EncodingPolicy::Gb18030WishHouseV1, None),
        "【雄二】"
    );

    // 边界测试：一个以 0x81 结尾的正常双字节字符（0xB0 0x81 -> '皫' 附近）紧跟 ASCII 'y' (0x79)，绝不可被误转为 '【'
    let boundary = [0xB0u8, 0x81, 0x79, 0x7A];
    let dec_boundary = decode_gb18030_wishhouse_v1(&boundary);
    assert!(dec_boundary.ends_with("yz"), "双字节尾字节 0x81 紧跟 ASCII yz 不得被误转为括号: {dec_boundary}");

    // 3. 验证原盘 Grisaia3_cn.exe 密钥与 fallback 完全一致
    let cn_exe = Path::new(G3_ROOT).join("Grisaia3_cn.exe");
    if cn_exe.is_file() {
        let keys = extract_pe_keys_from_file(&cn_exe).unwrap();
        assert_eq!(keys.vhash, cs2_hash(GameId::Grisaia3.profile().v_code2_fallback.as_bytes()));
    }
}

#[test]
fn test_g3_audio_write_protection_and_two_letter_fallback() {
    let g3_profile = GameId::Grisaia3.profile();
    let cfg_path = Path::new(G3_ROOT).join("config.int");
    let entries = if cfg_path.is_file() {
        let vhash = cs2_hash(g3_profile.v_code2_fallback.as_bytes());
        let cfg = KifArchive::open(&cfg_path, Some(vhash)).unwrap();
        let nt_bytes = cfg.read("nametable.csv").unwrap();
        parse_nametable_csv(&nt_bytes, EncodingPolicy::RawShiftJis, None)
    } else {
        // 离线回退：精确复现原盘 L20 / L438 / L462 劫持样本
        let synthetic = "6\t\"ＪＢ\"\t\"JB\"\t\"%f%nS\"\n8\t\"？？？\"\t\"MX\"\t\"%f%nS\"\n9\t\"ＪＢ・千鶴\"\t\"JB\"\t\"%f%nS\"\n";
        parse_nametable_csv(synthetic.as_bytes(), EncodingPolicy::Utf8, None)
    };

    let router = VoiceChannelRouter::from_profile_and_nametable(&g3_profile, &entries);
    // 主角与核心前缀写保护（严防 L20 MX->8、L438/L462 JB->9 劫持）
    assert_eq!(router.resolve_channel("JB_bla_001_001", "ＪＢ"), 6, "jb 必须受写保护保持在通道 6");
    assert_eq!(router.resolve_channel("MX_bla_001_001", "女配"), 10, "mx 必须受写保护保持在通道 10");
    assert_eq!(router.resolve_channel("MY_bla_001_001", "男配"), 9);

    // 主角 9 路核验
    for (prefix, expected) in [
        ("YUM_bla_001", 0),
        ("AMA_bla_001", 1),
        ("MIC_bla_001", 2),
        ("MAK_bla_001", 3),
        ("SAC_bla_001", 4),
        ("CHI_bla_001", 5),
        ("JB_bla_001", 6),
        ("ASA_bla_001", 7),
        ("KAZ_bla_001", 8),
    ] {
        assert_eq!(router.resolve_channel(prefix, ""), expected, "前缀 {prefix} 通道错误");
    }

    // 2 字母前缀回退：覆盖全作全部 27 种 my*/mx*（含 4 字母 mxre）
    for my_head in ["my", "mya", "myc", "myf", "myg", "myh", "myi", "myj", "myk", "myl", "mym", "myn", "myo", "myp"] {
        assert_eq!(router.resolve_channel(&format!("{my_head}_bla_001_001"), ""), 9, "{my_head} 应回退至男配通道 9");
    }
    for mx_head in ["mx", "mxa", "mxb", "mxc", "mxd", "mxe", "mxf", "mxg", "mxh", "mxi", "mxk", "mxn", "mxo", "mxp", "mxre"] {
        assert_eq!(router.resolve_channel(&format!("{mx_head}_bla_001_001"), ""), 10, "{mx_head} 应回退至女配通道 10");
    }

    // G1 / G2 零退化回归
    let g2_router = VoiceChannelRouter::for_profile(&GameId::Grisaia2.profile());
    assert_eq!(g2_router.resolve_channel("mob1_amaness1_004", ""), 9);
    assert_eq!(g2_router.resolve_channel("mob2_test_001", ""), 10);
    assert_eq!(g2_router.resolve_channel("osu_yuj_003_001", ""), 10);
    let g1_router = VoiceChannelRouter::for_profile(&GameId::Grisaia1.profile());
    assert_eq!(g1_router.resolve_channel("jb_com_001", ""), 6);
    assert_eq!(g1_router.resolve_channel("nya_com_001", ""), 7);
}

#[test]
fn test_g3_all_111_chapter_titles_and_32_text_fix_strict_crc16() {
    // 1. 校验内置 73 条唯一章名表无空值
    assert_eq!(G3_CHAPTER_TITLE_MAP.len(), 73);
    assert_eq!(translate_g3_chapter_title("抜きまくりチャンネル"), Some("戴夫冲冲频道"));
    assert_eq!(translate_g3_chapter_title("その男、風見雄二"), Some("那个男人，风见雄二"));

    // 2. 校验 project/patch/grisaia3/text_fix.json 存在且包含精确 32 条补丁
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fix_path = manifest_dir
        .join("..")
        .join("..")
        .join("project")
        .join("patch")
        .join("grisaia3")
        .join("text_fix.json");
    let overlay = TextFixOverlay::from_path(&fix_path)
        .expect("project/patch/grisaia3/text_fix.json 必须能成功加载");
    assert_eq!(overlay.total_entries(), 32, "G3 text_fix.json 必须包含 32 句残余日文补丁");

    // 3. 若本机存在 G3 原盘，对全作 136 个 .cst 做全量真实解析验真（秒级完成）
    let scene_path = Path::new(G3_ROOT).join("scene.int");
    if scene_path.is_file() {
        let kif = KifArchive::open(&scene_path, None).unwrap();
        assert!(!kif.is_encrypted(), "心愿屋 V1 scene.int 应为明文");
        let mut total_patched = 0usize;
        let mut chapter_cmd_count = 0usize;
        let mut truncated_count = 0usize;

        for e in kif.entries() {
            if !e.raw_name.to_ascii_lowercase().ends_with(".cst") {
                continue;
            }
            let bytes = kif.read(&e.raw_name).unwrap();
            let cs = CatScene::parse(
                &e.raw_name,
                &bytes,
                EncodingPolicy::Gb18030WishHouseV1,
                None,
                Some(&overlay),
                ControlCodeCheckMode::Strict,
            )
            .unwrap_or_else(|err| panic!("解析 {} 失败: {err}", e.raw_name));
            total_patched += cs.text_fix_applied_count;
            if cs.zlib_truncated_tail {
                truncated_count += 1;
            }
            for item in &cs.entries {
                if item.kind == CstEntryKind::Command {
                    let s = item.text.trim();
                    let lo = s.to_ascii_lowercase();
                    if lo.starts_with("str 155 ") || (lo.starts_with("scene ") && !lo.starts_with("scene #str")) {
                        chapter_cmd_count += 1;
                        let title = if lo.starts_with("str 155 ") { &s[8..] } else { &s[6..] };
                        // 断言无 CP932 乱码标志且无日文平/片假名残留
                        assert!(!title.contains('\u{FFFD}'), "{} 含替换符乱码: {title}", e.raw_name);
                        let has_kana = title.chars().any(|c| ('\u{3041}'..='\u{3096}').contains(&c) || ('\u{30A1}'..='\u{30FA}').contains(&c));
                        assert!(!has_kana, "{} 章名仍有未译假名: {title}", e.raw_name);
                    }
                }
            }
        }
        assert_eq!(total_patched, 32, "全部 32 句残余日文补丁必须 100% CRC16+控制符严格命中");
        assert_eq!(chapter_cmd_count, 111, "全作应精确命中 105 str 155 + 6 直写 scene = 111 处章名");
        assert_eq!(truncated_count, 2, "pro_005.cst / pro_008.cst 宽松 zlib 截断尾容错应正常生效");
    }
}

#[test]
fn test_g3_fade2_pl_video_persistence_and_clip_rect_split_screen() {
    let tmp = make_temp_dir("vm_video_clip");
    let script_bytes = build_synthetic_cst(&[
        (0x01, 0x30, "if(#849 == 0) pl 0 video blam001_fl"),
        (0x01, 0x30, "if(#849 == 0) pl 0 vcom play -1"),
        (0x01, 0x30, "eg 0 bg01 0 0"),
        (0x01, 0x30, "eg 0 fade2 30 0 255"),
        (0x01, 0x30, "pl 1 half_planeL"),
        (0x01, 0x30, "bg 1 bg02 0 0 0 1"),
        (0x01, 0x30, "pl 2 str3_planeR"),
        (0x01, 0x30, "bg 2 bg03 0 0 0 2"),
        (0x01, 0x30, "eg 1 str3_planeR 0 0 0 2"),
        (0x01, 0x30, "pl 3 delt_planeR"),
        (0x01, 0x30, "pl 3 raster_x"),
        (0x01, 0x30, "pl 4 half_planeL 310 288"),
        (0x01, 0x30, "eg 2 bla009f 0 0 0 4"),
        (0x01, 0x30, "eg 3 half_planeLR 0 0 0 4"),
        (0x01, 0x30, "rdraw 30"),
        (0x01, 0x20, "图层视频与分屏校验句。"),
        (0x01, 0x02, ""),
        (0x01, 0x30, "pl 0 vcom stop"),
        (0x01, 0x30, "pl 0"),
        (0x01, 0x30, "rdraw 0"),
        (0x01, 0x20, "视频离场清空校验句。"),
        (0x01, 0x02, ""),
    ]);
    fs::write(tmp.join("test_g3_stage.cst"), script_bytes).unwrap();

    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("scene", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let profile = GameId::Grisaia3.profile();
    let mut vm = CatSceneVm::new(profile, Arc::new(vfs), None, GlobalState::new(GameId::Grisaia3));

    // 1. 严禁默认置 #849 = 1
    assert_eq!(vm.get_var(849), 0, "#849 默认必须为 0");

    let delta = vm.start_script("test_g3_stage").unwrap();
    assert!(delta.unknown_commands_seen.is_empty(), "不应产生任何未知指令: {:?}", delta.unknown_commands_seen);

    // 2. 验证 fade2 产出 Fade motion
    assert!(
        delta.stage_delta.motions.iter().any(|m| matches!(m.kind, SlotMotionKind::Fade { from_alpha: 0, to_alpha: 255 })),
        "fade2 必须产出 Fade 补间"
    );

    // 3. 验证 pl 0 video + vcom play -1 落地到 committed 与 upserted，且不因 asset 为空被吞
    let pl0_key = LayerKey::new(LayerGroup::Pl, 0);
    let pl0 = vm.stage().committed.get(&pl0_key).expect("pl 0 视频槽必须落地到 committed");
    assert_eq!(pl0.video_asset.as_deref(), Some("blam001_fl"));
    assert!(pl0.video_playing);
    assert!(pl0.video_loop);
    assert!(
        delta.stage_delta.upserted.iter().any(|(k, s)| *k == pl0_key && s.video_asset.as_deref() == Some("blam001_fl") && s.video_playing && s.video_loop),
        "pl 0 视频槽必须出现在 stage_delta.upserted"
    );

    // 4. 验证分屏 clip_rect 通过父平面继承到子图层 bg 1 (half_planeL) / bg 2 (str3_planeR)，delt_planeR 不下发缺失贴图
    let eff = vm.stage().effective_committed_entries();
    let bg1 = eff.iter().find(|(k, _)| *k == LayerKey::new(LayerGroup::Bg, 1)).map(|(_, s)| s).unwrap();
    assert_eq!(bg1.clip_rect, Some([0.0, 0.0, 640.0, 720.0]));
    let bg2 = eff.iter().find(|(k, _)| *k == LayerKey::new(LayerGroup::Bg, 2)).map(|(_, s)| s).unwrap();
    assert_eq!(bg2.clip_rect, Some([880.0, 0.0, 400.0, 720.0]));
    let eg1 = eff.iter().find(|(k, _)| *k == LayerKey::new(LayerGroup::Eg, 1)).map(|(_, s)| s).unwrap();
    assert_eq!(eg1.clip_rect, None, "str3_planeR 分屏白线边框自身严禁被父平面 clip_rect 腰斩");
    let eg2 = eff.iter().find(|(k, _)| *k == LayerKey::new(LayerGroup::Eg, 2)).map(|(_, s)| s).unwrap();
    assert_eq!(eg2.clip_rect, Some([-330.0, -72.0, 640.0, 720.0]), "偏置 half_planeL (310,288) 裁剪区必须随父平面同步平移至右边界 x=310");
    let eg3 = eff.iter().find(|(k, _)| *k == LayerKey::new(LayerGroup::Eg, 3)).map(|(_, s)| s).unwrap();
    assert_eq!(eg3.clip_rect, None, "half_planeLR 分屏白线边框自身严禁被裁剪");
    assert!(!eff.iter().any(|(k, _)| *k == LayerKey::new(LayerGroup::Pl, 3)), "delt_planeR 纯占位平面不应作为缺失贴图槽位下发");

    // 5. 存读档往返验证：StageState 持久化视频名、播放态、循环位与分屏 clip_rect 读档自恢复
    let save_data = vm.export_save_data("p01_s00");
    let json = save_data.to_json_pretty().unwrap();
    let reloaded = SaveSlotData::from_json_str(&json).unwrap();
    let restore_delta = vm.load_save_data(reloaded).unwrap();
    let restored_pl0 = vm.stage().committed.get(&pl0_key).expect("读档后 pl 0 视频槽必须自恢复");
    assert_eq!(restored_pl0.video_asset.as_deref(), Some("blam001_fl"));
    assert!(restored_pl0.video_playing);
    assert!(restored_pl0.video_loop);
    assert!(restore_delta.stage_delta.upserted.iter().any(|(k, s)| *k == pl0_key && s.video_playing && s.video_loop));

    // 6. 推进到 vcom stop + pl 0 离场清空
    let delta2 = vm.advance_user_click().unwrap();
    assert!(!vm.stage().committed.contains_key(&pl0_key), "vcom stop + pl 0 后必须移除视频槽");
    assert!(delta2.stage_delta.removed.contains(&pl0_key));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn test_g3_eyecatch_style_and_year_formulas() {
    let tmp = make_temp_dir("eyecatch_style");
    let script_bytes = build_synthetic_cst(&[
        (0x01, 0x30, "str 50 BG13"),
        (0x01, 0x30, "#150 = 30"),
        (0x01, 0x30, "#151 = 14"),
        (0x01, 0x30, "#152 = 5"),
        (0x01, 0x30, "#153 = 8"),
        (0x01, 0x30, "#154 = -11"),
        (0x01, 0x30, "#155 = 3"),
        (0x01, 0x30, "fesjs eyecatch"),
        (0x01, 0x30, "#154 = 1015"),
        (0x01, 0x30, "fesjs eyecatch"),
        (0x01, 0x20, "过场结束。"),
        (0x01, 0x02, ""),
    ]);
    fs::write(tmp.join("ec_test.cst"), script_bytes).unwrap();

    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("scene", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let vfs = Arc::new(vfs);

    // G3 样式：Grisaia3、无 se906、$154<0 切 bg_overlay_id=0、$154>=1000 保留原值与 abs
    let mut vm3 = CatSceneVm::new(
        GameId::Grisaia3.profile(),
        Arc::clone(&vfs),
        None,
        GlobalState::new(GameId::Grisaia3),
    );
    let d1 = vm3.start_script("ec_test").unwrap();
    let ec1 = d1.eyecatch.expect("第一次应触发 G3 eyecatch");
    assert_eq!(ec1.style, EyecatchStyle::Grisaia3);
    assert_eq!(ec1.se_name, None);
    assert_eq!(ec1.year, -11);
    assert_eq!(ec1.bg_overlay_id, 0);
    assert_eq!(ec1.year_display, 11);

    let d2 = vm3.notify_eyecatch_finished().unwrap();
    let ec2 = d2.eyecatch.expect("第二次应触发 G3 eyecatch");
    assert_eq!(ec2.style, EyecatchStyle::Grisaia3);
    assert_eq!(ec2.bg_overlay_id, 1);
    assert_eq!(ec2.year, 1015);
    assert_eq!(ec2.year_display, 1015);

    // G2 零退化回归：style=Grisaia12 且带 se906
    let mut vm2 = CatSceneVm::new(
        GameId::Grisaia2.profile(),
        Arc::clone(&vfs),
        None,
        GlobalState::new(GameId::Grisaia2),
    );
    let d_g2 = vm2.start_script("ec_test").unwrap();
    let ec_g2 = d_g2.eyecatch.expect("G2 应触发 eyecatch");
    assert_eq!(ec_g2.style, EyecatchStyle::Grisaia12);
    assert_eq!(ec_g2.se_name.as_deref(), Some("se906"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn test_g3_dave_sandbox_startselect_meta_and_progress() {
    // 1. Meta 静态表完备性断言
    let p3 = GameId::Grisaia3.profile();
    assert_eq!((p3.screen_width, p3.screen_height), (1280, 720));
    assert_eq!(p3.title_bgm, "bgmr45");
    assert_eq!(p3.default_start_script, "bla_001A");
    assert_eq!(p3.splash_assets, &["sys_fwlogo", "caution1", "caution2"]);
    assert_eq!(G3_BGM_TRACKS.len(), 108);
    assert_eq!(G3_MOVIES.len(), 12);
    assert_eq!(G3_RECOLLECTIONS.len(), 72);
    assert_eq!(G3_H_RECOLLECTIONS.len(), 13);
    assert_eq!(G3_SYSVOICE_CHARS.len(), 10);
    assert_eq!(G3_SYSVOICE_EVENTS.len(), 29);
    assert_eq!(G3_CHAR_VOLUMES.len(), 11);
    assert_eq!(G3_DAVE_EPISODES.len(), 8);
    assert_eq!(G3_START_CHAPTERS.len(), 4);
    assert_eq!(G3_CG_TABS.len(), 4);
    assert_eq!(G3_CG_TABS.iter().map(|t| t.cg_count).sum::<usize>(), 145);

    // 2. 标题底图切图公式 & startselect $525 与一键全解锁无损放行
    assert_eq!(resolve_g3_title_bg_entry(0, 0), 10);
    assert_eq!(resolve_g3_title_bg_entry(0, 9), 11);
    assert_eq!(resolve_g3_title_bg_entry(0, 27), 12);
    assert_eq!(resolve_g3_title_bg_entry(1, 0), 13);

    let mut gs = GlobalState::new(GameId::Grisaia3);
    assert!(!gs.is_startselect_unlocked(), "首周目 $525==0 应锁定 4 栏仅开序章");
    gs.prefs.preview_unlock_all = true;
    assert!(gs.is_startselect_unlocked(), "开启一键全解锁应立即放行 4 栏");
    assert_eq!(gs.global_vars.get(&525).copied().unwrap_or(0), 0, "一键全解锁绝不可篡改真实 $525");

    // 3. conf_progless 加权进度公式满通关校验
    let mut full_vars = BTreeMap::new();
    full_vars.insert(525, 1);
    full_vars.insert(710, 42);
    full_vars.insert(711, 8);
    full_vars.insert(712, 14);
    full_vars.insert(713, 0b11111);
    full_vars.insert(721, 0xFF);
    full_vars.insert(722, 31);
    let prog = compute_g3_progress(&full_vars);
    assert_eq!(prog.bla_pct, 100);
    assert_eq!(prog.aft_pct, 100);
    assert_eq!(prog.pro_pct, 100);
    assert_eq!(prog.dav_pct, 100);
    assert_eq!(prog.scene_total_pct, 100);
    assert_eq!(prog.overall_pct, 100);

    // 4. 戴夫沙箱：Go_DaveSelect (#540=301 + title) 拦截直跳 EndedToDaveSelect + 存读档锁定 + 原子清零退出
    let tmp = make_temp_dir("dave_sandbox");
    fs::write(
        tmp.join("dav_op.cst"),
        build_synthetic_cst(&[
            (0x01, 0x30, "if(#999 == 0) next Go_DaveSelect"),
            (0x01, 0x30, "next davadv_001"),
        ]),
    )
    .unwrap();
    fs::write(
        tmp.join("Go_DaveSelect.cst"),
        build_synthetic_cst(&[
            (0x01, 0x30, "#540 = 301"),
            (0x01, 0x30, "title"),
        ]),
    )
    .unwrap();
    fs::write(
        tmp.join("davadv_001.cst"),
        build_synthetic_cst(&[
            (0x01, 0x30, "pl 0 video blam003"),
            (0x01, 0x30, "pl 0 vcom play 1"),
            (0x01, 0x30, "rdraw 0"),
            (0x01, 0x20, "戴夫前戏第 1 篇。"),
            (0x01, 0x02, ""),
            (0x01, 0x30, "if(#722 < 1) #722 = 1"),
            (0x01, 0x30, "#710 = 99"),
            (0x01, 0x30, "next Go_DaveSelect"),
        ]),
    )
    .unwrap();

    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("scene", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let mut vm = CatSceneVm::new(p3, Arc::new(vfs), None, GlobalState::new(GameId::Grisaia3));

    // 4a. 关闭前戏 ($999=0) 直跳 Go_DaveSelect -> EndedToDaveSelect
    let d_skip = vm.start_dave_sandbox("dav_op", Some(false)).unwrap();
    assert_eq!(d_skip.state, Some(VmRunState::EndedToDaveSelect));
    assert_eq!(vm.get_global_var(540), 0, "命中 Go_DaveSelect 必须原子清零 #540");

    // 4b. 开启前戏 ($999=1) 播 davadv_001 -> 锁死主线存读档与自动存档，隔离 #710 不污染主线，仅同步 #722
    let d_pro = vm.start_dave_sandbox("dav_op", Some(true)).unwrap();
    assert_eq!(vm.session_mode(), SessionMode::DaveSandbox);
    assert!(vm.is_dave_sandbox_mode());
    assert!(vm.is_save_blocked(), "播 31 篇前戏期间必须锁死主线存读档与自动存档");
    assert_eq!(d_pro.state, Some(VmRunState::WaitingClick));

    let d_done = vm.advance_user_click().unwrap();
    assert_eq!(d_done.state, Some(VmRunState::EndedToDaveSelect));
    assert_eq!(vm.get_global_var(722), 1, "戴夫前戏进度 #722 应正常推进");
    assert_eq!(vm.get_global_var(710), 0, "戴夫沙箱严禁污染主线 #710");
    assert_eq!(vm.get_global_var(540), 0);

    // 4c. 退出戴夫沙箱原子清零 #540 / #999 与舞台/视频
    vm.exit_dave_sandbox();
    assert_eq!(vm.session_mode(), SessionMode::Normal);
    assert!(!vm.is_save_blocked());
    assert_eq!(vm.get_global_var(540), 0);
    assert_eq!(vm.get_global_var(999), 0);
    assert!(vm.stage().committed.is_empty());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn test_g3_real_scripts_video_split_dave_and_zero_unknown() {
    let g3_root = Path::new(G3_ROOT);
    if !g3_root.is_dir() {
        return;
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fix_path = manifest_dir
        .join("..")
        .join("..")
        .join("project")
        .join("patch")
        .join("grisaia3")
        .join("text_fix.json");
    let overlay = Arc::new(TextFixOverlay::from_path(&fix_path).unwrap());

    let (vfs, _) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia3,
        game_root: g3_root.to_path_buf(),
        exe_path: None,
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: true,
    })
    .unwrap();
    assert_eq!(vfs.open_container_fds(), 0);
    let vfs = Arc::new(vfs);
    let p3 = GameId::Grisaia3.profile();

    // 1. 实盘 dav_op.cst ($999=0) -> Go_DaveSelect -> EndedToDaveSelect
    let mut vm = CatSceneVm::new(p3, Arc::clone(&vfs), Some(Arc::clone(&overlay)), GlobalState::new(GameId::Grisaia3));
    let d_op = vm.start_dave_sandbox("dav_op", Some(false)).unwrap();
    assert_eq!(d_op.state, Some(VmRunState::EndedToDaveSelect));
    assert_eq!(vm.chapter_title(), "戴夫冲冲频道");
    assert_eq!(vm.get_global_var(540), 0);

    // 2. 实盘 dav_op.cst ($999=1) -> dave_choise -> davadv_001 推进过开头淡入直至第一句停顿 + 硬锁存档
    let mut d_pro = vm.start_dave_sandbox("dav_op", Some(true)).unwrap();
    for _ in 0..20 {
        if matches!(d_pro.state, Some(VmRunState::WaitingClick)) {
            break;
        }
        if matches!(d_pro.state, Some(VmRunState::WaitingTimer { .. })) {
            d_pro = vm.tick(5000).unwrap();
        } else {
            break;
        }
    }
    assert_eq!(d_pro.state, Some(VmRunState::WaitingClick));
    assert!(vm.is_save_blocked());
    assert_eq!(vm.chapter_title(), "戴夫冲冲频道");
    vm.exit_dave_sandbox();
    assert_eq!(vm.get_global_var(999), 0);
    assert_eq!(vm.get_global_var(540), 0);

    // 3. 实盘 bla_018H.cst：检验章名中文、无静态回退的 pl 1 video blam003 落地 + 存读档恢复 + half_planeL/R 分屏
    vm.set_skip_mode(false);
    let mut d = vm.start_script("bla_018H").unwrap();
    assert_eq!(vm.chapter_title(), "乐园的徒花");
    let mut saw_blam003 = false;
    let mut saw_split_clip = false;
    let mut guard = 0usize;
    while guard < 1200 {
        guard += 1;
        if let Some(pl1) = vm.stage().committed.get(&LayerKey::new(LayerGroup::Pl, 1)) {
            if pl1.video_asset.as_deref() == Some("blam003") && pl1.video_playing {
                saw_blam003 = true;
                // 就在 blam003 播放期间测试存读档自恢复！
                let saved = vm.export_save_data("p01_s01");
                let json = saved.to_json_pretty().unwrap();
                let restored = SaveSlotData::from_json_str(&json).unwrap();
                let r_delta = vm.load_save_data(restored).unwrap();
                let r_pl1 = vm.stage().committed.get(&LayerKey::new(LayerGroup::Pl, 1)).unwrap();
                assert_eq!(r_pl1.video_asset.as_deref(), Some("blam003"));
                assert!(r_pl1.video_playing);
                assert!(r_delta.stage_delta.upserted.iter().any(|(k, s)| *k == LayerKey::new(LayerGroup::Pl, 1) && s.video_asset.as_deref() == Some("blam003")));
            }
        }
        if vm.stage().effective_committed_entries().iter().any(|(_, s)| s.clip_rect.is_some()) {
            saw_split_clip = true;
        }
        if saw_blam003 && saw_split_clip {
            break;
        }
        d = match d.state.clone() {
            Some(VmRunState::WaitingClick) => vm.advance_user_click().unwrap(),
            Some(VmRunState::WaitingTimer { .. }) | Some(VmRunState::WaitingFes { .. }) => vm.tick(5000).unwrap(),
            Some(VmRunState::WaitingEyecatch(_)) => vm.notify_eyecatch_finished().unwrap(),
            Some(VmRunState::WaitingMovie { .. }) => vm.notify_movie_finished().unwrap(),
            _ => break,
        };
    }
    assert!(saw_blam003, "实盘 bla_018H 必须触发 pl 1 video blam003 且存读档自恢复");
    assert!(saw_split_clip, "实盘 bla_018H 必须触发 half_planeL/R 分屏 clip_rect 继承");
    assert!(vm.unknown_command_log.is_empty(), "实盘 bla_018H 存在未识别指令: {:?}", vm.unknown_command_log);

    // 4. 实盘 pro_005.cst / pro_008.cst：宽松 zlib 截断尾 + 章名中文
    let _ = vm.start_script("pro_005").unwrap();
    assert_eq!(vm.chapter_title(), "松嶋满无法反抗！");
    let _ = vm.start_script("pro_008").unwrap();
    assert_eq!(vm.chapter_title(), "难以亲近的猫");
}

#[test]
fn test_legacy_save_slot_backward_compat_and_g3_recollection_end() {
    // 1. 构造不含 video_playing/video_loop/clip_rect 的旧版 SaveSlotData JSON，验证向后兼容
    let legacy_slot = r#"{
        "asset": "bg01",
        "solid_rect": null,
        "x": 0,
        "y": 0,
        "scale_x": 1.0,
        "scale_y": 1.0,
        "rot_deg": 0.0,
        "alpha": 255,
        "visible": true,
        "z_order": 0,
        "tone_rgb": [1.0, 1.0, 1.0],
        "color_mode": "Normal",
        "blur": [0, 0],
        "video_asset": null,
        "ats_points": {}
    }"#;
    let parsed: cs2_core::stage::LayerSlotState = serde_json::from_str(legacy_slot)
        .expect("旧版不含 video_playing/video_loop/clip_rect 的存档槽必须无缝反序列化");
    assert!(!parsed.video_playing);
    assert!(!parsed.video_loop);
    assert_eq!(parsed.clip_rect, None);

    // 2. 验证 G3 回想沙箱注入 #540 并正确响应 end_of_kaisou 1，不污染主线 GlobalState
    let tmp = make_temp_dir("g3_recollection");
    fs::write(
        tmp.join("rec_g3.cst"),
        build_synthetic_cst(&[
            (0x01, 0x30, "view 1 meswnd_h"),
            (0x01, 0x20, "H 场景回想测试句。"),
            (0x01, 0x02, ""),
            (0x01, 0x30, "#711 = 99"),
            (0x01, 0x30, "end_of_kaisou 1"),
            (0x01, 0x30, "next aft_004"),
        ]),
    )
    .unwrap();
    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("scene", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let mut vm = CatSceneVm::new(
        GameId::Grisaia3.profile(),
        Arc::new(vfs),
        None,
        GlobalState::new(GameId::Grisaia3),
    );
    let d1 = vm.start_recollection("rec_g3", 100).unwrap();
    assert_eq!(d1.state, Some(VmRunState::WaitingClick));
    assert!(vm.is_hmwnd(), "view 1 meswnd_h 必须激活 is_hmwnd()");
    assert_eq!(vm.window_mode(), "meswnd_h");
    assert_eq!(vm.get_var(540), 100, "G3 回想沙箱必须注入 #540");

    let d2 = vm.advance_user_click().unwrap();
    assert_eq!(d2.state, Some(VmRunState::EndedRecollection));
    assert_eq!(vm.get_global_var(711), 0, "回想沙箱绝不可污染真实 GlobalState #711");
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn test_grisaia3_pure_byoa_directory_and_17_movies_integrity() {
    let pure_root = Path::new(G3_PURE_BYOA);
    if !pure_root.is_dir() {
        eprintln!("跳过第三部纯净 BYOA 校验：未找到 {G3_PURE_BYOA}");
        return;
    }

    // 1. 根目录严控：精确 20 个核心/语音文件 + 1 个 movie 子目录，严禁残留冗余 PC 封包或补丁杂文件
    let expected_root_files: BTreeSet<&str> = [
        "bgm.int", "config.int", "fes.int", "image.lst", "image00.int", "image01.int",
        "pcm_a.int", "pcm_b.int", "pcm_c.int", "pcm_d.int", "pcm_e.int", "pcm_f.int",
        "pcm_g.int", "pcm_h.int", "pcm_i.int", "pcm_j.int", "pcm_k.int", "pcm_l.int",
        "scene.int", "se.int",
    ]
    .into_iter()
    .collect();
    let mut actual_root_files = BTreeSet::new();
    let mut actual_root_dirs = BTreeSet::new();
    for entry in fs::read_dir(pure_root).unwrap().flatten() {
        let p = entry.path();
        let name = p.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
        if p.is_dir() {
            actual_root_dirs.insert(name);
        } else if p.is_file() {
            assert!(p.metadata().unwrap().len() > 0, "纯净 BYOA 发现空文件: {name}");
            actual_root_files.insert(name);
        }
    }
    let expected_root_owned: BTreeSet<String> =
        expected_root_files.iter().map(|s| s.to_string()).collect();
    assert_eq!(
        actual_root_files, expected_root_owned,
        "纯净 BYOA 根目录文件集合必须精确等于 20 个必需文件，禁止多余/缺失"
    );
    assert_eq!(
        actual_root_dirs,
        BTreeSet::from(["movie".to_string()]),
        "纯净 BYOA 根目录仅允许包含 movie/ 子目录"
    );

    // 2. movie/ 目录严控：精确 17 个 .ogv，零非 .ogv 文件（防 movie_manifest.json 等污染）
    let mut disk_ogvs = BTreeSet::new();
    for entry in fs::read_dir(pure_root.join("movie")).unwrap().flatten() {
        let p = entry.path();
        assert!(p.is_file(), "movie/ 下不得包含子目录: {}", p.display());
        let name = p.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
        assert!(name.ends_with(".ogv"), "movie/ 目录发现非 .ogv 污染文件: {name}");
        assert!(p.metadata().unwrap().len() > 10_000, ".ogv 文件体积异常过小: {name}");
        disk_ogvs.insert(name.trim_end_matches(".ogv").to_string());
    }
    assert_eq!(disk_ogvs.len(), 17, "乐园\\movie\\ 必须精确包含 17 个 .ogv");

    // 3. 挂载纯净单目录 VFS，核验零外部路径泄漏 + 136 个 .cst 精确命中 32 条 text_fix 与全量 movie / pl video 引用
    let (vfs, vhash) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia3,
        game_root: pure_root.to_path_buf(),
        exe_path: None,
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: true,
    })
    .expect("纯净 BYOA 单目录挂载失败");
    for info in vfs.layer_infos() {
        assert!(
            info.source_path.starts_with(G3_PURE_BYOA),
            "VFS 层物理路径泄漏到纯净目录外部: {:?}",
            info
        );
    }
    let tf_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("project")
        .join("patch")
        .join("grisaia3")
        .join("text_fix.json");
    let tf = TextFixOverlay::from_path(&tf_path).expect("加载 G3 text_fix.json 失败");

    let scene_arc = KifArchive::open(&pure_root.join("scene.int"), vhash).unwrap();
    let cst_names: Vec<String> = scene_arc
        .entries()
        .iter()
        .filter(|e| e.key.ends_with(".cst"))
        .map(|e| e.key.rsplit('/').next().unwrap_or(&e.key).to_string())
        .collect();
    assert_eq!(cst_names.len(), 136, "第三部纯净 scene.int 应包含 136 个 .cst");

    let mut total_tf_applied = 0usize;
    let mut script_video_refs = BTreeSet::new();
    for cst_name in &cst_names {
        let resolved = vfs.read_resolved(&format!("scene/{cst_name}")).unwrap();
        let scene = CatScene::parse(
            cst_name,
            &resolved.bytes,
            resolved.encoding,
            vfs.uif_table(),
            Some(&tf),
            ControlCodeCheckMode::Strict,
        )
        .unwrap();
        total_tf_applied += scene.text_fix_applied_count;
        for entry in &scene.entries {
            if entry.kind_lo != 0x30 {
                continue;
            }
            let toks: Vec<&str> = entry.text.split_whitespace().collect();
            for i in 0..toks.len() {
                if toks[i].eq_ignore_ascii_case("movie") && i + 1 < toks.len() {
                    let stem = toks[i + 1]
                        .trim_matches('"')
                        .to_ascii_lowercase()
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or("")
                        .trim_end_matches(".mpg")
                        .trim_end_matches(".ogv")
                        .to_string();
                    if !stem.is_empty() && stem != "stop" && stem != "off" && !stem.starts_with('#') {
                        // 原盘已知废稿 BLA_M006.cst 引用了 movie.int 不存在且 omake_movie 未挂接的 blam006
                        if !(cst_name.eq_ignore_ascii_case("bla_m006.cst") && stem == "blam006") {
                            script_video_refs.insert(stem);
                        }
                    }
                }
                if toks[i].eq_ignore_ascii_case("video") && i + 1 < toks.len() && i >= 2 && toks[i - 2].eq_ignore_ascii_case("pl") {
                    let stem = toks[i + 1]
                        .trim_matches('"')
                        .to_ascii_lowercase()
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or("")
                        .trim_end_matches(".mpg")
                        .trim_end_matches(".ogv")
                        .to_string();
                    if !stem.is_empty() && stem != "off" && stem != "stop" {
                        script_video_refs.insert(stem);
                    }
                }
            }
        }
    }
    assert_eq!(total_tf_applied, 32, "纯净 BYOA 136 个 .cst 应精确命中全部 32 条 text_fix");

    // 校验全作剧本引用 + G3_MOVIES 12 项均 100% 命中磁盘 17 条 .ogv 且 resolve_movie_ogv_path_ci 可解析
    for mv in &script_video_refs {
        assert!(
            disk_ogvs.contains(mv),
            "G3 剧本引用了缺失的 .ogv: {mv} (disk={disk_ogvs:?})"
        );
        assert!(
            resolve_movie_ogv_path_ci(mv, None, Some(pure_root)).is_some(),
            "resolve_movie_ogv_path_ci 未能解析剧本视频: {mv}"
        );
    }
    for spec in G3_MOVIES {
        let key = spec.asset_name.to_ascii_lowercase();
        assert!(
            disk_ogvs.contains(&key),
            "G3_MOVIES 条目缺失 .ogv: {key}"
        );
        assert!(
            resolve_movie_ogv_path_ci(&key, None, Some(pure_root)).is_some(),
            "resolve_movie_ogv_path_ci 未能解析 G3_MOVIES 条目: {key}"
        );
    }
    for ogv in &disk_ogvs {
        assert!(
            resolve_movie_ogv_path_ci(ogv, None, Some(pure_root)).is_some(),
            "resolve_movie_ogv_path_ci 未能解析磁盘 .ogv: {ogv}"
        );
    }
}

/// 构造标准 CatSystem2 `<1024B` 填充版 HG-3（模拟原版编码器将 `<1024B` 像素先填充至 1024B 再做 4 分段交错 + Elias RLE + zlib）。
fn build_synthetic_padded_hg3(width: u32, height: u32, top_down_rgba: &[u8]) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    let w = width as usize;
    let h = height as usize;
    let stride = w * 4;
    let expected = stride * h;
    assert_eq!(top_down_rgba.len(), expected);

    // 1. Top-Down RGBA -> Bottom-Up BGRA
    let mut bgra = vec![0u8; expected];
    for y in 0..h {
        let src_row = (h - 1 - y) * stride;
        let dst_row = y * stride;
        for x in 0..w {
            let s = src_row + x * 4;
            let d = dst_row + x * 4;
            bgra[d] = top_down_rgba[s + 2];     // B
            bgra[d + 1] = top_down_rgba[s + 1]; // G
            bgra[d + 2] = top_down_rgba[s];     // R
            bgra[d + 3] = top_down_rgba[s + 3]; // A
        }
    }

    // 2. 逆 2D 差分（从底行到第 1 行垂直差分，第 0 行水平差分）
    let mut delta = bgra.clone();
    for y in (1..h).rev() {
        let row = y * stride;
        let prev = (y - 1) * stride;
        for x in 0..stride {
            delta[row + x] = bgra[row + x].wrapping_sub(bgra[prev + x]);
        }
    }
    for x in (4..stride).rev() {
        delta[x] = bgra[x].wrapping_sub(bgra[x - 4]);
    }

    // 3. 填充至 1024B 并执行 Zigzag + 4 分段 2-bit 交错
    let padded_len = expected.max(1024);
    let mut padded = vec![0u8; padded_len];
    padded[..expected].copy_from_slice(&delta);
    let sect = padded_len / 4;
    let mut rle_plain = vec![0u8; padded_len];
    for i in 0..sect {
        let zz = |b: u8| -> u8 {
            let s = b as i8;
            if s < 0 {
                (((!b) << 1) | 1) as u8
            } else {
                b << 1
            }
        };
        let v0 = zz(padded[i * 4]);
        let v1 = zz(padded[i * 4 + 1]);
        let v2 = zz(padded[i * 4 + 2]);
        let v3 = zz(padded[i * 4 + 3]);
        rle_plain[i] = ((v0 >> 6) & 0x03) | (((v1 >> 6) & 0x03) << 2) | (((v2 >> 6) & 0x03) << 4) | (((v3 >> 6) & 0x03) << 6);
        rle_plain[sect + i] = ((v0 >> 4) & 0x03) | (((v1 >> 4) & 0x03) << 2) | (((v2 >> 4) & 0x03) << 4) | (((v3 >> 4) & 0x03) << 6);
        rle_plain[sect * 2 + i] = ((v0 >> 2) & 0x03) | (((v1 >> 2) & 0x03) << 2) | (((v2 >> 2) & 0x03) << 4) | (((v3 >> 2) & 0x03) << 6);
        rle_plain[sect * 3 + i] = (v0 & 0x03) | ((v1 & 0x03) << 2) | ((v2 & 0x03) << 4) | ((v3 & 0x03) << 6);
    }

    // 4. Elias-Gamma RLE：copy_flag = 1，先写 out_len 再写单段 run = padded_len
    let mut bits: Vec<u8> = Vec::new();
    bits.push(1); // 起始为 copy 段
    for n in [padded_len, padded_len] {
        assert!(n >= 1);
        let k = (usize::BITS - n.leading_zeros() - 1) as usize;
        for _ in 0..k {
            bits.push(0);
        }
        bits.push(1);
        for shift in (0..k).rev() {
            bits.push(((n >> shift) & 1) as u8);
        }
    }
    // 补一次零段防越界读空
    let mut cmd_bytes = vec![0u8; (bits.len() + 7) / 8 + 4];
    for (idx, b) in bits.iter().enumerate() {
        if *b != 0 {
            cmd_bytes[idx / 8] |= 1 << (idx % 8);
        }
    }

    let compress = |raw: &[u8]| -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap()
    };
    let data_z = compress(&rle_plain);
    let cmd_z = compress(&cmd_bytes);

    // 5. 拼装 stdinfo + img0000 块与 HG-3 头部
    let mut stdinfo = Vec::new();
    stdinfo.extend_from_slice(&width.to_le_bytes());
    stdinfo.extend_from_slice(&height.to_le_bytes());
    stdinfo.extend_from_slice(&32u32.to_le_bytes());
    stdinfo.extend_from_slice(&0i32.to_le_bytes());
    stdinfo.extend_from_slice(&0i32.to_le_bytes());
    stdinfo.extend_from_slice(&width.to_le_bytes());
    stdinfo.extend_from_slice(&height.to_le_bytes());
    stdinfo.extend_from_slice(&0u32.to_le_bytes());
    stdinfo.extend_from_slice(&0i32.to_le_bytes());
    stdinfo.extend_from_slice(&0i32.to_le_bytes());

    let mut img_body = Vec::new();
    img_body.extend_from_slice(&0u32.to_le_bytes());
    img_body.extend_from_slice(&height.to_le_bytes());
    img_body.extend_from_slice(&(data_z.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(rle_plain.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(cmd_z.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(cmd_bytes.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&data_z);
    img_body.extend_from_slice(&cmd_z);

    let make_tag = |name: &[u8; 8], body: &[u8], is_last: bool| -> Vec<u8> {
        let mut t = Vec::new();
        t.extend_from_slice(name);
        let next_off = if is_last { 0u32 } else { (16 + body.len()) as u32 };
        t.extend_from_slice(&next_off.to_le_bytes());
        t.extend_from_slice(&(body.len() as u32).to_le_bytes());
        t.extend_from_slice(body);
        t
    };

    let t_std = make_tag(b"stdinfo\0", &stdinfo, false);
    let t_img = make_tag(b"img0000\0", &img_body, true);

    let mut out = Vec::new();
    out.extend_from_slice(b"HG-3");
    out.extend_from_slice(&12u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // entry next_off = 0
    out.extend_from_slice(&0u32.to_le_bytes()); // entry_id = 0
    out.extend_from_slice(&t_std);
    out.extend_from_slice(&t_img);
    out
}

#[test]
fn test_hg3_small_image_lt1024_zero_noise() {
    // 1. 合成 16x10 (<1024B = 640B) 填充至 1024B 的 HG-3，验证位级精确还原零花屏
    let w = 16u32;
    let h = 10u32;
    let mut expected_rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let r = (180 + (x * 4) as u8).min(255);
            let g = (120 + (y * 6) as u8).min(255);
            let b = (100 + ((x + y) * 3) as u8).min(255);
            let a = if x == 0 || y == 0 { 0 } else { 255 };
            expected_rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    let hg3_bytes = build_synthetic_padded_hg3(w, h, &expected_rgba);
    let decoded = Hg3Image::decode(&hg3_bytes).expect("合成 <1024B HG-3 解码失败");
    let frame = &decoded.entries[0].frames[0];
    assert_eq!((frame.pixel_w, frame.pixel_h), (w, h));
    assert_eq!(frame.rgba, expected_rgba, "<1024B HG-3 解码像素必须与原图逐字节一致");

    // 2. 实盘 G3 <1024B 嘴层（Tjbs01l_0002/0004/0006/0007/0009）零蓝绿花屏噪点验证
    let g3_dir = if Path::new(G3_PURE_BYOA).is_dir() {
        Path::new(G3_PURE_BYOA)
    } else if Path::new(G3_ROOT).is_dir() {
        Path::new(G3_ROOT)
    } else {
        return;
    };
    let (vfs, _) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia3,
        game_root: g3_dir.to_path_buf(),
        exe_path: None,
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: false,
    })
    .unwrap();

    for sample in [
        "image/tjbs01l_0002.hg3",
        "image/tjbs01l_0004.hg3",
        "image/tjbs01l_0006.hg3",
        "image/tjbs01l_0007.hg3",
        "image/tjbs01l_0009.hg3",
    ] {
        let raw = vfs.read_bytes(sample).expect(sample);
        let img = Hg3Image::decode(&raw).expect(sample);
        let fr = &img.entries[0].frames[0];
        let byte_len = (fr.pixel_w as usize) * (fr.pixel_h as usize) * 4;
        assert!(byte_len < 1024, "{sample} 应为 <1024B 小图，实际 {byte_len}B");
        let mut blue_green_noise = 0usize;
        let mut opaque_px = 0usize;
        for px in fr.rgba.chunks_exact(4) {
            let (r, g, b, a) = (px[0] as i32, px[1] as i32, px[2] as i32, px[3]);
            if a > 16 {
                opaque_px += 1;
                if b > r + 40 || g > r + 40 {
                    blue_green_noise += 1;
                }
            }
        }
        assert!(opaque_px > 0, "{sample} 应包含可见嘴部像素");
        assert_eq!(
            blue_green_noise, 0,
            "{sample} ({}x{}) 解码仍出现蓝绿花屏噪点: {blue_green_noise}/{opaque_px}",
            fr.pixel_w, fr.pixel_h
        );
    }
}

#[test]
fn test_vm_exec_layer_cmd_comma_continuation_token_merge() {
    let tmp = make_temp_dir("g3_comma_merge");
    fs::write(
        tmp.join("comma_test.cst"),
        build_synthetic_cst(&[
            (0x01, 0x30, "fw 0 Tmir01f,2,0,3,3 ,1 0 443 0"),
            (0x01, 0x30, "cg 1 Tjbs01l,1 ,0 ,3,3 640 720 0 0"),
            (0x01, 0x30, "rdraw 0"),
            (0x01, 0x20, "空格续接逗号合并测试。"),
            (0x01, 0x02, ""),
        ]),
    )
    .unwrap();

    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("scene", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let mut vm = CatSceneVm::new(
        GameId::Grisaia3.profile(),
        Arc::new(vfs),
        None,
        GlobalState::new(GameId::Grisaia3),
    );
    let d = vm.start_script("comma_test").unwrap();
    assert_eq!(d.state, Some(VmRunState::WaitingClick));

    let fw0 = vm
        .stage()
        .committed
        .get(&LayerKey::new(LayerGroup::Fw, 0))
        .expect("fw 0 必须成功落位");
    assert_eq!(fw0.asset, "Tmir01f,2,0,3,3,1");
    assert_eq!((fw0.x, fw0.y), (0, 443));

    let cg1 = vm
        .stage()
        .committed
        .get(&LayerKey::new(LayerGroup::Cg, 1))
        .expect("cg 1 必须成功落位");
    assert_eq!(cg1.asset, "Tjbs01l,1,0,3,3");
    assert_eq!((cg1.x, cg1.y), (640, 720));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn test_vm_unvoiced_line_clears_last_voice_name_and_rollback_restores() {
    let tmp = make_temp_dir("g3_voice_clear");
    fs::write(
        tmp.join("voice_clear.cst"),
        build_synthetic_cst(&[
            (0x01, 0x30, "pcm JB_dav_001_001"),
            (0x01, 0x21, "ＪＢ"),
            (0x01, 0x20, "「喂、买来了哦！」"),
            (0x01, 0x02, ""),
            (0x01, 0x20, "ＪＢ盛气凌人地将牙刷摔在桌上。"),
            (0x01, 0x02, ""),
        ]),
    )
    .unwrap();

    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("scene", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let mut vm = CatSceneVm::new(
        GameId::Grisaia3.profile(),
        Arc::new(vfs),
        None,
        GlobalState::new(GameId::Grisaia3),
    );

    let d1 = vm.start_script("voice_clear").unwrap();
    assert_eq!(d1.state, Some(VmRunState::WaitingClick));
    assert_eq!(
        vm.audio_state().last_voice_name.as_deref(),
        Some("JB_dav_001_001"),
        "有语音句必须记录 last_voice_name"
    );

    let d2 = vm.advance_user_click().unwrap();
    assert_eq!(d2.state, Some(VmRunState::WaitingClick));
    assert_eq!(
        vm.audio_state().last_voice_name, None,
        "无语音旁白句必须清空 last_voice_name 使重播喇叭置灰"
    );

    let d_back = vm.step_back().unwrap().expect("应存在可回退快照");
    assert_eq!(d_back.state, Some(VmRunState::WaitingClick));
    assert_eq!(
        vm.audio_state().last_voice_name.as_deref(),
        Some("JB_dav_001_001"),
        "回退到上一句有语音对白时应恢复 last_voice_name"
    );

    let _ = fs::remove_dir_all(&tmp);
}

/// 构造合成 24bpp HG-3（支持 `<1024B` 填充至 1024B 与 `>=1024B` 非 4 字节对齐向上 4 对齐）。
fn build_synthetic_padded_hg3_24bpp(
    width: u32,
    height: u32,
    top_down_rgb: &[u8],
    forced_padded_len: Option<usize>,
) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    let w = width as usize;
    let h = height as usize;
    let stride = w * 3;
    let expected = stride * h;
    assert_eq!(top_down_rgb.len(), expected);

    let mut bgr = vec![0u8; expected];
    for y in 0..h {
        let src_row = (h - 1 - y) * stride;
        let dst_row = y * stride;
        for x in 0..w {
            let s = src_row + x * 3;
            let d = dst_row + x * 3;
            bgr[d] = top_down_rgb[s + 2];
            bgr[d + 1] = top_down_rgb[s + 1];
            bgr[d + 2] = top_down_rgb[s];
        }
    }

    let mut delta = bgr.clone();
    for y in (1..h).rev() {
        let row = y * stride;
        let prev = (y - 1) * stride;
        for x in 0..stride {
            delta[row + x] = bgr[row + x].wrapping_sub(bgr[prev + x]);
        }
    }
    for x in (3..stride).rev() {
        delta[x] = bgr[x].wrapping_sub(bgr[x - 3]);
    }

    let aligned = ((expected + 3) & !3).max(1024);
    let padded_len = forced_padded_len.unwrap_or(aligned);
    let mut padded = vec![0u8; padded_len.max(expected)];
    padded[..expected].copy_from_slice(&delta);
    let sect = padded_len / 4;
    let mut rle_plain = vec![0u8; padded_len];
    for i in 0..sect {
        let zz = |b: u8| -> u8 {
            if (b as i8) < 0 {
                (((!b) << 1) | 1) as u8
            } else {
                b << 1
            }
        };
        let v0 = zz(padded[i * 4]);
        let v1 = zz(padded[i * 4 + 1]);
        let v2 = zz(padded[i * 4 + 2]);
        let v3 = zz(padded[i * 4 + 3]);
        rle_plain[i] = ((v0 >> 6) & 0x03)
            | (((v1 >> 6) & 0x03) << 2)
            | (((v2 >> 6) & 0x03) << 4)
            | (((v3 >> 6) & 0x03) << 6);
        rle_plain[sect + i] = ((v0 >> 4) & 0x03)
            | (((v1 >> 4) & 0x03) << 2)
            | (((v2 >> 4) & 0x03) << 4)
            | (((v3 >> 4) & 0x03) << 6);
        rle_plain[sect * 2 + i] = ((v0 >> 2) & 0x03)
            | (((v1 >> 2) & 0x03) << 2)
            | (((v2 >> 2) & 0x03) << 4)
            | (((v3 >> 2) & 0x03) << 6);
        rle_plain[sect * 3 + i] =
            (v0 & 0x03) | ((v1 & 0x03) << 2) | ((v2 & 0x03) << 4) | ((v3 & 0x03) << 6);
    }

    let mut bits: Vec<u8> = Vec::new();
    bits.push(1);
    for n in [padded_len, padded_len] {
        let k = (usize::BITS - n.leading_zeros() - 1) as usize;
        for _ in 0..k {
            bits.push(0);
        }
        bits.push(1);
        for shift in (0..k).rev() {
            bits.push(((n >> shift) & 1) as u8);
        }
    }
    let mut cmd_bytes = vec![0u8; (bits.len() + 7) / 8 + 4];
    for (idx, b) in bits.iter().enumerate() {
        if *b != 0 {
            cmd_bytes[idx / 8] |= 1 << (idx % 8);
        }
    }

    let compress = |raw: &[u8]| -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap()
    };
    let data_z = compress(&rle_plain);
    let cmd_z = compress(&cmd_bytes);

    let mut stdinfo = Vec::new();
    stdinfo.extend_from_slice(&width.to_le_bytes());
    stdinfo.extend_from_slice(&height.to_le_bytes());
    stdinfo.extend_from_slice(&24u32.to_le_bytes());
    stdinfo.extend_from_slice(&0i32.to_le_bytes());
    stdinfo.extend_from_slice(&0i32.to_le_bytes());
    stdinfo.extend_from_slice(&width.to_le_bytes());
    stdinfo.extend_from_slice(&height.to_le_bytes());
    stdinfo.extend_from_slice(&0u32.to_le_bytes());
    stdinfo.extend_from_slice(&0i32.to_le_bytes());
    stdinfo.extend_from_slice(&0i32.to_le_bytes());

    let mut img_body = Vec::new();
    img_body.extend_from_slice(&0u32.to_le_bytes());
    img_body.extend_from_slice(&height.to_le_bytes());
    img_body.extend_from_slice(&(data_z.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(rle_plain.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(cmd_z.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(cmd_bytes.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&data_z);
    img_body.extend_from_slice(&cmd_z);

    let make_tag = |name: &[u8; 8], body: &[u8], is_last: bool| -> Vec<u8> {
        let mut t = Vec::new();
        t.extend_from_slice(name);
        let next_off = if is_last { 0u32 } else { (16 + body.len()) as u32 };
        t.extend_from_slice(&next_off.to_le_bytes());
        t.extend_from_slice(&(body.len() as u32).to_le_bytes());
        t.extend_from_slice(body);
        t
    };
    let t_std = make_tag(b"stdinfo\0", &stdinfo, false);
    let t_img = make_tag(b"img0000\0", &img_body, true);

    let mut out = Vec::new();
    out.extend_from_slice(b"HG-3");
    out.extend_from_slice(&12u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&t_std);
    out.extend_from_slice(&t_img);
    out
}

#[test]
fn test_hg3_24bpp_small_and_non_mult4_boundaries() {
    // 1. 24bpp <1024B 奇数尺寸 (15x10 = 450B -> 填充 1024B) 逐字节精准还原
    for (w, h) in [(15u32, 10u32), (101u32, 10u32)] {
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        let mut expected_rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 7 + y * 3) % 251) as u8;
                let g = ((x * 5 + y * 11) % 251) as u8;
                let b = ((x * 13 + y * 2) % 251) as u8;
                rgb.extend_from_slice(&[r, g, b]);
                expected_rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        let hg3 = build_synthetic_padded_hg3_24bpp(w, h, &rgb, None);
        let decoded = Hg3Image::decode(&hg3).expect("24bpp HG-3 边界尺寸应解码成功");
        let fr = &decoded.entries[0].frames[0];
        assert_eq!((fr.pixel_w, fr.pixel_h), (w, h));
        assert_eq!(fr.rgba, expected_rgba, "24bpp {w}x{h} 像素必须逐字节一致");
    }

    // 2. 畸形非 4 对齐 rle_buf（101x10=3030B 未向上对齐到 3032B）必须安全返回 Truncated 错误而非静默填零或 Panic
    let rgb_bad = vec![128u8; 101 * 10 * 3];
    let hg3_bad = build_synthetic_padded_hg3_24bpp(101, 10, &rgb_bad, Some(3030));
    assert!(
        Hg3Image::decode(&hg3_bad).is_err(),
        "4 分段不足 expected_pixels_bytes 的畸形 24bpp HG-3 必须返回错误"
    );
}
