//! Batch 2 核心内核深度回归测试：
//! - 独立递归下降表达式 / 引号分词 / 批量槽位
//! - 富文本 IR (`Vec<TextSpan>`) 与 Ruby 注音 / 控制符
//! - 双缓冲舞台原子提交 / `pending_wipe` 清空 / Skip & Prev Instant Commit
//! - 显式调用栈 (`call`/`ret`) + NVL 累积 + 存读档正交验证 + 回退快照 Ring Buffer
//! - 物理隔离 `GlobalState` + 11 页签 UTF-8 存档往返字节级一致
//! - 8+ 路分角色音频路由 + Skip 拦截 `pcm` + 切句中断开关
//! - 第一部 15 条精校 `text_fix.json` 实盘 CRC16 + Strict 控制符校验
//! - G3 720p `vram.xml` 校准 + 4 张整屏合成 PNG 落盘 (`stage_verify/`)
//! - 第一部全量可达剧本 + 二/三部全量脚本解析与 VM 冒烟（0 未知核心指令 / 0 Panic / 0 死循环）

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

use cs2_core::audio::{AudioDelta, VoiceChannelRouter};
use cs2_core::config::parse_vram_xml;
use cs2_core::cst::{tokenize_cs2_command, CatScene, CstEntryKind};
use cs2_core::encoding::EncodingPolicy;
use cs2_core::expr::{
    eval_bool, eval_i32, parse_slot_selector, parse_var_assignment, split_if_statement, AssignOp,
};
use cs2_core::kif::KifArchive;
use cs2_core::profile::{mount_game_vfs, GameId, GameMountConfig};
use cs2_core::richtext::{parse_cs2_richtext, TextAlign, TextSpan};
use cs2_core::save::{GlobalState, SaveManager, SaveSlotId};
use cs2_core::stage::{
    calibrate_vram_planes, compose_sprite_from_vfs, render_committed_stage_to_rgba,
    write_rgba_png, DoubleBufferedStage, LayerGroup, LayerKey, LayerSlotState, TransitionSpec,
};
use cs2_core::text_fix::{ControlCodeCheckMode, TextFixOverlay};
use cs2_core::vfs::Cs2Vfs;
use cs2_core::vm::{dirty_flags, CatSceneVm, VmRunState};

const G1_ROOT: &str = r"U:\anti\yz\raw_games\灰色的果实";
const G1_PATCH_V12: &str = r"U:\垃圾\新建文件夹\新建文件夹\灰色的果实-翻译补丁v1.2";
const G2_ROOT: &str = r"U:\anti\yz\raw_games\灰色的迷宫";
const G3_ROOT: &str = r"U:\BaiduNetdiskDownload\新建文件夹\灰色的乐园";
const G1_TEXT_FIX_JSON: &str =
    r"U:\anti\yz\projects\GrisaiaTrilogy_iOS\project\patch\grisaia1\text_fix.json";
const STAGE_VERIFY_DIR: &str = r"U:\anti\yz\scratchpad\261201\stage_verify";

/// 构造内存合成明文 `.cst` 字节流（用于纯单元测试，无需外部资产盘）。
fn build_synthetic_cst(entries: &[(u8, &str)]) -> Vec<u8> {
    let mut string_table = Vec::new();
    let mut offsets = Vec::with_capacity(entries.len());
    for &(kind_lo, text) in entries {
        offsets.push(string_table.len() as u32);
        string_table.push(0x01);
        string_table.push(kind_lo);
        string_table.extend_from_slice(text.as_bytes());
        string_table.push(0);
    }

    let input_count = 1u32;
    let inputs_bytes = input_count * 8;
    let entry_table_off = inputs_bytes;
    let string_table_off = entry_table_off + (entries.len() as u32) * 4;
    let data_size = 16 + string_table_off + string_table.len() as u32;

    let mut body = Vec::with_capacity(data_size as usize);
    body.extend_from_slice(&data_size.to_le_bytes());
    body.extend_from_slice(&input_count.to_le_bytes());
    body.extend_from_slice(&entry_table_off.to_le_bytes());
    body.extend_from_slice(&string_table_off.to_le_bytes());
    // 1 input block
    body.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    for off in offsets {
        body.extend_from_slice(&off.to_le_bytes());
    }
    body.extend_from_slice(&string_table);

    let mut cst = Vec::with_capacity(16 + body.len());
    cst.extend_from_slice(b"CatScene");
    cst.extend_from_slice(&0u32.to_le_bytes()); // comp_size == 0 => 明文
    cst.extend_from_slice(&(body.len() as u32).to_le_bytes());
    cst.extend_from_slice(&body);
    cst
}

