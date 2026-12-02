//! 全三部曲重度多线程扫雷集成测试（标注 `#[ignore]`，日常秒级回归跳过，按需 `-- --ignored` 执行）。

use std::path::Path;
use std::sync::Arc;

use cs2_core::anm::{AnmFile, DeterministicRng};
use cs2_core::config::{parse_cglist_dat, parse_fes, parse_nametable_csv, parse_vram_xml};
use cs2_core::crypto::extract_pe_keys_from_file;
use cs2_core::cst::CatScene;
use cs2_core::encoding::{EncodingPolicy, UifTable};
use cs2_core::evb::EvbArchive;
use cs2_core::hg3::{Hg3DecodeOptions, Hg3Image};
use cs2_core::kif::{open_kif_list, KifArchive};
use cs2_core::profile::{mount_game_vfs, GameId, GameMountConfig};
use cs2_core::text_fix::ControlCodeCheckMode;

const G1_ROOT: &str = r"U:\anti\yz\raw_games\灰色的果实";
const G1_PATCH_V12: &str = r"U:\垃圾\新建文件夹\新建文件夹\灰色的果实-翻译补丁v1.2";
const G2_ROOT: &str = r"U:\anti\yz\raw_games\灰色的迷宫\灰色的迷宫";
const G3_ROOT: &str = r"U:\BaiduNetdiskDownload\新建文件夹\灰色的乐园";

#[test]
#[ignore = "全三部曲约 26 万张 HG-3 全像素多线程扫雷，耗时超过 30 秒，仅手动显式运行"]
fn test_full_trilogy_multithreaded_sweep() {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);

    // 1. 验证三部曲 VFS 挂载与常驻容器 FD <= 10 红线
    let (vfs1, vhash1) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: G1_ROOT.into(),
        exe_path: Some(Path::new(G1_PATCH_V12).join("Grisaia_chs.exe")),
        v_code2_override: None,
        patch_bundle_dir: Some(G1_PATCH_V12.into()),
        outer_patch_dir: None,
        mount_audio_archives: true,
    })
    .unwrap();
    assert_eq!(vfs1.open_container_fds(), 0);
    assert!(vfs1.mapped_container_count() > 0);

    let (vfs2, vhash2) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia2,
        game_root: G2_ROOT.into(),
        exe_path: Some(Path::new(G2_ROOT).join("Grisaia2.exe")),
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: true,
    })
    .unwrap();
    assert_eq!(vfs2.open_container_fds(), 0);
    assert!(vfs2.mapped_container_count() >= 18);

    let (vfs3, vhash3) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia3,
        game_root: G3_ROOT.into(),
        exe_path: Some(Path::new(G3_ROOT).join("Grisaia3.exe")),
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: true,
    })
    .unwrap();
    assert_eq!(vfs3.open_container_fds(), 0);
    assert!(vfs3.mapped_container_count() > 0);

    // 2. 验证三部曲 PE 密钥提取
    assert_eq!(
        extract_pe_keys_from_file(&Path::new(G1_PATCH_V12).join("Grisaia_chs.exe"))
            .unwrap()
            .v_code2,
        "FW-6JD55162"
    );
    assert_eq!(
        extract_pe_keys_from_file(&Path::new(G2_ROOT).join("Grisaia2.exe"))
            .unwrap()
            .v_code2,
        "FW-QFPK7UBJ"
    );
    assert_eq!(
        extract_pe_keys_from_file(&Path::new(G3_ROOT).join("Grisaia3.exe"))
            .unwrap()
            .v_code2,
        "FW-4NPY6FSY"
    );

    // 2.5 验证 Shift-JIS 语音文件名（pcm_a/d/e.int）零 U+FFFD 且可按日文原名精确检索
    for (arc_name, expected_key) in [
        ("pcm_a.int", "yum_com52_★由美子001_20100912_024a.ogg"),
        ("pcm_d.int", "mak_com12_共通由美子_002_20100922_007a.ogg"),
        ("pcm_e.int", "sac_com48_蒔菜分岐用_20100421_011.ogg"),
    ] {
        let pcm_arc = KifArchive::open(&Path::new(G1_ROOT).join(arc_name), vhash1).unwrap();
        assert!(
            pcm_arc.entries().iter().all(|e| !e.raw_name.contains('\u{FFFD}')),
            "{arc_name} 存在 U+FFFD 损坏文件名"
        );
        assert!(
            pcm_arc.contains(expected_key),
            "{arc_name} 应可按 CP932 还原后的 UTF-8 名检索: {expected_key}"
        );
    }

    // 2.6 验证真实超大 CG (bg31L.hg3) 降采样与真彩色通道方向（防通道反转回归）
    {
        let g1_img_arc = KifArchive::open(&Path::new(G1_ROOT).join("image.int"), vhash1).unwrap();
        let bg_raw = g1_img_arc.read("bg31l.hg3").unwrap();
        let bg = Hg3Image::decode(&bg_raw).unwrap();
        let f = &bg.entries[0].frames[0];
        assert_eq!((f.logical_w, f.logical_h), (2560, 1440));
        assert_eq!((f.pixel_w, f.pixel_h), (1920, 1080));
        assert!(f.non_lru);
        // 全不透明 CG 的全部像素 Alpha 必须为 255
        assert!(f.rgba.chunks_exact(4).all(|px| px[3] == 255));
        // 顶部中央蓝天像素 (x=960, y=50) 必定满足 B > R + 60
        let sky_off = (50 * 1920 + 960) * 4;
        assert!(
            f.rgba[sky_off + 2] > f.rgba[sky_off].saturating_add(60),
            "bg31L 顶部蓝天像素 RGB 异常: {:?}",
            &f.rgba[sky_off..sky_off + 4]
        );
    }

    // 3. 多线程扫雷所有图像封包的 .hg3 与 .anm（0 错误）
    let mut img_arcs: Vec<(String, Arc<KifArchive>)> = vec![
        (
            "G1/image.int".into(),
            Arc::new(KifArchive::open(&Path::new(G1_ROOT).join("image.int"), vhash1).unwrap()),
        ),
        (
            "G1/UPDATE00.INT".into(),
            Arc::new(KifArchive::open(&Path::new(G1_ROOT).join("UPDATE00.INT"), vhash1).unwrap()),
        ),
        (
            "G1/UPDATE01.INT".into(),
            Arc::new(KifArchive::open(&Path::new(G1_PATCH_V12).join("UPDATE01.INT"), vhash1).unwrap()),
        ),
        (
            "G2/image.int".into(),
            Arc::new(KifArchive::open(&Path::new(G2_ROOT).join("image.int"), vhash2).unwrap()),
        ),
    ];
    for (vi, vol) in open_kif_list(&Path::new(G3_ROOT).join("image.lst"), vhash3)
        .unwrap()
        .into_iter()
        .enumerate()
    {
        img_arcs.push((format!("G3/image{vi:02}.int"), vol));
    }

    for (label, arc) in img_arcs {
        let indices: Vec<usize> = (0..arc.len()).collect();
        let chunk_sz = (indices.len() + threads - 1).max(1) / threads.max(1);
        let mut errs = Vec::new();
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in indices.chunks(chunk_sz.max(1)) {
                let a = Arc::clone(&arc);
                let lbl = label.clone();
                handles.push(scope.spawn(move || {
                    let mut local_errs = Vec::new();
                    let opts = Hg3DecodeOptions::default();
                    for &idx in chunk {
                        let e = &a.entries()[idx];
                        if e.key.ends_with(".hg3") {
                            if let Err(err) = a
                                .read_by_index(idx)
                                .and_then(|b| Hg3Image::decode_with_options(&b, opts))
                            {
                                local_errs.push(format!("{lbl}/{}: {err}", e.raw_name));
                            }
                        } else if e.key.ends_with(".anm") {
                            match a.read_by_index(idx).and_then(|b| AnmFile::parse(&b)) {
                                Ok(anm) => {
                                    let mut prog = anm.into_program();
                                    let mut rng = DeterministicRng::new(1);
                                    if let Err(err) = prog.step(16, &mut rng) {
                                        local_errs.push(format!("{lbl}/{} step: {err}", e.raw_name));
                                    }
                                }
                                Err(err) => local_errs.push(format!("{lbl}/{}: {err}", e.raw_name)),
                            }
                        }
                    }
                    local_errs
                }));
            }
            for h in handles {
                errs.extend(h.join().unwrap());
            }
        });
        assert!(
            errs.is_empty(),
            "{label} 扫雷存在 {} 个错误，前 5 个: {:?}",
            errs.len(),
            &errs[..errs.len().min(5)]
        );
    }

    // 4. 验证三部曲全部 .cst + EVB + config.int + fes.int 零错误
    let uif = UifTable::from_file(&Path::new(G1_PATCH_V12).join("uif_config.json")).unwrap();
    for (path, vhash, pol, use_uif) in [
        (Path::new(G1_ROOT).join("scene.int"), vhash1, EncodingPolicy::RawShiftJis, false),
        (Path::new(G1_PATCH_V12).join("UPDATE01.INT"), vhash1, EncodingPolicy::ShiftJisWithUif, true),
        (Path::new(G2_ROOT).join("scene.int"), vhash2, EncodingPolicy::RawShiftJis, false),
        (Path::new(G3_ROOT).join("scene.int"), vhash3, EncodingPolicy::Gb18030, false),
    ] {
        let arc = KifArchive::open(&path, vhash).unwrap();
        for (i, e) in arc.entries().iter().enumerate() {
            if e.key.ends_with(".cst") {
                let raw = arc.read_by_index(i).unwrap();
                CatScene::parse(
                    &e.raw_name,
                    &raw,
                    pol,
                    if use_uif { Some(&uif) } else { None },
                    None,
                    ControlCodeCheckMode::Strict,
                )
                .unwrap();
            }
        }
    }

    let evb = EvbArchive::open(&Path::new(G2_ROOT).join("Grisaia2_cn.cpk")).unwrap();
    assert_eq!(evb.len(), 937);
    for (i, e) in evb.entries().iter().enumerate() {
        let slice = evb.slice_by_index(i).unwrap();
        if e.key.ends_with(".cst") {
            CatScene::parse(&e.raw_path, slice, EncodingPolicy::Gb18030, None, None, ControlCodeCheckMode::Strict).unwrap();
        }
    }

    for (root, vhash) in [(G1_ROOT, vhash1), (G2_ROOT, vhash2), (G3_ROOT, vhash3)] {
        let cfg = KifArchive::open(&Path::new(root).join("config.int"), vhash).unwrap();
        assert!(!parse_nametable_csv(&cfg.read("nametable.csv").unwrap(), EncodingPolicy::RawShiftJis, None).is_empty());
        assert!(!parse_cglist_dat(&cfg.read("cglist.dat").unwrap()).unwrap().groups.is_empty());
        assert!(!parse_vram_xml(&cfg.read("vram.xml").unwrap(), EncodingPolicy::RawShiftJis, None).planes.is_empty());
        let fes = KifArchive::open(&Path::new(root).join("fes.int"), vhash).unwrap();
        for (i, e) in fes.entries().iter().enumerate() {
            if e.key.ends_with(".fes") {
                parse_fes(&e.raw_name, &fes.read_by_index(i).unwrap(), EncodingPolicy::RawShiftJis, None).unwrap();
            }
        }
    }
}