#[test]
fn test_expr_evaluator_and_tokenizer() {
    let mut vars = BTreeMap::new();
    vars.insert(300usize, 3i32);
    vars.insert(953usize, 320i32);
    vars.insert(612usize, 0b0001i32);
    let lookup = |idx: usize| vars.get(&idx).copied().unwrap_or(0);

    assert_eq!(eval_i32("512-192", &lookup, 0).unwrap(), 320);
    assert_eq!(eval_i32("#(950+#300)+80", &lookup, 0).unwrap(), 400);
    assert_eq!(eval_i32("@-512", &lookup, 1024).unwrap(), 512);
    assert_eq!(eval_i32("10 / 0", &lookup, 0).unwrap(), 0); // 除零安全不 panic
    assert_eq!(eval_i32("10%3", &lookup, 0).unwrap(), 1); // 无空格取模不能被百分比后缀吞噬
    assert_eq!(eval_i32("10 % 3", &lookup, 0).unwrap(), 1);
    assert_eq!(eval_i32("150%", &lookup, 0).unwrap(), 150);
    assert_eq!(eval_i32("(100+50)%", &lookup, 0).unwrap(), 150);
    assert_eq!(eval_i32("(#612|(1<<3))", &lookup, 0).unwrap(), 0b1001);
    assert!(eval_bool("#300 == 3 && (#612 & 1) != 0", &lookup).unwrap());
    assert!(!eval_bool("#300 == 2 || (#612 & (1<<3)) != 0", &lookup).unwrap());

    let (cond, rest) = split_if_statement("if(#849==0 && (#612&(1<<3))==0) movie blaed 0 100")
        .expect("should split if");
    assert_eq!(cond, "#849==0 && (#612&(1<<3))==0");
    assert_eq!(rest, "movie blaed 0 100");

    let assign = parse_var_assignment("#(950+#300)=512-192", &lookup)
        .unwrap()
        .unwrap();
    assert_eq!(assign.target_var, 953);
    assert_eq!(assign.op, AssignOp::Set);
    assert_eq!(assign.rhs_value, 320);

    // 批量槽位与引号串分词
    assert_eq!(parse_slot_selector("[0-3]", 8), Some(vec![0, 1, 2, 3]));
    assert_eq!(parse_slot_selector("[1,3-4]", 8), Some(vec![1, 3, 4]));
    let toks = tokenize_cs2_command(r#"scene "带空格 的标题" 100 // 注释忽略"#);
    assert_eq!(toks, vec!["scene", "带空格 的标题", "100"]);
}

#[test]
fn test_richtext_ir_and_ruby_parsing() {
    let mut strs = BTreeMap::new();
    strs.insert(60usize, "多汁雄二".to_string());
    let rt = parse_cs2_richtext(
        r"我是$str60，[入巢/いりす][春亲/はるちか]\n\c0xff0000;\fl警告\c\fn\w30;\@[普通括号]",
        &strs,
    );
    assert_eq!(rt.plain_text, "我是多汁雄二，入巢春亲\n警告[普通括号]");
    assert!(rt.spans.iter().any(|s| matches!(
        s,
        TextSpan::Ruby { base, ruby, .. } if base == "入巢" && ruby == "いりす"
    )));
    assert!(rt.spans.iter().any(|s| matches!(s, TextSpan::NewLine)));
    assert!(rt.spans.iter().any(|s| matches!(s, TextSpan::PauseMs(500))));
    assert!(rt.spans.iter().any(|s| matches!(s, TextSpan::WaitClick)));
    assert!(rt.spans.iter().any(|s| matches!(
        s,
        TextSpan::Text {
            text,
            color_rgb: Some(0xFF0000),
            font_size_delta: 6,
            align: TextAlign::Left,
        } if text == "警告"
    )));
}

#[test]
fn test_double_buffered_stage_and_wipe_cleanup() {
    let profile = GameId::Grisaia1.profile();
    let mut stage = DoubleBufferedStage::new(None, &profile);
    stage.stage_upsert(
        LayerKey::new(LayerGroup::Bg, 0),
        LayerSlotState::new(LayerGroup::Bg, 0, "bg02"),
    );
    stage.pending_wipe = Some(TransitionSpec {
        kind: "wipe".into(),
        mask_name: Some("wipe03b".into()),
        duration_ms: 1000,
        reversed: false,
    });
    // 提交前 committed 仍为空
    assert!(stage.committed.is_empty());
    assert!(stage.has_pending_changes());

    // 正常原子提交后：committed 更新，pending_wipe 清空
    let d1 = stage.commit(None, false);
    assert!(d1.changed);
    assert_eq!(d1.upserted.len(), 1);
    assert_eq!(d1.transition.as_ref().unwrap().duration_ms, 1000);
    assert!(stage.pending_wipe.is_none());
    assert_eq!(stage.committed.len(), 1);

    // Skip 模式下走 Instant Commit（duration_ms == 0）
    stage.stage_upsert(
        LayerKey::new(LayerGroup::Cg, 0),
        LayerSlotState::new(LayerGroup::Cg, 0, "Tama03l,1,1,2,2"),
    );
    let d2 = stage.commit(Some(TransitionSpec::fade_frames(60)), true);
    assert!(d2.changed);
    assert_eq!(d2.transition.as_ref().unwrap().duration_ms, 0);
}

#[test]
fn test_vm_call_stack_nvl_rollback_choices_and_save_isolation() {
    let temp_dir = std::env::temp_dir().join(format!(
        "grisaia_vm_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temp_dir);
    let scripts_dir = temp_dir.join("scripts");
    let save_dir = temp_dir.join("saves");
    std::fs::create_dir_all(&scripts_dir).unwrap();

    // 构造父脚本 main.cst -> call sub_nvl -> 返回后 fselect dave_select -> branch_a
    let main_cst = build_synthetic_cst(&[
        (0x30, "scene \"序章 测试\""),
        (0x30, "#10 = 42"),      // 局部
        (0x30, "#710 = 7"),      // 全局 (512..=1023)
        (0x30, "bgm 0 bgm02"),
        (0x30, "wipe wipe03b 60"),
        (0x30, "wait 10"),       // 无图层改动时 wait 绝不能误吞 pending_wipe
        (0x30, "bg 0 black 0 0 0"),
        (0x30, "rdraw 30"),
        (0x30, "pcm AMA_test_001"),
        (0x21, "天音"),
        (0x20, "父脚本第一句"),
        (0x02, ""),
        (0x30, "call sub_nvl"),
        (0x21, "雄二"),
        (0x20, "返回父脚本成功"),
        (0x02, ""),
        (0x30, "fselect dave_select"),
        (0xF1, "100"),           // 中间夹杂 DebugLine 不得截断选项
        (0x30, "0 branch_a 选择A"),
        (0xF1, "101"),
        (0x30, "1 branch_b 选择B"),
    ]);
    let sub_cst = build_synthetic_cst(&[
        (0x30, "novel on"),
        (0x20, "子脚本NVL第一行"),
        (0x02, ""),              // 0x02: NVL 停顿但保留同页累积
        (0x20, "\\r"),           // \r 排版空行，绝不清页也不触发幽灵停顿
        (0x20, "\\n子脚本NVL第二行"),
        (0x03, ""),              // 0x03: NVL 停顿并在下次推进时清页
        (0x20, "子脚本NVL新的一页"),
        (0x02, ""),
        (0x30, "novel off"),
        (0x30, "ret"),
    ]);
    let branch_a_cst = build_synthetic_cst(&[
        (0x30, "cgflag test_cg_01"),
        (0x20, "进入了分支A"),
        (0x02, ""),
    ]);

    std::fs::write(scripts_dir.join("main.cst"), main_cst).unwrap();
    std::fs::write(scripts_dir.join("sub_nvl.cst"), sub_cst).unwrap();
    std::fs::write(scripts_dir.join("branch_a.cst"), branch_a_cst).unwrap();

    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("test_scripts", &scripts_dir, EncodingPolicy::Utf8, Some("scene"));
    let profile = GameId::Grisaia1.profile();
    let save_mgr = SaveManager::new(&save_dir, profile).unwrap();
    let gs = GlobalState::new(GameId::Grisaia1);

    let mut vm = CatSceneVm::new(profile, Arc::new(vfs), None, gs);

    // 1. 启动并推进过 wait 10，到达父脚本第一句（验证 wipe03b 未被 wait 10 误吞 + 剥离 scene 引号）
    let d0 = vm.start_script("main").unwrap();
    assert!(matches!(d0.state, Some(VmRunState::WaitingTimer { .. })));
    let d1 = vm.tick(500).unwrap();
    assert_eq!(d1.speaker, "天音");
    assert_eq!(d1.richtext.plain_text, "父脚本第一句");
    assert_eq!(vm.chapter_title(), "序章 测试");
    assert_eq!(
        d1.stage_delta
            .transition
            .as_ref()
            .and_then(|t| t.mask_name.as_deref()),
        Some("wipe03b"),
        "无图层改动的 wait 绝不能误吞 pending_wipe"
    );
    assert!(d0.audio_deltas.iter().any(|a| matches!(a, AudioDelta::PlayBgm { loop_all: true, .. })));
    assert!(d1.audio_deltas.iter().any(|a| matches!(a, AudioDelta::PlayVoice { channel_id: 1, .. })));

    // 停在带说话人对白句时存档并读档，验证 speaker 与 is_current_read 绝不丢失！
    let speaker_save = vm.export_save_data("p01_s01");
    assert_eq!(speaker_save.speaker, "天音", "停顿点存档绝不能丢失当前说话人");
    let d1_reloaded = vm.load_save_data(speaker_save).unwrap();
    assert_eq!(d1_reloaded.speaker, "天音");
    assert!(d1_reloaded.is_current_read, "读档后必须保留正确 entry_index 已读判定");

    // 2. 推进进入子脚本 NVL 第 1 行 -> \r + 第 2 行（0x03 清页停顿）-> 新的一页
    let d2 = vm.advance_user_click().unwrap();
    assert_eq!(vm.call_stack_depth(), 1);
    assert!(d2.novel_mode);
    assert_eq!(d2.richtext.plain_text, "子脚本NVL第一行");

    let d3 = vm.advance_user_click().unwrap();
    assert_eq!(d3.richtext.plain_text, "子脚本NVL第一行\n\n子脚本NVL第二行");
    // 此时停在 0x03，尚未清页；存档必须完整保留两行及 nvl_clear_on_next_advance = true
    let slot_id = SaveSlotId::Normal { page: 1, slot: 0 };
    let save_data = vm.export_save_data(slot_id.key());
    assert!(save_data.nvl_clear_on_next_advance);
    assert!(!save_data.local_vars.contains_key(&710)); // 全局变量 #710 严禁混入单局存档
    assert_eq!(save_data.local_vars.get(&10), Some(&42));
    assert_eq!(save_data.call_stack.len(), 1);
    let json1 = save_data.to_json_pretty().unwrap();
    let roundtrip = cs2_core::save::SaveSlotData::from_json_str(&json1).unwrap();
    let json2 = roundtrip.to_json_pretty().unwrap();
    assert_eq!(json1, json2, "单局存档 JSON 往返必须字节级完全一致");

    let mut gs_disk = vm.global_state.clone();
    save_mgr.save_slot(slot_id, &save_data, &mut gs_disk).unwrap();

    // 点击继续后，0x03 清页生效，新的一页仅含“子脚本NVL新的一页”
    let d3b = vm.advance_user_click().unwrap();
    assert_eq!(d3b.richtext.plain_text, "子脚本NVL新的一页");

    // 4. 继续推进返回父脚本 -> fselect dave_select 挂起 -> 自动存档触发
    let d4 = vm.advance_user_click().unwrap();
    assert_eq!(vm.call_stack_depth(), 0);
    assert!(!d4.novel_mode);
    assert_eq!(d4.speaker, "雄二");
    assert_eq!(d4.richtext.plain_text, "返回父脚本成功");

    let d5 = vm.advance_user_click().unwrap();
    assert!(d5.auto_save_requested);
    assert_ne!(d5.dirty_mask & dirty_flags::CHOICES, 0);
    let choice_seq = match d5.state {
        Some(VmRunState::WaitingChoice { choice_seq, ref fes_name, ref options }) => {
            assert_eq!(fes_name.as_deref(), Some("dave_select"));
            assert_eq!(options.len(), 2);
            assert_eq!(options[0].label, "选择A");
            choice_seq
        }
        other => panic!("期望 WaitingChoice，实际 {other:?}"),
    };
    // 验证在 fselect dave_select 处存档读档能完整保留 fes_name
    let choice_save = vm.export_save_data("auto_s00");
    assert_eq!(choice_save.pending_choice_fes.as_deref(), Some("dave_select"));
    // 错误 choice_seq 必须被拒
    assert!(vm.submit_choice(choice_seq + 99, 0).is_err());

    // 5. 测试 `< Prev` 回退一步回到“返回父脚本成功”，再回退到“子脚本NVL新的一页”，再回退到“子脚本NVL第一行\n\n子脚本NVL第二行”
    let back1 = vm.step_back().unwrap().expect("应可回退到返回父脚本句");
    assert_eq!(back1.richtext.plain_text, "返回父脚本成功");
    assert_eq!(back1.speaker, "雄二");
    let back2 = vm.step_back().unwrap().expect("应可回退到子脚本NVL新的一页");
    assert!(back2.novel_mode);
    assert_eq!(vm.call_stack_depth(), 1);
    assert_eq!(back2.richtext.plain_text, "子脚本NVL新的一页");
    let back3 = vm.step_back().unwrap().expect("应可回退到0x03清页前的完整第一页");
    assert_eq!(back3.richtext.plain_text, "子脚本NVL第一行\n\n子脚本NVL第二行");

    // 6. 推进到选项并选择分支 A，验证全局变量 #710 与 cgflag 更新
    let _ = vm.advance_user_click().unwrap(); // 清页 -> 子脚本NVL新的一页
    let _ = vm.advance_user_click().unwrap(); // 返回父脚本成功
    let d_sel = vm.advance_user_click().unwrap();
    let seq2 = match d_sel.state {
        Some(VmRunState::WaitingChoice { choice_seq, .. }) => choice_seq,
        _ => panic!("应重新进入 WaitingChoice"),
    };
    let d_br = vm.submit_choice(seq2, 0).unwrap();
    assert_eq!(d_br.richtext.plain_text, "进入了分支A");
    assert!(vm.global_state.unlocked_cgs.contains("test_cg_01"));
    vm.set_var(710, 99);

    // 7. 读回早先在子脚本 0x03 停顿点保存的存档：调用栈与 NVL 必须完整恢复，下次推进清页，且 GlobalState 绝不被回滚！
    let loaded = save_mgr.load_slot(slot_id).unwrap();
    let d_load = vm.load_save_data(loaded).unwrap();
    assert_eq!(vm.call_stack_depth(), 1);
    assert!(d_load.novel_mode);
    assert_eq!(d_load.richtext.plain_text, "子脚本NVL第一行\n\n子脚本NVL第二行");
    assert_eq!(vm.get_var(710), 99, "读档绝不能覆盖 GlobalState 全局变量");
    assert!(vm.global_state.unlocked_cgs.contains("test_cg_01"));
    let d_after_load_clear = vm.advance_user_click().unwrap();
    assert_eq!(d_after_load_clear.richtext.plain_text, "子脚本NVL新的一页");

    // 8. 校验 11 页签枚举与 All Delete 不伤 GlobalState
    let tabs = SaveSlotId::all_tabs(&profile);
    assert_eq!(tabs.len(), 11);
    assert_eq!(tabs[0], "01");
    assert_eq!(tabs[8], "09");
    assert_eq!(tabs[9], "QL");
    assert_eq!(tabs[10], "Auto");

    let summaries = save_mgr.list_tab_summaries("01", &gs_disk);
    assert_eq!(summaries.len(), 8);
    assert!(summaries[0].exists);
    assert_eq!(summaries[0].chapter_title, "序章 测试");
    let removed = save_mgr.delete_all_normal(&mut gs_disk).unwrap();
    assert_eq!(removed, 1);
    assert!(save_mgr.load_global_state().is_ok());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_audio_routing_and_skip_pcm_interception() {
    let router = VoiceChannelRouter::new();
    assert_eq!(router.resolve_channel("YUM_com01_001", ""), 0);
    assert_eq!(router.resolve_channel("AMA_ama_001_001", ""), 1);
    assert_eq!(router.resolve_channel("MIC_mic_001_001", ""), 2);
    assert_eq!(router.resolve_channel("MAK_mak_001_001", ""), 3);
    assert_eq!(router.resolve_channel("SAC_sac_001_001", ""), 4);
    assert_eq!(router.resolve_channel("CHI_com01_001", ""), 5);
    assert_eq!(router.resolve_channel("ASA_yuj_001_001", ""), 6);
    assert_eq!(router.resolve_channel("JB_com01_001", ""), 7);
    assert_eq!(router.resolve_channel("KAZ_001", ""), 8);

    // 验证 Skip 模式拦截 pcm 解码与播放
    let temp_dir = std::env::temp_dir().join(format!("grisaia_skip_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    let cst = build_synthetic_cst(&[
        (0x30, "pcm YUM_com01_001"),
        (0x21, "由美子"),
        (0x20, "第一句测试语音"),
        (0x02, ""),
        (0x30, "pcm AMA_com01_002"),
        (0x21, "天音"),
        (0x20, "第二句快进被拦截"),
        (0x02, ""),
    ]);
    std::fs::write(temp_dir.join("skip_test.cst"), cst).unwrap();
    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("s", &temp_dir, EncodingPolicy::Utf8, Some("scene"));
    let profile = GameId::Grisaia1.profile();
    let mut vm = CatSceneVm::new(profile, Arc::new(vfs), None, GlobalState::new(GameId::Grisaia1));
    let d1 = vm.start_script("skip_test").unwrap();
    assert!(d1.audio_deltas.iter().any(|a| matches!(a, AudioDelta::PlayVoice { channel_id: 0, .. })));

    vm.set_skip_mode(true);
    let d2 = vm.advance_user_click().unwrap();
    assert!(
        !d2.audio_deltas.iter().any(|a| matches!(a, AudioDelta::PlayVoice { .. })),
        "Skip 模式必须拦截 pcm 语音播放"
    );
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_g1_text_fix_15_entries_strict_real_assets() {
    if !Path::new(G1_ROOT).is_dir() || !Path::new(G1_PATCH_V12).is_dir() {
        eprintln!("跳过实盘测试：本地未挂载第一部原盘");
        return;
    }
    let overlay = TextFixOverlay::from_path(Path::new(G1_TEXT_FIX_JSON))
        .expect("加载 project/patch/grisaia1/text_fix.json 失败");
    assert_eq!(overlay.total_entries(), 15);

    let cfg = GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: G1_ROOT.into(),
        exe_path: Some(format!(r"{G1_PATCH_V12}\Grisaia_chs.exe").into()),
        v_code2_override: None,
        patch_bundle_dir: Some(G1_PATCH_V12.into()),
        outer_patch_dir: None,
        mount_audio_archives: false,
    };
    let (vfs, _) = mount_game_vfs(&cfg).unwrap();

    let target_scripts = [
        ("ama07.cst", 2usize),
        ("ama08.cst", 2),
        ("com38a.cst", 1),
        ("com38b.cst", 1),
        ("com38c.cst", 1),
        ("mak_009.cst", 1),
        ("mak_011.cst", 1),
        ("mak_018.cst", 1),
        ("mak_019.cst", 1),
        ("sac_013.cst", 1),
        ("sac_022.cst", 1),
        ("sac_bad.cst", 2),
    ];

    let mut total_applied = 0usize;
    for (sname, expected_hits) in target_scripts {
        let res = vfs.read_resolved(&format!("scene/{sname}")).unwrap();
        let cst = CatScene::parse(
            sname,
            &res.bytes,
            res.encoding,
            vfs.uif_table(),
            Some(&overlay),
            ControlCodeCheckMode::Strict,
        )
        .unwrap_or_else(|e| panic!("{sname} Strict text_fix 校验失败: {e}"));
        assert_eq!(
            cst.text_fix_applied_count, expected_hits,
            "{sname} 命中条数不符"
        );
        total_applied += cst.text_fix_applied_count;

        if sname == "sac_022.cst" {
            assert!(cst.entries[1104].text.trim().is_empty(), "sac_022[1104] 错字人名应已清空");
        }
        if sname == "com38a.cst" {
            assert_eq!(cst.entries[57].text, "str 60 The·难以接近的人");
        }
        if sname == "ama07.cst" {
            assert_eq!(cst.entries[0].text, "scene 于是永无止境的惩罚…");
        }
    }
    assert_eq!(total_applied, 15, "全部 15 条精校补丁必须 100% 精确命中");
}

#[test]
fn test_trilogy_stage_verify_pngs_and_g3_720p_calibration() {
    if !Path::new(G1_ROOT).is_dir() || !Path::new(G3_ROOT).is_dir() {
        eprintln!("跳过实盘舞台合成验图：本地未挂载原盘");
        return;
    }

    // 1. G1 开场舞台整屏合成（驱动真实 com01.cst 到第一句对白 + 立绘）
    let g1_cfg = GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: G1_ROOT.into(),
        exe_path: Some(format!(r"{G1_PATCH_V12}\Grisaia_chs.exe").into()),
        v_code2_override: None,
        patch_bundle_dir: Some(G1_PATCH_V12.into()),
        outer_patch_dir: None,
        mount_audio_archives: false,
    };
    let (g1_vfs, _) = mount_game_vfs(&g1_cfg).unwrap();
    let g1_vfs = Arc::new(g1_vfs);
    let g1_profile = GameId::Grisaia1.profile();
    let g1_fix = Arc::new(TextFixOverlay::from_path(Path::new(G1_TEXT_FIX_JSON)).unwrap());
    let mut g1_vm = CatSceneVm::new(
        g1_profile,
        Arc::clone(&g1_vfs),
        Some(g1_fix),
        GlobalState::new(GameId::Grisaia1),
    );
    // 直接从 com01 开场推进几步直到有背景展示（也同时叠加一张经典天音立绘验证 CPU 差分合成）
    let _ = g1_vm.start_script("com01").unwrap();
    for _ in 0..4 {
        let _ = g1_vm.advance_user_click().unwrap();
    }
    let mut g1_stage_map = g1_vm.stage().committed.clone();
    // 叠加天音差分立绘验证多部件合成
    let mut ama_slot = LayerSlotState::new(LayerGroup::Cg, 0, "Tama03l,1,1,2,2");
    ama_slot.x = 512;
    ama_slot.y = 576;
    g1_stage_map.insert(LayerKey::new(LayerGroup::Cg, 0), ama_slot);
    let g1_rgba = render_committed_stage_to_rgba(&g1_stage_map, &g1_vfs, &g1_profile);
    let p1 = Path::new(STAGE_VERIFY_DIR).join("01_g1_opening.png");
    write_rgba_png(&p1, g1_profile.screen_width, g1_profile.screen_height, &g1_rgba).unwrap();
    assert!(p1.is_file());

    // 验证立绘 CPU 差分预合成与 ats 锚点
    let composed_ama = compose_sprite_from_vfs(&g1_vfs, "Tama03l,1,1,2,2", None, &g1_profile).unwrap();
    assert!(composed_ama.pixel_w > 300 && composed_ama.pixel_h > 500);
    assert!(composed_ama.ats_anchors.iter().any(|a| a.ats_id == 1));
    assert!(composed_ama.ats_anchors.iter().any(|a| a.ats_id == 2));

    // 2. G3 720p vram.xml 动态校准校验
    let g3_cfg = GameMountConfig {
        game_id: GameId::Grisaia3,
        game_root: G3_ROOT.into(),
        exe_path: Some(format!(r"{G3_ROOT}\Grisaia3.exe").into()),
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: false,
    };
    let (g3_vfs, _) = mount_game_vfs(&g3_cfg).unwrap();
    let g3_vfs = Arc::new(g3_vfs);
    let g3_profile = GameId::Grisaia3.profile();
    let vram_res = g3_vfs.read_resolved("config/vram.xml").unwrap();
    let raw_vram = parse_vram_xml(&vram_res.bytes, vram_res.encoding, g3_vfs.uif_table());
    assert_eq!(raw_vram.planes[0].pos_x, 512);
    assert_eq!(raw_vram.planes[0].pos_y, 288);
    let calibrated = calibrate_vram_planes(&raw_vram, &g3_profile);
    for idx in 0..=7 {
        assert_eq!(calibrated[idx].base_x, 640, "G3 pl0{idx} base_x 必须校准为 640");
        assert_eq!(calibrated[idx].base_y, 360, "G3 pl0{idx} base_y 必须校准为 360");
        assert_eq!(calibrated[idx].pos_x, 640, "G3 pl0{idx} pos_x 必须校准为 640");
        assert_eq!(calibrated[idx].pos_y, 360, "G3 pl0{idx} pos_y 必须校准为 360");
    }

    // 3. G3 常规背景 (1280x720)
    let mut g3_bg_map = BTreeMap::new();
    g3_bg_map.insert(
        LayerKey::new(LayerGroup::Bg, 0),
        LayerSlotState::new(LayerGroup::Bg, 0, "bg01"),
    );
    let g3_bg_rgba = render_committed_stage_to_rgba(&g3_bg_map, &g3_vfs, &g3_profile);
    let p2 = Path::new(STAGE_VERIFY_DIR).join("02_g3_regular_bg.png");
    write_rgba_png(&p2, g3_profile.screen_width, g3_profile.screen_height, &g3_bg_rgba).unwrap();

    // 4. G3 立绘差分合成居中对齐 (1280x720, x=640, y=720)
    let mut g3_chara_map = g3_bg_map.clone();
    let mut g3_chara = LayerSlotState::new(LayerGroup::Cg, 0, "Tama01l,1,1,l,l");
    g3_chara.x = 640;
    g3_chara.y = 720;
    g3_chara_map.insert(LayerKey::new(LayerGroup::Cg, 0), g3_chara);
    let g3_chara_rgba = render_committed_stage_to_rgba(&g3_chara_map, &g3_vfs, &g3_profile);
    let p3 = Path::new(STAGE_VERIFY_DIR).join("03_g3_sprite_composed.png");
    write_rgba_png(&p3, g3_profile.screen_width, g3_profile.screen_height, &g3_chara_rgba).unwrap();

    // 5. G3 超大降采样纵卷/宽幅大 CG（校验 logical_w/h 不变与 non_lru == true）
    let oversized = compose_sprite_from_vfs(&g3_vfs, "aft016aL", None, &g3_profile).unwrap();
    assert!(oversized.non_lru, "2560x1440 大 CG 必须标记 non_lru = true");
    assert_eq!(oversized.logical_w, 2560);
    assert_eq!(oversized.logical_h, 1440);
    assert!(oversized.pixel_w <= 1920);
    assert!(oversized.pixel_scale < 1.0);
    let mut g3_cg_map = BTreeMap::new();
    let mut cg_slot = LayerSlotState::new(LayerGroup::Eg, 0, "aft016aL");
    // 逻辑画布 2560x1440 居中截窗（偏移 (-640, -360)）模拟镜头居于大 CG 中央
    cg_slot.x = -640;
    cg_slot.y = -360;
    g3_cg_map.insert(LayerKey::new(LayerGroup::Eg, 0), cg_slot);
    let g3_cg_rgba = render_committed_stage_to_rgba(&g3_cg_map, &g3_vfs, &g3_profile);
    let p4 = Path::new(STAGE_VERIFY_DIR).join("04_g3_oversized_cg.png");
    write_rgba_png(&p4, g3_profile.screen_width, g3_profile.screen_height, &g3_cg_rgba).unwrap();

    for p in [&p1, &p2, &p3, &p4] {
        assert!(p.is_file() && std::fs::metadata(p).unwrap().len() > 5000);
    }
}

#[test]
fn test_g1_reachable_and_trilogy_vm_smoke_zero_unknown_core_cmds() {
    if !Path::new(G1_ROOT).is_dir() || !Path::new(G2_ROOT).is_dir() || !Path::new(G3_ROOT).is_dir() {
        eprintln!("跳过全三部曲 VM 冒烟：本地未挂载全部三部原盘");
        return;
    }

    // 第一部：从 start.cst 出发 BFS 发现全部可达脚本，并在纯 Rust 无 GUI VM 中 Skip 模式跑穿每一份可达剧本！
    let g1_cfg = GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: G1_ROOT.into(),
        exe_path: Some(format!(r"{G1_PATCH_V12}\Grisaia_chs.exe").into()),
        v_code2_override: None,
        patch_bundle_dir: Some(G1_PATCH_V12.into()),
        outer_patch_dir: None,
        mount_audio_archives: false,
    };
    let (g1_vfs, _) = mount_game_vfs(&g1_cfg).unwrap();
    let g1_vfs = Arc::new(g1_vfs);
    let g1_fix = Arc::new(TextFixOverlay::from_path(Path::new(G1_TEXT_FIX_JSON)).unwrap());

    // BFS 收集第一部可达脚本图
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    queue.push_back("start.cst".to_string());
    while let Some(cur) = queue.pop_front() {
        if !visited.insert(cur.clone()) {
            continue;
        }
        let Ok(res) = g1_vfs.read_resolved(&format!("scene/{cur}")) else {
            continue;
        };
        let cst = CatScene::parse(
            &cur,
            &res.bytes,
            res.encoding,
            g1_vfs.uif_table(),
            Some(&g1_fix),
            ControlCodeCheckMode::Strict,
        )
        .unwrap();
        let mut in_fselect = false;
        for e in &cst.entries {
            if e.kind != CstEntryKind::Command {
                in_fselect = false;
                continue;
            }
            let line = e.text.trim();
            let toks = tokenize_cs2_command(line);
            if toks.is_empty() {
                continue;
            }
            let head = toks[0].to_ascii_lowercase();
            if head == "fselect" {
                in_fselect = true;
                continue;
            }
            if in_fselect {
                if toks[0].parse::<i32>().is_ok() && toks.len() >= 2 {
                    let mut tgt = toks[1].to_ascii_lowercase();
                    if !tgt.ends_with(".cst") {
                        tgt.push_str(".cst");
                    }
                    queue.push_back(tgt);
                    continue;
                } else {
                    in_fselect = false;
                }
            }
            // 处理 if(...) next X 以及直接 next/call X
            let sub = split_if_statement(line).map(|(_, r)| r).unwrap_or(line);
            let stoks = tokenize_cs2_command(sub);
            if stoks.len() >= 2 && matches!(stoks[0].to_ascii_lowercase().as_str(), "next" | "jump" | "call") {
                let mut tgt = stoks[1].to_ascii_lowercase();
                if !tgt.ends_with(".cst") {
                    tgt.push_str(".cst");
                }
                queue.push_back(tgt);
            }
        }
    }
    assert!(visited.len() >= 150, "第一部可达脚本数异常偏低: {}", visited.len());

    // 逐个在纯 Rust VM 中以 Skip 模式跑穿所有第一部可达脚本（每个脚本内部单脚本跑完，不跨死循环）
    let mut vm = CatSceneVm::new(
        GameId::Grisaia1.profile(),
        Arc::clone(&g1_vfs),
        Some(g1_fix),
        GlobalState::new(GameId::Grisaia1),
    );
    vm.global_state.prefs.skip_read_only = false;
    let mut total_dialogues = 0usize;
    let mut total_choices = 0usize;
    for sname in &visited {
        let Ok(_) = g1_vfs.read_resolved(&format!("scene/{sname}")) else {
            continue;
        };
        vm.set_skip_mode(true);
        let mut d = vm.start_script(sname).unwrap();
        let mut step_guard = 0usize;
        while step_guard < 4000 {
            step_guard += 1;
            if (d.dirty_mask & dirty_flags::DIALOGUE) != 0 {
                total_dialogues += 1;
            }
            match d.state.clone() {
                Some(VmRunState::WaitingClick) => {
                    // 若已经切换到其他脚本则结束当前单脚本冒烟，避免重复跑公共链
                    let (cur_s, _) = vm.current_location();
                    if cur_s != *sname {
                        break;
                    }
                    d = vm.advance_user_click().unwrap();
                }
                Some(VmRunState::WaitingChoice { .. }) => {
                    total_choices += 1;
                    break;
                }
                Some(VmRunState::WaitingMovie { .. }) => {
                    d = vm.notify_movie_finished().unwrap();
                }
                Some(VmRunState::WaitingEyecatch(_)) => {
                    d = vm.notify_eyecatch_finished().unwrap();
                }
                Some(VmRunState::WaitingTimer { .. }) | Some(VmRunState::WaitingFes { .. }) => {
                    d = vm.tick(5000).unwrap();
                }
                Some(VmRunState::EndedToTitle)
                | Some(VmRunState::EndedRecollection)
                | Some(VmRunState::EndedToDaveSelect)
                | Some(VmRunState::Idle)
                | None => break,
            }
        }
        assert!(step_guard < 4000, "脚本 {sname} 疑似死循环");
    }
    assert!(
        vm.unknown_command_log.is_empty(),
        "第一部可达脚本存在未识别核心指令: {:?}",
        vm.unknown_command_log
    );
    assert!(total_dialogues > 5000, "第一部跑穿对白数应远大于 5000，实际 {total_dialogues}");
    assert!(total_choices >= 10, "第一部应命中全部 fselect 分支点，实际 {total_choices}");

    // 第二部 & 第三部：全量所有 .cst 脚本解析 + 逐脚本 VM Skip 跑穿冒烟（含 dave_select 等多分支，0 未知核心指令 / 0 Panic / 0 死循环）
    for (gid, root, exe, expected_select_script) in [
        (
            GameId::Grisaia2,
            G2_ROOT,
            format!(r"{G2_ROOT}\Grisaia2.exe"),
            "dave_select_00.cst",
        ),
        (
            GameId::Grisaia3,
            G3_ROOT,
            format!(r"{G3_ROOT}\Grisaia3.exe"),
            "bla018g_select.cst",
        ),
    ] {
        let cfg = GameMountConfig {
            game_id: gid,
            game_root: root.into(),
            exe_path: Some(exe.into()),
            v_code2_override: None,
            patch_bundle_dir: None,
            outer_patch_dir: None,
            mount_audio_archives: false,
        };
        let (vfs, vhash) = mount_game_vfs(&cfg).unwrap();
        let vfs = Arc::new(vfs);
        let scene_arc = KifArchive::open(&Path::new(root).join("scene.int"), vhash).unwrap();
        let mut all_scripts: Vec<String> = scene_arc
            .entries()
            .iter()
            .filter(|e| e.key.ends_with(".cst"))
            .map(|e| e.key.clone())
            .collect();
        all_scripts.sort();
        assert!(all_scripts.len() >= 130, "{gid:?} 全量脚本解析数过低: {}", all_scripts.len());

        let mut vm_sub = CatSceneVm::new(gid.profile(), Arc::clone(&vfs), None, GlobalState::new(gid));
        vm_sub.global_state.prefs.skip_read_only = false;
        let mut sub_choices = 0usize;
        let mut hit_expected_select = false;

        for sname in &all_scripts {
            let Ok(res) = vfs.read_resolved(&format!("scene/{sname}")) else {
                continue;
            };
            let _ = CatScene::parse(
                sname,
                &res.bytes,
                res.encoding,
                vfs.uif_table(),
                None,
                ControlCodeCheckMode::Relaxed,
            )
            .unwrap();

            vm_sub.set_skip_mode(true);
            let mut d = vm_sub.start_script(sname).unwrap();
            let mut guard = 0usize;
            while guard < 4000 {
                guard += 1;
                match d.state.clone() {
                    Some(VmRunState::WaitingClick) => {
                        let (cur_s, _) = vm_sub.current_location();
                        if cur_s != *sname {
                            break;
                        }
                        d = vm_sub.advance_user_click().unwrap();
                    }
                    Some(VmRunState::WaitingChoice { fes_name, options, .. }) => {
                        sub_choices += 1;
                        if sname == expected_select_script {
                            assert!(options.len() >= 2);
                            assert!(fes_name.is_some(), "{sname} 必须保留关联 fes_name");
                            hit_expected_select = true;
                        }
                        break;
                    }
                    Some(VmRunState::WaitingMovie { .. }) => {
                        d = vm_sub.notify_movie_finished().unwrap();
                    }
                    Some(VmRunState::WaitingEyecatch(_)) => {
                        d = vm_sub.notify_eyecatch_finished().unwrap();
                    }
                    Some(VmRunState::WaitingTimer { .. }) | Some(VmRunState::WaitingFes { .. }) => {
                        d = vm_sub.tick(5000).unwrap();
                    }
                    Some(VmRunState::EndedToTitle)
                | Some(VmRunState::EndedRecollection)
                | Some(VmRunState::EndedToDaveSelect)
                | Some(VmRunState::Idle)
                | None => break,
                }
            }
            assert!(guard < 4000, "{gid:?} 脚本 {sname} 疑似死循环");
        }
        assert!(
            vm_sub.unknown_command_log.is_empty(),
            "{gid:?} 全量脚本冒烟存在未识别核心指令: {:?}",
            vm_sub.unknown_command_log
        );
        assert!(sub_choices >= 3, "{gid:?} 应命中多个 fselect 分支点，实际 {sub_choices}");
        assert!(hit_expected_select, "{gid:?} 未命中预期多分支脚本 {expected_select_script}");
    }
}

#[test]
fn test_trilogy_real_nvl_r_and_page_clear_semantics() {
    if !Path::new(G1_ROOT).is_dir() || !Path::new(G1_PATCH_V12).is_dir() {
        eprintln!("跳过实盘 NVL 回归：本地未挂载第一部原盘");
        return;
    }
    let g1_cfg = GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: G1_ROOT.into(),
        exe_path: Some(format!(r"{G1_PATCH_V12}\Grisaia_chs.exe").into()),
        v_code2_override: None,
        patch_bundle_dir: Some(G1_PATCH_V12.into()),
        outer_patch_dir: None,
        mount_audio_archives: false,
    };
    let (g1_vfs, _) = mount_game_vfs(&g1_cfg).unwrap();
    let g1_fix = Arc::new(TextFixOverlay::from_path(Path::new(G1_TEXT_FIX_JSON)).unwrap());
    let mut vm = CatSceneVm::new(
        GameId::Grisaia1.profile(),
        Arc::new(g1_vfs),
        Some(g1_fix),
        GlobalState::new(GameId::Grisaia1),
    );
    // 驱动真实 G1 ama07_03.cst 到第一个 novel on 段落（坂下追击篇）
    let mut d = vm.start_script("ama07_03").unwrap();
    let mut found_sakashita_nvl = false;
    for _ in 0..80 {
        if d.novel_mode && d.richtext.plain_text.contains("嗯……哈啊") {
            found_sakashita_nvl = true;
            break;
        }
        d = match d.state {
            Some(VmRunState::WaitingClick) => vm.advance_user_click().unwrap(),
            Some(VmRunState::WaitingTimer { .. }) | Some(VmRunState::WaitingFes { .. }) => {
                vm.tick(5000).unwrap()
            }
            Some(VmRunState::WaitingMovie { .. }) => vm.notify_movie_finished().unwrap(),
            _ => break,
        };
    }
    assert!(found_sakashita_nvl, "未抵达 G1 ama07_03.cst 实盘 NVL 起点");

    // 点击推进越过 [159] "\\r" 到达 [160] "追捕猎物..."：必须保留前句“嗯……哈啊”，绝不被 \r 误清空！
    let d_next = vm.advance_user_click().unwrap();
    assert!(d_next.novel_mode);
    assert!(
        d_next.richtext.plain_text.contains("嗯……哈啊")
            && d_next.richtext.plain_text.contains("追捕猎物"),
        "NVL 中的 \\r 为空行排版绝不能清空前文，实际: {:?}",
        d_next.richtext.plain_text
    );

    // 再推进两句到达 [165] 0x03 清页停顿点（共 4 段累积在同一页）
    let _ = vm.advance_user_click().unwrap();
    let d_page_end = vm.advance_user_click().unwrap();
    assert!(
        d_page_end.richtext.plain_text.contains("追捕猎物")
            && d_page_end.richtext.plain_text.contains("负伤野兽"),
        "0x03 清页停顿点必须展示完整当前页，实际: {:?}",
        d_page_end.richtext.plain_text
    );

    // 点击继续越过 0x03 清页点进入下一页：旧页“追捕猎物”必须被清空，且新页以“真蹩脚”开始！
    let mut d_new_page = vm.advance_user_click().unwrap();
    for _ in 0..5 {
        if matches!(d_new_page.state, Some(VmRunState::WaitingClick)) {
            break;
        }
        d_new_page = vm.tick(5000).unwrap();
    }
    assert!(
        !d_new_page.richtext.plain_text.contains("追捕猎物")
            && d_new_page.richtext.plain_text.contains("蹩脚"),
        "0x03 点击继续后必须正式清页开启下一页，实际: {:?}",
        d_new_page.richtext.plain_text
    );

    // 紧接着按 `< Prev` 回退，必须无损还原 0x03 清页前的完整四段！
    let back = vm.step_back().unwrap().expect("应能回退至清页前完整页");
    assert!(
        back.richtext.plain_text.contains("嗯……哈啊")
            && back.richtext.plain_text.contains("负伤野兽"),
        "从 NVL 新页回退必须恢复清页前完整页，实际: {:?}",
        back.richtext.plain_text
    );
}

#[test]
fn test_batch3b_recollections_sandbox_and_skip_played_movie() {
    // 1. 纯内存验证 skip_played_movie 开关：首次遇 movie 暂停等待，再次遇到且开启开关时自动跳过
    {
        let cst_bytes = build_synthetic_cst(&[
            (0x30, "movie opmovie 0 100"),
            (0x20, "影片结束后的对白"),
            (0x02, ""),
        ]);
        let tmp_mv = std::env::temp_dir().join(format!("cs2_mv_skip_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_mv);
        std::fs::create_dir_all(&tmp_mv).unwrap();
        std::fs::write(tmp_mv.join("mv_test.cst"), cst_bytes).unwrap();
        let mut vfs = Cs2Vfs::new();
        vfs.mount_dir("mem", &tmp_mv, EncodingPolicy::Utf8, Some("scene"));
        let vfs = Arc::new(vfs);

        let mut gs = GlobalState::new(GameId::Grisaia1);
        gs.prefs.skip_played_movie = true;
        let mut vm = CatSceneVm::new(GameId::Grisaia1.profile(), Arc::clone(&vfs), None, gs);

        // 首次未看过：必须进入 WaitingMovie，且记入 unlocked_movies
        let d1 = vm.start_script("mv_test").unwrap();
        assert!(
            matches!(d1.state, Some(VmRunState::WaitingMovie { ref name, .. }) if name == "opmovie"),
            "首次遇到未看影片应进入 WaitingMovie，实际={:?}",
            d1.state
        );
        assert!(vm.global_state.unlocked_movies.contains("opmovie"));

        // 二次已看过且 skip_played_movie=true：必须直接跳过影片停在后续对白！
        let d2 = vm.start_script("mv_test").unwrap();
        assert!(
            matches!(d2.state, Some(VmRunState::WaitingClick)),
            "已看过影片在 skip_played_movie=true 时应自动跳过，实际={:?}",
            d2.state
        );
        assert!(d2.richtext.plain_text.contains("影片结束后的对白"));
        let _ = std::fs::remove_dir_all(&tmp_mv);
    }

    if !Path::new(G1_ROOT).is_dir() || !Path::new(G1_PATCH_V12).is_dir() {
        eprintln!("跳过实盘 Batch 3B 审计测试：本地未挂载第一部原盘");
        return;
    }
    let profile = GameId::Grisaia1.profile();
    let g1_cfg = GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: G1_ROOT.into(),
        exe_path: Some(format!(r"{G1_PATCH_V12}\Grisaia_chs.exe").into()),
        v_code2_override: None,
        patch_bundle_dir: Some(G1_PATCH_V12.into()),
        outer_patch_dir: None,
        mount_audio_archives: true,
    };
    let (g1_vfs, _) = mount_game_vfs(&g1_cfg).unwrap();
    let vfs = Arc::new(g1_vfs);

    // 2. 审计全部 7×全事件 System Voice + 8 路角色试听音 + 41 首 BGM 100% 存在且为合法 OggS
    let mut missing_audio = Vec::new();
    for ch in profile.sysvoice_chars {
        for ev in profile.sysvoice_events {
            let asset = profile.resolve_sysvoice_asset(ch.char_id, ev.event_id).unwrap();
            let path = format!("se/{asset}.ogg");
            match vfs.read_bytes(&path) {
                Ok(b) if b.starts_with(b"OggS") => {}
                _ => missing_audio.push(format!("sysvoice char={} ev={} -> {}", ch.char_id, ev.event_id, path)),
            }
        }
    }
    for cv in profile.char_volumes {
        let path = format!("se/{}.ogg", cv.sample_voice);
        match vfs.read_bytes(&path) {
            Ok(b) if b.starts_with(b"OggS") => {}
            _ => missing_audio.push(format!("char_vol char={} -> {}", cv.char_id, path)),
        }
    }
    for tr in profile.bgm_tracks {
        let path = format!("bgm/{}.ogg", tr.asset_name);
        match vfs.read_bytes(&path) {
            Ok(b) if b.starts_with(b"OggS") => {}
            _ => missing_audio.push(format!("bgm {} -> {}", tr.track_no, path)),
        }
    }
    assert!(missing_audio.is_empty(), "缺失音频资产: {missing_audio:?}");

    // 3. 实盘 16 段场景回想全句跑完验证：全部自然落入 EndedRecollection 且 GlobalState 零污染！
    let g1_fix = Arc::new(TextFixOverlay::from_path(Path::new(G1_TEXT_FIX_JSON)).unwrap());
    let mut rec_failures = Vec::new();
    for rc in profile.recollections {
        let mut vm = CatSceneVm::new(
            profile,
            Arc::clone(&vfs),
            Some(Arc::clone(&g1_fix)),
            GlobalState::new(GameId::Grisaia1),
        );
        let gs0 = vm.global_state.clone();
        vm.set_skip_mode(true);
        let mut d = match vm.start_recollection(rc.script_name, rc.kaisou_id) {
            Ok(v) => v,
            Err(e) => {
                rec_failures.push(format!("{} start err: {e}", rc.script_name));
                continue;
            }
        };
        let mut steps = 0usize;
        let mut ended_ok = false;
        let mut end_state_desc = String::new();
        while steps < 5000 {
            steps += 1;
            match d.state.clone() {
                Some(VmRunState::EndedRecollection) => {
                    ended_ok = true;
                    end_state_desc = "EndedRecollection".into();
                    break;
                }
                Some(VmRunState::WaitingClick) => {
                    d = vm.advance_user_click().unwrap();
                }
                Some(VmRunState::WaitingTimer { .. }) | Some(VmRunState::WaitingFes { .. }) => {
                    d = vm.tick(5000).unwrap();
                }
                Some(VmRunState::WaitingMovie { .. }) => {
                    d = vm.notify_movie_finished().unwrap();
                }
                Some(VmRunState::WaitingEyecatch(_)) => {
                    d = vm.notify_eyecatch_finished().unwrap();
                }
                Some(VmRunState::WaitingChoice { choice_seq, .. }) => {
                    d = vm.submit_choice(choice_seq, 0).unwrap();
                }
                other => {
                    end_state_desc = format!("Unexpected state: {other:?}");
                    break;
                }
            }
        }
        vm.exit_recollection();
        if !ended_ok || vm.global_state != gs0 {
            rec_failures.push(format!(
                "{} ended_ok={} end={} gs_mutated={}",
                rc.script_name,
                ended_ok,
                end_state_desc,
                vm.global_state != gs0
            ));
        }
    }
    assert!(rec_failures.is_empty(), "16 段回想验证失败: {rec_failures:?}");
}

#[test]
fn test_eyecatch_variants_skip_and_prev_no_stall() {
    let cst_bytes = build_synthetic_cst(&[
        (0x20, "转场前的第一句对白"),
        (0x02, ""),
        (0x30, "frameoff fade 0"),
        (0x30, "auto on 0 0"),
        (0x30, "mesdraw 0"),
        (0x20, "２０１１年５月２４日１５点３０分・三島崎署・審訊室"),
        (0x02, ""),
        (0x30, "str 50 BG13"),
        (0x30, "#150=30"),
        (0x30, "#151=15"),
        (0x30, "#152=24"),
        (0x30, "#153=05"),
        (0x30, "#154=11"),
        (0x30, "#155=16"),
        (0x30, "fesjs eyecatch02"),
        (0x30, "auto off"),
        (0x30, "mesdraw 1"),
        (0x20, "审讯室第一句正文"),
        (0x02, ""),
        (0x30, "fesjs eyecatch"),
        (0x20, "有声过场后的正文"),
        (0x02, ""),
        (0x30, "fesjs eyecatch_no_se"),
        (0x20, "无声过场后的正文"),
        (0x02, ""),
    ]);
    let tmp = std::env::temp_dir().join(format!("cs2_ec_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("ec_test.cst"), cst_bytes).unwrap();
    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("mem", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let vfs = Arc::new(vfs);

    // 1. 正常模式：mesdraw 0 隐藏句不黑屏卡顿、直接进入 WaitingEyecatch(eyecatch02)，不压入 Prev 快照
    let mut vm = CatSceneVm::new(
        GameId::Grisaia1.profile(),
        Arc::clone(&vfs),
        None,
        GlobalState::new(GameId::Grisaia1),
    );
    let d0 = vm.start_script("ec_test").unwrap();
    assert!(d0.richtext.plain_text.contains("转场前的第一句对白"));
    let rb_before_ec = vm.rollback_len();

    let d1 = vm.advance_user_click().unwrap();
    assert!(
        matches!(d1.state, Some(VmRunState::WaitingEyecatch(_))),
        "mesdraw 0 后应直达 WaitingEyecatch，实际={:?}",
        d1.state
    );
    assert_eq!(vm.rollback_len(), rb_before_ec, "Eyecatch 严禁压入 Prev 快照");
    assert!(!vm.is_auto_mode(), "auto on 0 0 不应点亮玩家 Auto 状态");
    let ec = d1.eyecatch.expect("应携带强类型 EyecatchDelta");
    assert_eq!(ec.kind, "eyecatch02");
    assert_eq!(ec.bg_name, "BG13");
    assert_eq!((ec.year, ec.month, ec.day, ec.hour, ec.minute, ec.place_id), (11, 5, 24, 15, 30, 16));
    assert!(ec.se_name.is_none());

    // tick(16) 不应自动跳过正常播出的 Eyecatch
    let d_still = vm.tick(16).unwrap();
    assert!(matches!(d_still.state, Some(VmRunState::WaitingEyecatch(_))));

    // 履历应已静默收录时间戳分隔条
    let logs = vm.get_backlog_page(0, 10);
    assert!(logs.iter().any(|l| l.plain_text.contains("審訊室")));

    // Eyecatch 完成后进入审讯室正文
    let d2 = vm.notify_eyecatch_finished().unwrap();
    assert!(d2.richtext.plain_text.contains("审讯室第一句正文"));
    assert!(d2.frame_visible);

    // Prev 回退必须直达“转场前的第一句对白”，绝不卡在 Eyecatch 或黑屏隐藏句！
    let d_back = vm.step_back().unwrap().expect("应能回退至转场前对白");
    assert!(
        d_back.richtext.plain_text.contains("转场前的第一句对白"),
        "Prev 回退不应卡在 Eyecatch，实际={:?}",
        d_back.richtext.plain_text
    );

    // 继续推进检验 eyecatch (带 se906) 与 eyecatch_no_se (无 SE)
    let _ = vm.advance_user_click().unwrap(); // eyecatch02
    let _ = vm.notify_eyecatch_finished().unwrap(); // 审讯室正文
    let d_ec1 = vm.advance_user_click().unwrap();
    let ec1 = d_ec1.eyecatch.expect("应发射 eyecatch");
    assert_eq!(ec1.kind, "eyecatch");
    assert_eq!(ec1.se_name.as_deref(), Some("se906"));
    let _ = vm.notify_eyecatch_finished().unwrap();
    let d_ec2 = vm.advance_user_click().unwrap();
    let ec2 = d_ec2.eyecatch.expect("应发射 eyecatch_no_se");
    assert_eq!(ec2.kind, "eyecatch_no_se");
    assert!(ec2.se_name.is_none());

    // 2. Skip 模式：0 耗时直过且不发射 Eyecatch / 不播 SE
    let mut vm_skip = CatSceneVm::new(
        GameId::Grisaia1.profile(),
        Arc::clone(&vfs),
        None,
        GlobalState::new(GameId::Grisaia1),
    );
    let _ = vm_skip.start_script("ec_test").unwrap();
    vm_skip.set_skip_mode(true);
    let ds = vm_skip.advance_user_click().unwrap();
    assert!(matches!(ds.state, Some(VmRunState::WaitingClick)));
    assert!(ds.eyecatch.is_none(), "Skip 模式严禁发射 Eyecatch");
    assert!(ds.richtext.plain_text.contains("审讯室第一句正文"));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_pl_parent_affine_and_continuous_anims_save_load() {
    let cst_bytes = build_synthetic_cst(&[
        (0x30, "pl 1 blend 0"),
        (0x30, "pl 2 blend 0"),
        (0x30, "eg 1 parts_gaitou 512 288 0 1"),
        (0x30, "eg 2 parts_gaitou 512 288 0 2"),
        (0x30, "pl 1 rot 0 0 90"),
        (0x30, "pl 2 rot 0 0 90"),
        (0x30, "wait"),
        (0x30, "pl 1 move 0 0-512 576+144"),
        (0x30, "pl 2 move 0 0-2560 576+720"),
        (0x30, "wait"),
        (0x30, "bg 1 bg15 0 0-288 0 0"),
        (0x30, "bg 1 mcarc 900 0 360 0 32 0"),
        (0x30, "pl 1 blend 255"),
        (0x30, "pl 2 blend 255"),
        (0x30, "pl 1 mcmove 200 1024+2560 288-720"),
        (0x30, "pl 2 mcmove 200 1024+512 288-144"),
        (0x30, "pl 1 mcscalecos 200 200 200 0% 0% 0% 100% 100% 100%"),
        (0x30, "pl 2 mcscalecos 200 200 200 100% 100% 100% 0% 0% 0%"),
        (0x30, "wait"),
        (0x20, "车窗外路灯飞逝中"),
        (0x02, ""),
        (0x30, "pl 1 stop"),
        (0x30, "pl 2 stop"),
        (0x30, "bg 1 stop"),
        (0x30, "wait"),
        (0x20, "动画已停止"),
        (0x02, ""),
    ]);
    let tmp = std::env::temp_dir().join(format!("cs2_pl_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("pl_test.cst"), cst_bytes).unwrap();
    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("mem", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let vfs = Arc::new(vfs);

    let mut vm = CatSceneVm::new(
        GameId::Grisaia1.profile(),
        Arc::clone(&vfs),
        None,
        GlobalState::new(GameId::Grisaia1),
    );
    let d = vm.start_script("pl_test").unwrap();
    assert!(d.richtext.plain_text.contains("车窗外路灯飞逝中"));
    assert!(vm.has_active_stage_anims(), "路灯 mcmove/mcscalecos 应处于活跃状态");

    // t=0: eg_1 继承 pl_1 的 (-512, 720), rot=90, scale=0%
    let eg1_raw = vm.stage().committed.get(&LayerKey::new(LayerGroup::Eg, 1)).unwrap();
    assert_eq!(eg1_raw.parent_plane, Some(1));
    let eg1_t0 = vm.stage().compute_effective_slot(LayerKey::new(LayerGroup::Eg, 1), eg1_raw);
    assert_eq!((eg1_t0.x, eg1_t0.y), (-512, 720));
    assert!((eg1_t0.rot_deg - 90.0).abs() < 0.01);
    assert!(eg1_t0.scale_x < 0.01);

    // 推进 1/4 周期（50 帧 ≈ 833ms）：eg_1 正好穿过屏幕中心附近 (512, 432)，scale≈0.5！
    let tick1 = vm.tick_stage_continuous(833);
    assert!(tick1.changed && tick1.continuous_tick);
    let (_, eg1_q1) = tick1
        .upserted
        .iter()
        .find(|(k, _)| *k == LayerKey::new(LayerGroup::Eg, 1))
        .expect("tick 应更新绑定在 pl_1 的 eg_1");
    assert!((eg1_q1.x - 512).abs() <= 4, "t=0.25T 时 eg_1.x 应在 512 附近，实际={}", eg1_q1.x);
    assert!((eg1_q1.y - 432).abs() <= 4, "t=0.25T 时 eg_1.y 应在 432 附近，实际={}", eg1_q1.y);
    assert!((eg1_q1.scale_x - 0.5).abs() <= 0.02, "t=0.25T 时 scale_x 应在 0.5 附近，实际={}", eg1_q1.scale_x);
    assert!((eg1_q1.rot_deg - 90.0).abs() < 0.01);

    // 存档 -> 新 VM 读档：验证 parent_plane 与 continuous_anims 完整持久化，读档后继续运动！
    let save_data = vm.export_save_data("01_00");
    let json = serde_json::to_string(&save_data).unwrap();
    let restored: cs2_core::save::SaveSlotData = serde_json::from_str(&json).unwrap();
    let mut vm2 = CatSceneVm::new(
        GameId::Grisaia1.profile(),
        Arc::clone(&vfs),
        None,
        GlobalState::new(GameId::Grisaia1),
    );
    let d_load = vm2.load_save_data(restored).unwrap();
    let (_, eg1_load_first_frame) = d_load
        .stage_delta
        .upserted
        .iter()
        .find(|(k, _)| *k == LayerKey::new(LayerGroup::Eg, 1))
        .expect("读档首帧 stage_delta 应包含经父子仿射求值后的 eg_1");
    assert!(
        (eg1_load_first_frame.rot_deg - 90.0).abs() < 0.01
            && (eg1_load_first_frame.x - eg1_q1.x).abs() <= 4,
        "读档首帧 eg_1 必须直接呈现仿射后世界坐标与 rot=90（严禁闪现原始未旋转局部坐标），实际=({},{}) rot={}",
        eg1_load_first_frame.x,
        eg1_load_first_frame.y,
        eg1_load_first_frame.rot_deg
    );
    assert!(vm2.has_active_stage_anims(), "读档后路灯持续动效必须恢复活跃");
    let tick_after_load = vm2.tick_stage_continuous(400);
    let (_, eg1_after) = tick_after_load
        .upserted
        .iter()
        .find(|(k, _)| *k == LayerKey::new(LayerGroup::Eg, 1))
        .expect("读档后 tick 应继续推动 eg_1");
    assert!(
        eg1_after.x > eg1_q1.x + 200,
        "读档后路灯应继续向右高速飞逝 ({} -> {})",
        eg1_q1.x,
        eg1_after.x
    );

    // 推进至 `pl 1 stop` / `pl 2 stop` / `bg 1 stop`：所有持续动效必须彻底清除
    let d_stop = vm2.advance_user_click().unwrap();
    assert!(d_stop.richtext.plain_text.contains("动画已停止"));
    assert!(!vm2.has_active_stage_anims(), "stop 后所有持续动效必须归零");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_hud_layout_metrics_and_fw_y_bias() {
    assert_eq!(GameId::Grisaia1.profile().fw_y_bias, -160);
    assert_eq!(GameId::Grisaia2.profile().fw_y_bias, -160);
    assert_eq!(GameId::Grisaia3.profile().fw_y_bias, -160);

    if !Path::new(G1_ROOT).is_dir() || !Path::new(G1_PATCH_V12).is_dir() {
        return;
    }
    let g1_cfg = GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: G1_ROOT.into(),
        exe_path: Some(format!(r"{G1_PATCH_V12}\Grisaia_chs.exe").into()),
        v_code2_override: None,
        patch_bundle_dir: Some(G1_PATCH_V12.into()),
        outer_patch_dir: None,
        mount_audio_archives: false,
    };
    let (g1_vfs, _) = mount_game_vfs(&g1_cfg).unwrap();
    let entries = cs2_core::stage::decode_hg3_entries_metadata(
        &g1_vfs,
        "sys_mwnd",
        &[0, 3, 10, 11, 13, 600],
    )
    .unwrap();
    assert_eq!((entries[&0].canvas_w, entries[&0].canvas_h), (1024, 254));
    assert_eq!((entries[&600].offset_x, entries[&600].offset_y), (96, 1));
    assert_eq!(
        (entries[&3].offset_x, entries[&3].offset_y, entries[&3].width, entries[&3].height),
        (0, 3, 231, 251)
    );
    assert_eq!(
        (entries[&10].offset_x, entries[&10].offset_y, entries[&10].width, entries[&10].height),
        (246, 142, 648, 102)
    );
    assert_eq!((entries[&11].offset_x, entries[&11].offset_y), (238, 116));
    assert_eq!((entries[&13].offset_x, entries[&13].offset_y), (877, 208));
}

#[test]
fn test_eyecatch_post_empty_line_and_stage_clear_and_pl_motion_fanout() {
    // 复刻全第一部 211 处 ama01 风格：旧背景未清 -> auto on 0 0 -> mesdraw 0 -> 日期 -> fesjs eyecatch02 ->
    // mesdraw 1 -> 空对白 0x20 "" + 0x02 -> auto off -> 新场景，以及 pl 静态读档 + pl shake/move 扇出 + 5 参 mcshake
    let cst_bytes = build_synthetic_cst(&[
        (0x30, "bg 0 old_room 0 0 0"),
        (0x30, "rdraw 0"),
        (0x20, "转场前旧场景"),
        (0x02, ""),
        (0x30, "frameoff fade 0"),
        (0x30, "auto on 0 0"),
        (0x30, "mesdraw 0"),
        (0x20, "2011年7月15日 16点30分"),
        (0x02, ""),
        (0x30, "str 50 BG15"),
        (0x30, "#155=32"),
        (0x30, "fesjs eyecatch02"),
        (0x30, "frameoff fade 0"),
        (0x30, "wait"),
        (0x30, "mesdraw 1"),
        (0x20, ""),
        (0x02, ""),
        (0x30, "auto off"),
        (0x30, "bg 0 BG02 0 0 0 1"),
        (0x30, "pl 1 scale 200% 200%"),
        (0x30, "pl 1 shake 10 4 0 30 0"),
        (0x30, "eg 5 spark 0 0 0"),
        (0x30, "eg 5 mcshake 60 10 20 15 0"),
        (0x30, "wait"),
        (0x20, "新场景第一句"),
        (0x02, ""),
        (0x30, "pl 1"),
        (0x30, "wait"),
        (0x20, "解除父平面"),
        (0x02, ""),
    ]);

    let tmp = std::env::temp_dir().join(format!("cs2_review_fix_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("rev_test.cst"), cst_bytes).unwrap();
    let mut vfs = Cs2Vfs::new();
    vfs.mount_dir("mem", &tmp, EncodingPolicy::Utf8, Some("scene"));
    let vfs = Arc::new(vfs);

    let mut vm = CatSceneVm::new(
        GameId::Grisaia1.profile(),
        Arc::clone(&vfs),
        None,
        GlobalState::new(GameId::Grisaia1),
    );
    let d0 = vm.start_script("rev_test").unwrap();
    assert!(d0.richtext.plain_text.contains("转场前旧场景"));

    // 推进到 fesjs eyecatch02（place_id=32 不截断）
    let d1 = vm.advance_user_click().unwrap();
    assert!(matches!(vm.run_state(), VmRunState::WaitingEyecatch(_)));
    assert_eq!(d1.eyecatch.as_ref().unwrap().place_id, 32);

    // 结束 eyecatch02：
    // 1. 不得卡在 mesdraw 1 后的空对白黑屏，必须直接推进到 "新场景第一句"！
    // 2. 旧场景 old_room 已被自动清理；
    // 3. pl 1 shake 10 4 0 30 0 必须扇出透传给绑定子槽位 bg_0，且按 5 参解析 amp_x=0, amp_y=30, cycles=4；
    // 4. eg_5 mcshake 60 10 20 15 0 必须按 5 参解析 amp_x=20, amp_y=15。
    let d2 = vm.notify_eyecatch_finished().unwrap();
    assert_eq!(
        d2.richtext.plain_text.trim(),
        "新场景第一句",
        "eyecatch02 后 mesdraw 1 + 空对白 + auto off 不得卡黑屏等待点击"
    );
    let bg_shake = d2
        .stage_delta
        .motions
        .iter()
        .find(|m| m.slot_key == LayerKey::new(LayerGroup::Bg, 0))
        .expect("pl 1 shake 必须扇出透传给子槽位 bg_0");
    match bg_shake.kind {
        cs2_core::stage::SlotMotionKind::Shake { amp_x, amp_y, cycles } => {
            assert_eq!((amp_x, amp_y, cycles), (0, 30, 4));
        }
        ref other => panic!("期望 Shake 补间，实际={other:?}"),
    }
    let eg5_raw = vm.stage().committed.get(&LayerKey::new(LayerGroup::Eg, 5)).unwrap();
    match eg5_raw.continuous_anims.first() {
        Some(cs2_core::stage::ContinuousAnim::Shake { amp_x, amp_y, .. }) => {
            assert!((*amp_x - 20.0).abs() < 0.01 && (*amp_y - 15.0).abs() < 0.01);
        }
        other => panic!("期望 5 参 mcshake (20, 15)，实际={other:?}"),
    }

    // 静止 pl 1 绑定 bg_0 存读档：首帧必须保持缩放 2.0 与仿射后 (-512, -288)
    let save_data = vm.export_save_data("01_01");
    let mut vm2 = CatSceneVm::new(
        GameId::Grisaia1.profile(),
        Arc::clone(&vfs),
        None,
        GlobalState::new(GameId::Grisaia1),
    );
    let d_load = vm2.load_save_data(save_data).unwrap();
    let (_, bg_loaded) = d_load
        .stage_delta
        .upserted
        .iter()
        .find(|(k, _)| *k == LayerKey::new(LayerGroup::Bg, 0))
        .expect("读档应包含 bg_0");
    assert_eq!((bg_loaded.x, bg_loaded.y), (-512, -288));
    assert!((bg_loaded.scale_x - 2.0).abs() < 0.01);
    assert_eq!(bg_loaded.parent_plane, Some(1));

    // 清空 `pl 1` 后，子槽位 `bg_0` 的 `parent_plane` 必须自动解除绑定
    let d3 = vm2.advance_user_click().unwrap();
    assert!(d3.richtext.plain_text.contains("解除父平面"));
    let bg_after = vm2.stage().committed.get(&LayerKey::new(LayerGroup::Bg, 0)).unwrap();
    assert_eq!(bg_after.parent_plane, None);

    let _ = std::fs::remove_dir_all(&tmp);
}
