//! `cs2_core` 秒级日常单元测试套件。
//!
//! 全部测试用例均基于内存构造数据或确定性合成向量运行，不依赖大体积外部原盘文件，
//! 确保 `cargo test -p cs2_core` 始终在秒级内 100% 全绿通过。

use std::io::Write;
use std::sync::Arc;

use cs2_core::anm::{
    AnmFile, AnmLine, AnmParam, AnmProgram, DeterministicRng, DEFAULT_MAX_OPS_PER_TICK,
};
use cs2_core::config::{
    parse_cglist_dat, parse_fes, parse_nametable_csv, parse_startup_xml, parse_vram_xml,
};
use cs2_core::crypto::{
    cs2_hash, decrypt_kif_filename, encrypt_kif_filename, Blowfish, Mt19937_1999,
};
use cs2_core::cst::{inflate_lenient_zlib, tokenize_cs2_command, CatScene, CstEntryKind};
use cs2_core::encoding::{decode_with_policy, EncodingPolicy, UifTable};
use cs2_core::hg3::{Hg3DecodeOptions, Hg3Image, OVERSIZED_TARGET_WIDTH};
use cs2_core::kif::{normalize_vfs_path, KifArchive};
use cs2_core::text_fix::{
    crc16_ccitt, extract_cs2_control_codes, verify_cs2_control_codes, ControlCodeCheckMode,
    TextFixEntry, TextFixFile, TextFixOverlay,
};
use cs2_core::vfs::Cs2Vfs;
use cs2_core::Cs2Error;
use flate2::write::ZlibEncoder;
use flate2::Compression;

/// 构造明文或加密 KIF 内存封包的测试辅助函数。
fn build_synthetic_kif(entries: &[(&str, &[u8])], vcode2: Option<&str>) -> Vec<u8> {
    let encrypted = vcode2.is_some();
    let total_entries = entries.len() + if encrypted { 1 } else { 0 };
    let data_start = 8 + total_entries * 72;
    let mut out = Vec::new();
    out.extend_from_slice(b"KIF\0");
    out.extend_from_slice(&(total_entries as u32).to_le_bytes());

    let seed: u32 = 0x1234_5678;
    let bf = if encrypted {
        let fkey = Mt19937_1999::first_u32(seed);
        Some(Blowfish::new(&fkey.to_le_bytes()).unwrap())
    } else {
        None
    };
    let vhash = vcode2.map(|v| cs2_hash(v.as_bytes())).unwrap_or(0);

    // 预留目录表
    out.resize(data_start, 0);

    if encrypted {
        let mut name_buf = [0u8; 64];
        name_buf[..11].copy_from_slice(b"__key__.dat");
        out[8..72].copy_from_slice(&name_buf);
        out[72..76].copy_from_slice(&0u32.to_le_bytes());
        out[76..80].copy_from_slice(&seed.to_le_bytes());
    }

    for (idx, &(name, payload)) in entries.iter().enumerate() {
        let toc_i = idx + if encrypted { 1 } else { 0 };
        let foff = out.len() as u32;
        let flen = payload.len() as u32;
        let mut body = payload.to_vec();
        if let Some(ref cipher) = bf {
            cipher.encrypt_le_in_place(&mut body);
        }
        out.extend_from_slice(&body);

        let toc_off = 8 + toc_i * 72;
        let mut name_buf = [0u8; 64];
        let stored_name = if encrypted {
            encrypt_kif_filename(name.as_bytes(), vhash, toc_i as u32)
        } else {
            name.as_bytes().to_vec()
        };
        name_buf[..stored_name.len()].copy_from_slice(&stored_name);
        out[toc_off..toc_off + 64].copy_from_slice(&name_buf);

        if let Some(ref cipher) = bf {
            let (enc_off, enc_len) = cipher.encrypt_block(foff, flen);
            let stored_off = enc_off.wrapping_sub(toc_i as u32);
            out[toc_off + 64..toc_off + 68].copy_from_slice(&stored_off.to_le_bytes());
            out[toc_off + 68..toc_off + 72].copy_from_slice(&enc_len.to_le_bytes());
        } else {
            out[toc_off + 64..toc_off + 68].copy_from_slice(&foff.to_le_bytes());
            out[toc_off + 68..toc_off + 72].copy_from_slice(&flen.to_le_bytes());
        }
    }

    out
}

/// 构造标准 CatScene (`.cst`) 字节流（可选截断末尾 N 字节以模拟第三部截断尾）。
fn build_synthetic_cst(entries: &[(u8, u8, &[u8])], truncate_tail_bytes: usize) -> Vec<u8> {
    let mut str_table = Vec::new();
    let mut entry_offsets = Vec::new();
    for &(hi, lo, payload) in entries {
        entry_offsets.push(str_table.len() as u32);
        str_table.push(hi);
        str_table.push(lo);
        str_table.extend_from_slice(payload);
        str_table.push(0);
    }

    let input_count: u32 = 1;
    let entry_table_off: u32 = input_count * 8;
    let string_table_off: u32 = entry_table_off + (entry_offsets.len() as u32) * 4;
    let data_size: u32 = 16 + string_table_off + (str_table.len() as u32);

    let mut body = Vec::new();
    body.extend_from_slice(&data_size.to_le_bytes());
    body.extend_from_slice(&input_count.to_le_bytes());
    body.extend_from_slice(&entry_table_off.to_le_bytes());
    body.extend_from_slice(&string_table_off.to_le_bytes());
    // 1 input block
    body.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    // entry offset table
    for off in entry_offsets {
        body.extend_from_slice(&off.to_le_bytes());
    }
    // string table
    body.extend_from_slice(&str_table);

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&body).unwrap();
    let mut comp = enc.finish().unwrap();
    if truncate_tail_bytes > 0 && comp.len() > truncate_tail_bytes {
        comp.truncate(comp.len() - truncate_tail_bytes);
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"CatScene");
    out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&comp);
    out
}

/// 构造最小合法 HG-3 文件（全零 RLE 游程 -> 全透明或纯色图，完整走通双层链表与降采样管线）。
fn build_synthetic_hg3(
    entries_spec: &[(u32, u32, u32, i32, i32, i32, i32, bool)],
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"HG-3");
    out.extend_from_slice(&12u32.to_le_bytes());
    out.extend_from_slice(&0x0300u32.to_le_bytes());

    for (idx, &(eid, w, h, ox, oy, bx, by, include_ats)) in entries_spec.iter().enumerate() {
        let mut entry_body = Vec::new();

        // Tag 1: stdinfo (40 bytes)
        let mut stdinfo = Vec::new();
        for v in [w as i32, h as i32, 32, ox, oy, w as i32, h as i32, 1, bx, by] {
            stdinfo.extend_from_slice(&v.to_le_bytes());
        }

        // Tag 2: img0000（零拷贝全零游程，cmd 比特流: copy_flag=0, out_len=w*h*4, run=w*h*4）
        let total_bytes = (w as usize) * (h as usize) * 4;
        let cmd_raw = encode_zero_rle_cmd(total_bytes);
        let data_zlib = zlib_compress(&[]);
        let cmd_zlib = zlib_compress(&cmd_raw);
        let mut img_body = Vec::new();
        img_body.extend_from_slice(&0u32.to_le_bytes());
        img_body.extend_from_slice(&h.to_le_bytes());
        img_body.extend_from_slice(&(data_zlib.len() as u32).to_le_bytes());
        img_body.extend_from_slice(&0u32.to_le_bytes());
        img_body.extend_from_slice(&(cmd_zlib.len() as u32).to_le_bytes());
        img_body.extend_from_slice(&(cmd_raw.len() as u32).to_le_bytes());
        img_body.extend_from_slice(&data_zlib);
        img_body.extend_from_slice(&cmd_zlib);

        let mut raw_tags: Vec<(&[u8; 8], Vec<u8>)> = vec![
            (b"stdinfo\0", stdinfo),
            (b"img0000\0", img_body),
        ];
        if include_ats {
            raw_tags.push((b"ats0001\0", vec![1, 2, 3, 4, 5, 6, 7, 8]));
        }
        raw_tags.push((b"cptype\0\0", 0u32.to_le_bytes().to_vec()));

        for (ti, (sig, body)) in raw_tags.iter().enumerate() {
            let is_last_tag = ti + 1 == raw_tags.len();
            let t_next = if is_last_tag {
                0u32
            } else {
                (16 + body.len()) as u32
            };
            entry_body.extend_from_slice(*sig);
            entry_body.extend_from_slice(&t_next.to_le_bytes());
            entry_body.extend_from_slice(&(body.len() as u32).to_le_bytes());
            entry_body.extend_from_slice(body);
        }

        let is_last_entry = idx + 1 == entries_spec.len();
        let off_next = if is_last_entry {
            0u32
        } else {
            (8 + entry_body.len()) as u32
        };
        out.extend_from_slice(&off_next.to_le_bytes());
        out.extend_from_slice(&eid.to_le_bytes());
        out.extend_from_slice(&entry_body);
    }

    out
}

fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

/// 编码仅包含单个全零游程的 LSB 优先 Elias-Gamma 比特流。
fn encode_zero_rle_cmd(out_len: usize) -> Vec<u8> {
    let mut bits = Vec::new();
    // copy_flag = 0 (全零游程)
    bits.push(0u8);
    // 写入 out_len 与单次 run=out_len 的 Elias-Gamma 编码
    for val in [out_len, out_len] {
        let zeros = (usize::BITS - 1 - val.leading_zeros()) as usize;
        for _ in 0..zeros {
            bits.push(0);
        }
        bits.push(1);
        for i in (0..zeros).rev() {
            bits.push(((val >> i) & 1) as u8);
        }
    }
    let mut bytes = vec![0u8; (bits.len() + 7) / 8];
    for (idx, b) in bits.into_iter().enumerate() {
        if b != 0 {
            bytes[idx >> 3] |= 1 << (idx & 7);
        }
    }
    bytes
}

#[test]
fn test_crypto_hash_mt19937_and_blowfish() {
    assert_eq!(cs2_hash(b"FW-QFPK7UBJ"), 0x9BCD_2948);
    assert_eq!(cs2_hash(b"FW-4NPY6FSY"), 0x69DF_D7A6);
    assert_eq!(cs2_hash(b"FW-6JD55162"), cs2_hash(b"FW-6JD55162"));

    for seed in [0u32, 1, 42, 0x9BCD_2948, 0xFFFF_FFFF] {
        let mut full = Mt19937_1999::new(seed);
        assert_eq!(Mt19937_1999::first_u32(seed), full.gen_u32());
    }

    let bf = Blowfish::new(b"abcdefghijklmnopqrstuvwxyz").unwrap();
    assert_eq!(
        bf.encrypt_block(0x424C_4F57, 0x4649_5348),
        (0x324E_D0FE, 0xF413_A203)
    );
    assert_eq!(
        bf.decrypt_block(0x324E_D0FE, 0xF413_A203),
        (0x424C_4F57, 0x4649_5348)
    );

    // 验证非 8 字节对齐载荷加解密往返
    let orig = b"CatScene_test_payload_12345".to_vec();
    let mut buf = orig.clone();
    bf.encrypt_le_in_place(&mut buf);
    assert_ne!(buf, orig);
    bf.decrypt_le_in_place(&mut buf);
    assert_eq!(buf, orig);

    // 文件名旋转往返
    let vhash = cs2_hash(b"FW-6JD55162");
    let enc = encrypt_kif_filename(b"Ama01_Test.CST", vhash, 7);
    assert_eq!(decrypt_kif_filename(&enc, vhash, 7), "Ama01_Test.CST");
}

#[test]
fn test_kif_encrypted_and_plaintext_with_case_normalization() {
    let payload1 = b"Hello Plaintext KIF Payload!";
    let payload2 = b"Encrypted KIF Payload With Tail 123";

    let plain_bytes = build_synthetic_kif(&[("Scene\\Ama01.CST", payload1)], None);
    let plain_arc = KifArchive::from_bytes("plain.int", plain_bytes, None).unwrap();
    assert!(!plain_arc.is_encrypted());
    assert_eq!(plain_arc.read("SCENE/AMA01.cst").unwrap(), payload1);
    assert_eq!(
        plain_arc.read_zero_copy("./scene\\ama01.CST").unwrap(),
        payload1
    );

    let vcode = "FW-6JD55162";
    let vhash = cs2_hash(vcode.as_bytes());
    let enc_bytes = build_synthetic_kif(&[("BGM01.OGG", payload2)], Some(vcode));
    let enc_arc = KifArchive::from_bytes("enc.int", enc_bytes, Some(vhash)).unwrap();
    assert!(enc_arc.is_encrypted());
    assert_eq!(enc_arc.read("bgm01.ogg").unwrap(), payload2);
    assert!(enc_arc.read_zero_copy("bgm01.ogg").is_none());

    assert_eq!(normalize_vfs_path("./Scene\\Sub\\Test.CST"), "scene/sub/test.cst");
    assert_eq!(normalize_vfs_path("/IMAGE/BG01.HG3"), "image/bg01.hg3");

    // 验证 Shift-JIS 日文 KIF 文件名（如 G1 pcm_a/d/e.int 内含 ★由美子 / 蒔菜分岐用）加解密与 CP932 还原
    let sjis_name = "YUM_com52_★由美子001_20100912_024a.ogg";
    let (sjis_name_bytes, _, had_err) = encoding_rs::SHIFT_JIS.encode(sjis_name);
    assert!(!had_err);
    let enc_sjis_name = encrypt_kif_filename(&sjis_name_bytes, vhash, 789);
    let dec_sjis_name = decrypt_kif_filename(&enc_sjis_name, vhash, 789);
    assert_eq!(dec_sjis_name, sjis_name);
    assert!(!dec_sjis_name.contains('\u{FFFD}'));
}

#[test]
fn test_vfs_encoding_policy_isolation_prevents_uif_contamination() {
    // 构造 UIF 表：把 '槇' -> '吧'，'凜' -> '你'
    let uif = Arc::new(UifTable::from_pairs("槇凜", "吧你", true).unwrap());

    // Shift-JIS 编码 "槇凜"
    let (sjis_bytes, _, _) = encoding_rs::SHIFT_JIS.encode("槇凜");

    let uif_kif = Arc::new(
        KifArchive::from_bytes(
            "update01.int",
            build_synthetic_kif(&[("uif_only.txt", &sjis_bytes)], None),
            None,
        )
        .unwrap(),
    );
    let raw_kif = Arc::new(
        KifArchive::from_bytes(
            "scene.int",
            build_synthetic_kif(&[("raw_jp.txt", &sjis_bytes)], None),
            None,
        )
        .unwrap(),
    );
    let utf8_kif = Arc::new(
        KifArchive::from_bytes(
            "patch_utf8.int",
            build_synthetic_kif(&[("utf8_patch.txt", "槇凜".as_bytes())], None),
            None,
        )
        .unwrap(),
    );

    let mut vfs = Cs2Vfs::new();
    vfs.set_uif_table(uif);
    vfs.mount_kif("outer_utf8", utf8_kif, EncodingPolicy::Utf8, None);
    vfs.mount_kif("update01", uif_kif, EncodingPolicy::ShiftJisWithUif, None);
    vfs.mount_kif("scene_raw", raw_kif, EncodingPolicy::RawShiftJis, None);

    assert_eq!(vfs.open_container_fds(), 0);
    assert!(vfs.open_container_fds() <= 10);

    // 1. 命中 ShiftJisWithUif 层 -> 执行 UIF 替换
    let (txt_uif, layer, pol) = vfs.read_text("UIF_ONLY.TXT").unwrap();
    assert_eq!(txt_uif, "吧你");
    assert_eq!(layer, "update01");
    assert_eq!(pol, EncodingPolicy::ShiftJisWithUif);

    // 2. 命中 RawShiftJis 层 -> 严禁经过 UIF 映射表！
    let (txt_raw, _, pol_raw) = vfs.read_text("raw_jp.txt").unwrap();
    assert_eq!(txt_raw, "槇凜");
    assert_eq!(pol_raw, EncodingPolicy::RawShiftJis);

    // 3. 命中 Utf8 层 -> 严禁经过 UIF 映射表！
    let (txt_utf8, _, pol_utf8) = vfs.read_text("utf8_patch.txt").unwrap();
    assert_eq!(txt_utf8, "槇凜");
    assert_eq!(pol_utf8, EncodingPolicy::Utf8);
}

#[test]
fn test_catscene_lenient_zlib_and_text_fix_overlay_and_0x5c_safety() {
    let uif = UifTable::from_pairs("槇凜", "吧你", true).unwrap();
    // 含 Shift-JIS 0x5C 尾字节的经典字符「表」(0x95 0x5C)、「ソ」(0x83 0x5C)、「能」(0x94 0x5C)
    let (cmd_sjis, _, _) = encoding_rs::SHIFT_JIS.encode("title \"表示能力ソテスト\" 1 // 注释");
    let (dlg_sjis, _, _) = encoding_rs::SHIFT_JIS.encode("逃槇\\@\\fc1;凜");

    // 故意截断 zlib 末尾 4 字节（模拟第三部 pro_005.cst / pro_008.cst）
    let cst_bytes = build_synthetic_cst(
        &[
            (0x01, 0x30, &cmd_sjis),
            (0x01, 0x20, &dlg_sjis),
            (0x01, 0x02, b""),
        ],
        4,
    );

    // 验证先经 UIF 解码结果
    let decoded_before_fix = decode_with_policy(&dlg_sjis, EncodingPolicy::ShiftJisWithUif, Some(&uif));
    assert_eq!(decoded_before_fix, "逃吧\\@\\fc1;你");

    // 构造 text_fix.json（在 UIF 解码之后覆写，且译文刻意包含 '槇' 验证绝不二次过 UIF）
    let fix_file = TextFixFile {
        schema_version: 1,
        game_id: "grisaia1".into(),
        entries: vec![TextFixEntry {
            script_name: "Test_Trunc.CST".into(),
            entry_index: 1,
            entry_kind: 0x20,
            orig_crc16: crc16_ccitt(decoded_before_fix.as_bytes()),
            orig_text: decoded_before_fix.clone(),
            translated_text: "快逃吧槇\\@\\fc1;你".into(),
            command_tag: None,
        }],
    };
    let overlay = TextFixOverlay::from_file_model(fix_file).unwrap();

    let scene = CatScene::parse(
        "test_trunc.cst",
        &cst_bytes,
        EncodingPolicy::ShiftJisWithUif,
        Some(&uif),
        Some(&overlay),
        ControlCodeCheckMode::Strict,
    )
    .unwrap();

    assert!(scene.zlib_truncated_tail, "应检测到宽松截断尾并成功恢复");
    assert_eq!(scene.text_fix_applied_count, 1);
    assert_eq!(scene.entries[1].kind, CstEntryKind::Dialogue);
    assert_eq!(scene.entries[1].text, "快逃吧槇\\@\\fc1;你");
    assert!(scene.entries[1].patched_by_text_fix);

    // 验证 UTF-8 词法切分彻底规避 0x5C 误转义
    let tokens = tokenize_cs2_command(&scene.entries[0].text);
    assert_eq!(tokens, vec!["title", "表示能力ソテスト", "1"]);

    // 验证 orig_crc16 不匹配报错
    let bad_crc_overlay = TextFixOverlay::from_file_model(TextFixFile {
        schema_version: 1,
        game_id: "grisaia1".into(),
        entries: vec![TextFixEntry {
            script_name: "test_trunc.cst".into(),
            entry_index: 1,
            entry_kind: 0x20,
            orig_crc16: 0xDEAD,
            orig_text: decoded_before_fix.clone(),
            translated_text: "坏校验\\@\\fc1;".into(),
            command_tag: None,
        }],
    })
    .unwrap();
    let err = CatScene::parse(
        "test_trunc.cst",
        &cst_bytes,
        EncodingPolicy::ShiftJisWithUif,
        Some(&uif),
        Some(&bad_crc_overlay),
        ControlCodeCheckMode::Strict,
    )
    .unwrap_err();
    assert!(matches!(err, Cs2Error::TextFix(_)));

    // 验证 CS2 控制符提取（含 \pc、\fn、\fss、\c0x0000ff;、\c、\w12 等真实三部曲控制符，且不贪婪吞并后续 ASCII 词）
    assert_eq!(
        extract_cs2_control_codes("甲\\n乙\\@\\fc1;丙"),
        vec!["\\n", "\\@", "\\fc1;"]
    );
    assert_eq!(
        extract_cs2_control_codes("\u{3000}\\pcHello\\fss世界\\fnOK\\c0x0000ff;蓝\\cEnd\\w12ABC\\f-20;"),
        vec!["\\pc", "\\fss", "\\fn", "\\c0x0000ff;", "\\c", "\\w12", "\\f-20;"]
    );
    assert!(verify_cs2_control_codes("甲\\n乙\\@\\fc1;丙", "甲乙\\@\\fc1;丙").is_ok());
    assert!(verify_cs2_control_codes("甲\\@\\fc1;丙", "甲\\fc1;丙").is_err());
    assert!(verify_cs2_control_codes("\\pc中文\\fn", "\\pcEnglish\\fnOK").is_ok());
    assert!(verify_cs2_control_codes("\\pc中文", "\\p中文").is_err());

    // 验证 entry_kind 不匹配时报错
    let bad_kind_overlay = TextFixOverlay::from_file_model(TextFixFile {
        schema_version: 1,
        game_id: "grisaia1".into(),
        entries: vec![TextFixEntry {
            script_name: "test_trunc.cst".into(),
            entry_index: 1,
            entry_kind: 0x30, // 实际为 0x20
            orig_crc16: crc16_ccitt(decoded_before_fix.as_bytes()),
            orig_text: decoded_before_fix.clone(),
            translated_text: "类型错\\@\\fc1;".into(),
            command_tag: None,
        }],
    })
    .unwrap();
    let kind_err = CatScene::parse(
        "test_trunc.cst",
        &cst_bytes,
        EncodingPolicy::ShiftJisWithUif,
        Some(&uif),
        Some(&bad_kind_overlay),
        ControlCodeCheckMode::Strict,
    )
    .unwrap_err();
    assert!(matches!(kind_err, Cs2Error::TextFix(_)));

    // 顺带验证宽松流式解压直接接口
    let raw_data = b"CatSystem2 lenient inflate test payload repeated repeated repeated!";
    let mut comp = zlib_compress(raw_data);
    comp.truncate(comp.len() - 4);
    let (dec, trunc) = inflate_lenient_zlib(&comp, raw_data.len()).unwrap();
    assert!(trunc);
    assert_eq!(dec, raw_data);
}

#[test]
fn test_hg3_two_level_linked_list_and_oversized_cg_logical_coords_contract() {
    // 1. 多 Entry + ats0001 + 普通尺寸
    let multi_hg3 = build_synthetic_hg3(&[
        (301, 64, 32, 100, 200, 100, 200, true),
        (300, 64, 32, 100, 200, 100, 200, false),
    ]);
    let img = Hg3Image::decode(&multi_hg3).unwrap();
    assert_eq!(img.entries.len(), 2);
    assert_eq!(img.entries[0].entry_id, 301);
    assert_eq!(img.entries[1].entry_id, 300);
    assert!(img.entries[0].tags.iter().any(|t| t.tag_name == "ats0001" && t.length == 8));
    let f0 = &img.entries[0].frames[0];
    assert_eq!((f0.logical_w, f0.logical_h), (64, 32));
    assert_eq!((f0.pixel_w, f0.pixel_h), (64, 32));
    assert_eq!(f0.pixel_scale, 1.0);
    assert!(!f0.non_lru);
    assert_eq!(f0.rgba.len(), 64 * 32 * 4);

    // 2. 超大竖图 CG（2560×2880）降采样契约（T1 红线 max(w,h)<=1920）：pixel_w=1707, pixel_h=1920, logical/offset/base 绝对不变, non_lru=true
    let big_hg3 = build_synthetic_hg3(&[(0, 2560, 2880, 120, -40, 1280, 1440, false)]);
    let big_img = Hg3Image::decode_with_options(&big_hg3, Hg3DecodeOptions::default()).unwrap();
    let bf = &big_img.entries[0].frames[0];
    assert_eq!(bf.logical_w, 2560);
    assert_eq!(bf.logical_h, 2880);
    assert_eq!((bf.offset_x, bf.offset_y), (120, -40));
    assert_eq!((bf.base_x, bf.base_y), (1280, 1440));
    assert_eq!(bf.pixel_w, 1707);
    assert_eq!(bf.pixel_h, OVERSIZED_TARGET_WIDTH);
    assert!((bf.pixel_scale - (1920.0 / 2880.0)).abs() < 1e-6);
    assert!(bf.non_lru);
    // 4. 验证非零多通道 RGBA 图像完整 HG-3 编解码往返（防 4 分段 2-bit 字节序/通道反转回归）
    let (w, h) = (4u32, 2u32);
    let expected_top_down_rgba: Vec<u8> = vec![
        // Row 0 (top): 4 pixels with distinct R, G, B, A
        0xE1, 0x73, 0x29, 0xFF, 0x10, 0xA4, 0x5C, 0xC8, 0x80, 0x20, 0xF0, 0x99, 0x33, 0xCC, 0x44, 0xEE,
        // Row 1 (bottom): 4 pixels with distinct R, G, B, A
        0xFA, 0x12, 0x88, 0x77, 0x05, 0xE8, 0x3A, 0xFF, 0x61, 0x92, 0xC3, 0x40, 0xD5, 0x4B, 0x1F, 0xAB,
    ];
    let nonzero_hg3 = build_synthetic_hg3_from_rgba(0, w, h, &expected_top_down_rgba);
    let decoded_nz = Hg3Image::decode(&nonzero_hg3).unwrap();
    let f_nz = &decoded_nz.entries[0].frames[0];
    assert_eq!((f_nz.pixel_w, f_nz.pixel_h), (w, h));
    assert_eq!(f_nz.rgba, expected_top_down_rgba, "HG-3 非零 RGBA 像素必须逐字节精确还原");
}

/// 将 Top-Down RGBA 像素完整编码为标准 HG-3（Bottom-Up BGRA -> 2D 差分 -> Zigzag -> 4 分段 2-bit 交错 -> Elias-Gamma RLE -> zlib）。
fn build_synthetic_hg3_from_rgba(eid: u32, w: u32, h: u32, top_down_rgba: &[u8]) -> Vec<u8> {
    let wu = w as usize;
    let hu = h as usize;
    let stride = wu * 4;
    let mut bgra_bu = vec![0u8; stride * hu];
    for y in 0..hu {
        let src_row = (hu - 1 - y) * stride;
        let dst_row = y * stride;
        for x in 0..wu {
            let s = src_row + x * 4;
            let d = dst_row + x * 4;
            bgra_bu[d] = top_down_rgba[s + 2];     // B
            bgra_bu[d + 1] = top_down_rgba[s + 1]; // G
            bgra_bu[d + 2] = top_down_rgba[s];     // R
            bgra_bu[d + 3] = top_down_rgba[s + 3]; // A
        }
    }
    // 逆向 2D 差分（先对 y>=1 做垂直差分，再对 y=0 做水平差分）
    let mut delta = bgra_bu.clone();
    for y in (1..hu).rev() {
        let row = y * stride;
        let prev = (y - 1) * stride;
        for x in 0..stride {
            delta[row + x] = bgra_bu[row + x].wrapping_sub(bgra_bu[prev + x]);
        }
    }
    for x in (4..stride).rev() {
        delta[x] = bgra_bu[x].wrapping_sub(bgra_bu[x - 4]);
    }
    // Zigzag 编码：signed byte -> unsigned
    let zigzag = |b: u8| -> u8 {
        if (b as i8) < 0 {
            (!b << 1) | 1
        } else {
            b << 1
        }
    };
    let sect = delta.len() / 4;
    let mut rle_plain = vec![0u8; delta.len()];
    for i in 0..sect {
        let v0 = zigzag(delta[i * 4]);
        let v1 = zigzag(delta[i * 4 + 1]);
        let v2 = zigzag(delta[i * 4 + 2]);
        let v3 = zigzag(delta[i * 4 + 3]);
        rle_plain[i] = (v3 & 0xC0) | ((v2 & 0xC0) >> 2) | ((v1 & 0xC0) >> 4) | ((v0 & 0xC0) >> 6);
        rle_plain[sect + i] = ((v3 & 0x30) << 2) | (v2 & 0x30) | ((v1 & 0x30) >> 2) | ((v0 & 0x30) >> 4);
        rle_plain[sect * 2 + i] = ((v3 & 0x0C) << 4) | ((v2 & 0x0C) << 2) | (v1 & 0x0C) | ((v0 & 0x0C) >> 2);
        rle_plain[sect * 3 + i] = ((v3 & 0x03) << 6) | ((v2 & 0x03) << 4) | ((v1 & 0x03) << 2) | (v0 & 0x03);
    }

    // 单次 copy_flag=1 拷贝全部 rle_plain
    let mut bits = Vec::new();
    bits.push(1u8);
    for val in [rle_plain.len(), rle_plain.len()] {
        let zeros = (usize::BITS - 1 - val.leading_zeros()) as usize;
        for _ in 0..zeros {
            bits.push(0);
        }
        bits.push(1);
        for bi in (0..zeros).rev() {
            bits.push(((val >> bi) & 1) as u8);
        }
    }
    let mut cmd_raw = vec![0u8; (bits.len() + 7) / 8];
    for (idx, b) in bits.into_iter().enumerate() {
        if b != 0 {
            cmd_raw[idx >> 3] |= 1 << (idx & 7);
        }
    }

    let data_zlib = zlib_compress(&rle_plain);
    let cmd_zlib = zlib_compress(&cmd_raw);
    let mut img_body = Vec::new();
    img_body.extend_from_slice(&0u32.to_le_bytes());
    img_body.extend_from_slice(&h.to_le_bytes());
    img_body.extend_from_slice(&(data_zlib.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(rle_plain.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(cmd_zlib.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&(cmd_raw.len() as u32).to_le_bytes());
    img_body.extend_from_slice(&data_zlib);
    img_body.extend_from_slice(&cmd_zlib);

    let mut stdinfo = Vec::new();
    for v in [w as i32, h as i32, 32, 0, 0, w as i32, h as i32, 1, 0, 0] {
        stdinfo.extend_from_slice(&v.to_le_bytes());
    }

    let mut entry_body = Vec::new();
    let tags: [(&[u8; 8], Vec<u8>); 2] = [(b"stdinfo\0", stdinfo), (b"img0000\0", img_body)];
    for (ti, (sig, body)) in tags.iter().enumerate() {
        let t_next = if ti + 1 == tags.len() { 0u32 } else { (16 + body.len()) as u32 };
        entry_body.extend_from_slice(*sig);
        entry_body.extend_from_slice(&t_next.to_le_bytes());
        entry_body.extend_from_slice(&(body.len() as u32).to_le_bytes());
        entry_body.extend_from_slice(body);
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"HG-3");
    out.extend_from_slice(&12u32.to_le_bytes());
    out.extend_from_slice(&0x0300u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&eid.to_le_bytes());
    out.extend_from_slice(&entry_body);
    out
}

#[test]
fn test_anm_deterministic_step_and_infinite_loop_fuse() {
    // 1. 构造二进制 ANM（2 帧循环）验证解析与确定性步进
    let mut anm_bytes = Vec::new();
    anm_bytes.extend_from_slice(b"ANM\0");
    anm_bytes.extend_from_slice(&0u32.to_le_bytes());
    anm_bytes.extend_from_slice(&3u32.to_le_bytes()); // 3 lines
    anm_bytes.extend_from_slice(&[0u8; 20]);

    let push_line = |buf: &mut Vec<u8>, op: u32, ps: &[(u32, i32)]| {
        buf.extend_from_slice(&op.to_le_bytes());
        for i in 0..8 {
            let (k, v) = ps.get(i).copied().unwrap_or((0, 0));
            buf.extend_from_slice(&k.to_le_bytes());
            buf.extend_from_slice(&v.to_le_bytes());
        }
    };
    push_line(&mut anm_bytes, 0, &[(0, 10), (0, 2), (0, 5), (0, 4), (0, -2)]);
    push_line(&mut anm_bytes, 0, &[(0, 11), (0, 3), (0, 3)]);
    push_line(&mut anm_bytes, 3, &[(0, 0)]);

    let parsed = AnmFile::parse(&anm_bytes).unwrap();
    assert_eq!(parsed.lines.len(), 3);

    let mut prog_a = parsed.clone().into_program();
    let mut prog_b = parsed.into_program();
    let mut rng_a = DeterministicRng::new(20261201);
    let mut rng_b = DeterministicRng::new(20261201);

    let st_a1 = prog_a.step(0, &mut rng_a).unwrap();
    let st_b1 = prog_b.step(0, &mut rng_b).unwrap();
    assert_eq!(st_a1, st_b1);
    assert_eq!(st_a1.frame_id, 10);
    assert_eq!((st_a1.offset_x, st_a1.offset_y), (4, -2));

    let st_a2 = prog_a.step(200, &mut rng_a).unwrap();
    let st_b2 = prog_b.step(200, &mut rng_b).unwrap();
    assert_eq!(st_a2, st_b2);

    // 2. 死循环熔断测试（0: op=3 Jump 0 连续执行超过 max_ops_per_tick=64）
    let mut loop_prog = AnmProgram::from_lines(vec![AnmLine {
        opcode: 3,
        params: [
            AnmParam { kind: 0, value: 0 },
            AnmParam::default(),
            AnmParam::default(),
            AnmParam::default(),
            AnmParam::default(),
            AnmParam::default(),
            AnmParam::default(),
            AnmParam::default(),
        ],
    }]);
    assert_eq!(loop_prog.max_ops_per_tick, DEFAULT_MAX_OPS_PER_TICK);
    let err = loop_prog.step(16, &mut rng_a).unwrap_err();
    assert!(matches!(err, Cs2Error::AnmFuseTripped { max_ops: 64 }));
}

#[test]
fn test_config_parsers_nametable_cglist_vram_startup_fes() {
    // nametable.csv（同时兼容无引号与双引号）
    let nt = parse_nametable_csv(
        "0\t\"由美子\"\t\"yum\"\t\"%f%nS\"\r\n1\t天音\tama\t%f%nS\r\n".as_bytes(),
        EncodingPolicy::Utf8,
        None,
    );
    assert_eq!(nt.len(), 2);
    assert_eq!(nt[0].display_name, "由美子");
    assert_eq!(nt[1].voice_prefix, "ama");

    // cglist.dat
    let mut cg_raw = Vec::new();
    cg_raw.extend_from_slice(&0u32.to_le_bytes());
    cg_raw.extend_from_slice(&0u32.to_le_bytes());
    cg_raw.extend_from_slice(&1u32.to_le_bytes());
    cg_raw.extend_from_slice(&200u32.to_le_bytes());
    let push_cstr64 = |buf: &mut Vec<u8>, s: &str| {
        let mut b = [0u8; 64];
        b[..s.len()].copy_from_slice(s.as_bytes());
        buf.extend_from_slice(&b);
    };
    push_cstr64(&mut cg_raw, "yum018");
    cg_raw.extend_from_slice(&2u32.to_le_bytes());
    push_cstr64(&mut cg_raw, "yum018a");
    push_cstr64(&mut cg_raw, "yum018b");
    let cgl = parse_cglist_dat(&cg_raw).unwrap();
    assert_eq!(cgl.groups.len(), 1);
    assert_eq!(cgl.groups[0].flag_id, 200);
    assert_eq!(cgl.groups[0].variants, vec!["yum018a", "yum018b"]);

    // vram.xml
    let vram_xml = r#"<?xml version="1.0"?><document><plane><pl00><x>10</x><y>20</y><width>1536</width><height>850</height><disp>1</disp><shift_x>0</shift_x><shift_y>0</shift_y><base><x>512</x><y>288</y></base><pos><x>512</x><y>288</y></pos></pl00></plane></document>"#;
    let vram = parse_vram_xml(vram_xml.as_bytes(), EncodingPolicy::Utf8, None);
    assert_eq!(vram.planes.len(), 1);
    assert_eq!((vram.planes[0].x, vram.planes[0].y), (10, 20));
    assert_eq!((vram.planes[0].base_x, vram.planes[0].base_y), (512, 288));

    // startup.xml
    let st = parse_startup_xml(
        b"<startup><width>1280</width><height>720</height><int>scene.int</int><int>movie.int</int></startup>",
        EncodingPolicy::Utf8,
        None,
    );
    assert_eq!(st.screen_width, Some(1280));
    assert_eq!(st.int_archives, vec!["scene.int", "movie.int"]);

    // FES
    let fes_text = b"#MACRO\r\nTEST 1\r\n#SUBCOMMAND\r\n";
    let fes_comp = zlib_compress(fes_text);
    let mut fes_raw = Vec::new();
    fes_raw.extend_from_slice(b"FES\0");
    fes_raw.extend_from_slice(&(fes_comp.len() as u32).to_le_bytes());
    fes_raw.extend_from_slice(&(fes_text.len() as u32).to_le_bytes());
    fes_raw.extend_from_slice(&0u32.to_le_bytes());
    fes_raw.extend_from_slice(&fes_comp);
    let fes = parse_fes("sample.fes", &fes_raw, EncodingPolicy::Utf8, None).unwrap();
    assert_eq!(fes.sections, vec!["#MACRO", "#SUBCOMMAND"]);
}

#[test]
fn test_profile_flat_uif_and_config_dir_override_priority() {
    use cs2_core::profile::{mount_game_vfs, GameId, GameMountConfig};
    use std::fs;
    use std::path::PathBuf;

    let tmp_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/test_profile_flat_uif");
    let _ = fs::remove_dir_all(&tmp_root);
    fs::create_dir_all(tmp_root.join("config")).unwrap();

    // 写入平铺 uif_config.json 与 UPDATE01.INT（模拟 iOS BYOA 扁平部署，无独立 patch_bundle_dir）
    fs::write(
        tmp_root.join("uif_config.json"),
        r#"{"character_substitution":{"enable":true,"source_characters":"槇凜","target_characters":"吧你"}}"#,
    )
    .unwrap();
    let (sjis_bytes, _, _) = encoding_rs::SHIFT_JIS.encode("槇凜");
    let u01_bytes = build_synthetic_kif(&[("u01_only.txt", &sjis_bytes)], None);
    fs::write(tmp_root.join("UPDATE01.INT"), &u01_bytes).unwrap();

    // 写入 config.int（低优先级）与散装 config/startup.xml（高优先级）
    let cfg_int_bytes = build_synthetic_kif(&[("startup.xml", b"<width>800</width>")], None);
    fs::write(tmp_root.join("config.int"), &cfg_int_bytes).unwrap();
    fs::write(tmp_root.join("config/startup.xml"), &sjis_bytes).unwrap();

    let (vfs, _) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: tmp_root.clone(),
        exe_path: None,
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir: None,
        mount_audio_archives: false,
    })
    .unwrap();

    // 1. 平铺部署自动识别 uif_config.json，UPDATE01.INT 走 ShiftJisWithUif
    let (u01_txt, layer1, pol1) = vfs.read_text("u01_only.txt").unwrap();
    assert_eq!(u01_txt, "吧你");
    assert_eq!(layer1, "root_update01");
    assert_eq!(pol1, EncodingPolicy::ShiftJisWithUif);

    // 2. 散装 config/startup.xml 优先于 config.int
    let (cfg_txt, layer2, pol2) = vfs.read_text("config/startup.xml").unwrap();
    assert_eq!(cfg_txt, "吧你");
    assert_eq!(layer2, "config_dir");
    assert_eq!(pol2, EncodingPolicy::ShiftJisWithUif);

    let _ = fs::remove_dir_all(&tmp_root);
}

#[test]
fn test_batch3b_profile_sysvoice_and_save_isolation() {
    use std::fs;
    use cs2_core::audio::AudioStageState;
    use cs2_core::profile::GameId;
    use cs2_core::save::{GlobalState, SaveManager, SaveSlotData, SaveSlotId, SAVE_SCHEMA_VERSION};
    use cs2_core::stage::StageSnapshot;

    let profile = GameId::Grisaia1.profile();
    // 1. 实盘 7 位 System Voice 角色与事件映射（含 JB #814==13 特例 se_jb_014）
    assert_eq!(profile.sysvoice_chars.len(), 7);
    assert_eq!(profile.char_volumes.len(), 8);
    assert_eq!(profile.recollections.len(), 16);
    assert_eq!(profile.bgm_tracks.len(), 41);
    assert_eq!(profile.movies.len(), 13);
    assert_eq!(
        profile.resolve_sysvoice_asset(0, "title").as_deref(),
        Some("se_yum_002")
    );
    assert_eq!(
        profile.resolve_sysvoice_asset(1, "save_open").as_deref(),
        Some("se_ama_010")
    );
    assert_eq!(
        profile.resolve_sysvoice_asset(6, "menu_open").as_deref(),
        Some("se_jb_014")
    );
    assert_eq!(
        profile.resolve_sysvoice_asset(2, "select_char").as_deref(),
        Some("se_mic_021")
    );

    // 2. preview_unlock_all 仅放行 Extra 展示，绝不污染真实 unlocked_cgs / cleared_routes
    let mut gs = GlobalState::new(GameId::Grisaia1);
    assert!(!gs.is_extra_unlocked());
    gs.prefs.preview_unlock_all = true;
    assert!(gs.is_extra_unlocked());
    assert!(gs.is_recollection_unlocked(&profile.recollections[0]));
    assert!(gs.cleared_routes.is_empty());
    assert!(gs.unlocked_cgs.is_empty());
    gs.prefs.preview_unlock_all = false;
    assert!(!gs.is_extra_unlocked());
    assert!(!gs.is_recollection_unlocked(&profile.recollections[0]));

    // 3. 原子落盘 + 缩略图 + last_saved_slot 单删清标 + All Delete 绝不动 global_state
    let tmp = std::env::temp_dir().join(format!(
        "cs2_b3b_save_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    let mgr = SaveManager::new(&tmp, profile).unwrap();
    gs.unlock_cg("yum018");
    gs.mark_read("com01.cst", 42);
    gs.sync_char_volumes_to_global_vars(&profile);
    assert_eq!(gs.global_vars.get(&670), Some(&100));

    let slot1 = SaveSlotId::Normal { page: 1, slot: 0 };
    let slot9 = SaveSlotId::Normal { page: 9, slot: 7 };
    let slot_ql = SaveSlotId::Quick { slot: 0 };
    let fake_jpg = b"\xFF\xD8\xFF\xE0FAKEJPEG\xFF\xD9";
    let make_data = |k: String| SaveSlotData {
        schema_version: SAVE_SCHEMA_VERSION,
        game_id: GameId::Grisaia1,
        slot_key: k,
        saved_at_unix: 1_700_000_000,
        chapter_title: "第一章".into(),
        preview_text: "测试对白".into(),
        script_name: "com01.cst".into(),
        pc: 42,
        call_stack: vec![],
        local_vars: Default::default(),
        str_vars: Default::default(),
        stage: StageSnapshot::default(),
        audio: AudioStageState::default(),
        novel_mode: false,
        nvl_accumulated_raw: vec![],
        nvl_clear_on_next_advance: false,
        speaker: "雄二".into(),
        dialogue_raw: "测试对白".into(),
        dialogue_entry_index: 42,
        pending_choices: vec![],
        pending_choice_fes: None,
        frame_visible: true,
        mesdraw_enabled: true,
        silent_auto_active: false,
        active_view: "meswnd".into(),
    };
    mgr.save_slot_with_thumbnail(slot1, &make_data(slot1.key()), Some(fake_jpg), &mut gs)
        .unwrap();
    mgr.save_slot_with_thumbnail(slot9, &make_data(slot9.key()), Some(fake_jpg), &mut gs)
        .unwrap();
    mgr.save_slot_with_thumbnail(slot_ql, &make_data(slot_ql.key()), Some(fake_jpg), &mut gs)
        .unwrap();
    assert_eq!(gs.last_saved_slot.as_deref(), Some("ql_s00"));
    assert_eq!(mgr.read_slot_thumbnail(slot9).as_deref(), Some(fake_jpg.as_slice()));

    // 单删 last_saved_slot (ql_s00) 后：任何页签都绝不能错误复活旧槽 NEW 角标，且磁盘仍有存档 has_any_save == true
    assert!(mgr.delete_slot_with_gs(slot_ql, &mut gs).unwrap());
    assert!(gs.last_saved_slot.is_none());
    assert!(mgr.has_any_save());
    for tab in ["01", "09", "QL", "Auto"] {
        let page = mgr.list_tab_summaries(tab, &gs);
        assert!(
            page.iter().all(|s| !s.is_latest),
            "单删最新槽后页签 {tab} 不应复活任何 NEW 角标"
        );
    }

    // 覆写已有缩略图的槽位但不传缩略图：必须删除旧 .jpg 防画面张冠李戴
    mgr.save_slot(slot1, &make_data(slot1.key()), &mut gs).unwrap();
    assert!(mgr.read_slot_thumbnail(slot1).is_none());

    // 单删 slot9 同步清除其缩略图
    assert!(mgr.delete_slot_with_gs(slot9, &mut gs).unwrap());
    assert!(mgr.read_slot_thumbnail(slot9).is_none());

    // All Delete 绝不动 global_state
    let deleted = mgr.delete_all_saves(&mut gs).unwrap();
    assert_eq!(deleted, 1);
    assert!(!mgr.has_any_save());
    let reloaded = mgr.load_global_state().unwrap();
    assert!(reloaded.unlocked_cgs.contains("yum018"));
    assert!(reloaded.is_read("com01.cst", 42));
    assert_eq!(reloaded.global_vars.get(&670), Some(&100));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn test_ios_byoa_no_loose_startup_xml_and_mixed_case_mount() {
    use cs2_core::profile::{mount_game_vfs, GameId, GameMountConfig};
    use cs2_core::save::GlobalState;
    use cs2_core::vfs::find_subdir_in_dir_ci;
    use cs2_core::vm::CatSceneVm;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;

    let tmp_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/test_ios_mixed_case_no_startup");
    let _ = fs::remove_dir_all(&tmp_root);
    fs::create_dir_all(tmp_root.join("PaTcH")).unwrap();

    // 刻意不创建磁盘散装 config/ 或 config/startup.xml，且全文件名采用大小写混合形式
    fs::write(
        tmp_root.join("UiF_CoNfIg.JsOn"),
        r#"{"character_substitution":{"enable":true,"source_characters":"槇凜","target_characters":"吧你"}}"#,
    )
    .unwrap();
    let (sjis_uif, _, _) = encoding_rs::SHIFT_JIS.encode("槇凜");
    let u01_bytes = build_synthetic_kif(&[("patched_line.txt", &sjis_uif)], None);
    fs::write(tmp_root.join("uPdAtE01.InT"), &u01_bytes).unwrap();

    let u00_bytes = build_synthetic_kif(&[("u00_item.txt", b"hello_u00")], None);
    fs::write(tmp_root.join("update00.int"), &u00_bytes).unwrap();

    let scene_bytes = build_synthetic_kif(&[("dummy.cst", b"CATSCENE")], None);
    fs::write(tmp_root.join("ScEnE.iNt"), &scene_bytes).unwrap();

    let cfg_int_bytes = build_synthetic_kif(&[("nametable.csv", b"0\tYumiko\tyum\t%f%nS\r\n")], None);
    fs::write(tmp_root.join("CoNfIg.InT"), &cfg_int_bytes).unwrap();

    let fes_bytes = build_synthetic_kif(&[("dummy.fes", b"FES\0")], None);
    fs::write(tmp_root.join("FeS.iNt"), &fes_bytes).unwrap();

    let img_bytes = build_synthetic_kif(&[("bg01.hg3", b"HG-3")], None);
    fs::write(tmp_root.join("ImAgE.iNt"), &img_bytes).unwrap();

    let bgm_bytes = build_synthetic_kif(&[("bgm01.ogg", b"OggS")], None);
    fs::write(tmp_root.join("BgM.iNt"), &bgm_bytes).unwrap();

    let se_bytes = build_synthetic_kif(&[("se01.ogg", b"OggS")], None);
    fs::write(tmp_root.join("Se.iNt"), &se_bytes).unwrap();

    let outer_patch_dir = find_subdir_in_dir_ci(&tmp_root, "patch");
    assert!(outer_patch_dir.is_some(), "应能大小写不敏感找到 PaTcH 子目录");

    let (vfs, _) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: tmp_root.clone(),
        exe_path: None,
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir,
        mount_audio_archives: true,
    })
    .unwrap();

    // 校验缺失散装 config/startup.xml 时 VFS 挂载零报错，且所有层真实物理路径全部位于 tmp_root 下
    assert!(!tmp_root.join("config").exists());
    assert!(vfs.uif_source_path().is_some());
    let infos = vfs.layer_infos();
    assert!(infos.len() >= 9, "应成功挂载全部大小写混合封包与外置 patch 层，实际={}", infos.len());
    for info in &infos {
        assert!(
            info.source_path.starts_with(&tmp_root.display().to_string()),
            "VFS 层物理路径越界: {:?}",
            info
        );
    }

    // 验证 UIF 解码、音频封包与打包 config.int 均生效
    let (txt, layer, pol) = vfs.read_text("patched_line.txt").unwrap();
    assert_eq!(txt, "吧你");
    assert_eq!(layer, "root_update01");
    assert_eq!(pol, EncodingPolicy::ShiftJisWithUif);
    assert!(vfs.exists("bgm/bgm01.ogg"));
    assert!(vfs.exists("se/se01.ogg"));
    assert!(vfs.exists("config/nametable.csv"));

    // 验证在缺失散装 config/startup.xml 的纯净目录上构造 CatSceneVm 100% 无异常
    let profile = GameId::Grisaia1.profile();
    let vm = CatSceneVm::new(profile, Arc::new(vfs), None, GlobalState::new(GameId::Grisaia1));
    assert_eq!(vm.profile().screen_width, 1024);
    assert_eq!(vm.text_fix_entries_count(), 0);

    let _ = fs::remove_dir_all(&tmp_root);
}

#[test]
fn test_ios_text_fix_priority_external_vs_embedded_memory_json() {
    use cs2_core::text_fix::{crc16_ccitt, ControlCodeCheckMode, TextFixOverlay};
    use std::fs;
    use std::path::PathBuf;

    let tmp_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/test_ios_text_fix_priority");
    let _ = fs::remove_dir_all(&tmp_root);
    fs::create_dir_all(&tmp_root).unwrap();

    let orig = "scene テスト";
    let crc = crc16_ccitt(orig.as_bytes());
    let make_json = |translated: &str| {
        format!(
            r#"{{"schema_version":1,"game_id":"grisaia1","entries":[{{"script_name":"ama07.cst","entry_index":0,"entry_kind":48,"orig_crc16":{crc},"orig_text":"{orig}","translated_text":"{translated}"}}]}}"#
        )
    };

    let embedded_with_bom = format!("\u{feff}{}", make_json("scene 内嵌内存版"));

    // 1. 无任何外置文件 -> 回退内存直传 embedded_json（支持 UTF-8 BOM）
    let (ov1, src1) = TextFixOverlay::resolve_with_priority(
        &tmp_root,
        "grisaia1",
        None,
        Some(&embedded_with_bom),
    )
    .unwrap();
    assert!(src1.starts_with("embedded:"));
    let r1 = ov1
        .as_ref()
        .unwrap()
        .resolve_entry("ama07.cst", 0, orig, ControlCodeCheckMode::Strict)
        .unwrap();
    assert_eq!(r1, Some("scene 内嵌内存版"));

    // 2. 写入大小写混合的外置 PaTcH/TeXt_FiX.JsOn -> 必须优先于内嵌内存 JSON
    fs::create_dir_all(tmp_root.join("PaTcH")).unwrap();
    fs::write(
        tmp_root.join("PaTcH").join("TeXt_FiX.JsOn"),
        make_json("scene 外置扁平版"),
    )
    .unwrap();
    let (ov2, src2) = TextFixOverlay::resolve_with_priority(
        &tmp_root,
        "grisaia1",
        None,
        Some(&embedded_with_bom),
    )
    .unwrap();
    assert!(src2.starts_with("external:"));
    let r2 = ov2
        .as_ref()
        .unwrap()
        .resolve_entry("ama07.cst", 0, orig, ControlCodeCheckMode::Strict)
        .unwrap();
    assert_eq!(r2, Some("scene 外置扁平版"));

    // 3. 再写入大小写混合的外置 PaTcH/GrIsAiA1/TEXT_FIX.JSON -> 必须优先于扁平外置与内嵌 JSON
    fs::create_dir_all(tmp_root.join("PaTcH").join("GrIsAiA1")).unwrap();
    fs::write(
        tmp_root.join("PaTcH").join("GrIsAiA1").join("TEXT_FIX.JSON"),
        make_json("scene 外置分部优先版"),
    )
    .unwrap();
    let (ov3, src3) = TextFixOverlay::resolve_with_priority(
        &tmp_root,
        "grisaia1",
        None,
        Some(&embedded_with_bom),
    )
    .unwrap();
    assert!(src3.starts_with("external:"));
    let r3 = ov3
        .as_ref()
        .unwrap()
        .resolve_entry("ama07.cst", 0, orig, ControlCodeCheckMode::Strict)
        .unwrap();
    assert_eq!(r3, Some("scene 外置分部优先版"));

    // 4. 无外置也无内嵌 -> Ok((None, "none"))
    let _ = fs::remove_dir_all(tmp_root.join("PaTcH"));
    let (ov4, src4) =
        TextFixOverlay::resolve_with_priority(&tmp_root, "grisaia1", None, None).unwrap();
    assert!(ov4.is_none());
    assert_eq!(src4, "none");

    let _ = fs::remove_dir_all(&tmp_root);
}

#[test]
fn test_ios_movie_ogv_case_insensitive_two_level_lookup() {
    use cs2_core::vfs::resolve_movie_ogv_path_ci;
    use std::fs;
    use std::path::PathBuf;

    let tmp_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/test_ios_movie_ci");
    let _ = fs::remove_dir_all(&tmp_root);
    let mv_dir = tmp_root.join("MoViE");
    fs::create_dir_all(&mv_dir).unwrap();
    let expected = mv_dir.join("OpMoViE.OgV");
    fs::write(&expected, b"OggS_FAKE").unwrap();

    for query in ["opmovie", "OPMOVIE.MPG", "movie/OpMovie.OGV", "OpMovie.mpg"] {
        let found = resolve_movie_ogv_path_ci(query, None, Some(&tmp_root));
        assert!(found.is_some(), "应能大小写不敏感匹配影片: {query}");
        assert_eq!(
            found.unwrap().file_name().unwrap().to_string_lossy().to_ascii_lowercase(),
            "opmovie.ogv"
        );
    }

    assert!(resolve_movie_ogv_path_ci("nonexistent_mv", None, Some(&tmp_root)).is_none());
    let _ = fs::remove_dir_all(&tmp_root);
}

#[test]
fn test_g1_pure_byoa_folder_244_cst_movies_and_15_text_fix() {
    use cs2_core::cst::CatScene;
    use cs2_core::kif::KifArchive;
    use cs2_core::profile::{mount_game_vfs, GameId, GameMountConfig};
    use cs2_core::text_fix::{ControlCodeCheckMode, TextFixOverlay};
    use cs2_core::vfs::{find_subdir_in_dir_ci, resolve_movie_ogv_path_ci};
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    let pure_root = Path::new(r"U:\anti\yz\raw_games\果实");
    if !pure_root.is_dir() {
        return;
    }

    assert!(!pure_root.join("config").exists(), "纯净目录不应包含散装 config/");
    assert!(!pure_root.join("movie.int").exists(), "纯净目录不应包含原盘 movie.int");

    let outer_patch_dir = find_subdir_in_dir_ci(pure_root, "patch");
    let (vfs, vhash) = mount_game_vfs(&GameMountConfig {
        game_id: GameId::Grisaia1,
        game_root: pure_root.to_path_buf(),
        exe_path: None,
        v_code2_override: None,
        patch_bundle_dir: None,
        outer_patch_dir,
        mount_audio_archives: true,
    })
    .unwrap();

    assert_eq!(vfs.mapped_container_count(), 16, "纯净目录应精确映射 16 个 .int 容器");
    assert_eq!(vfs.open_container_fds(), 0, "运行期常驻 FD 必须恒为 0");
    assert!(vfs.uif_source_path().is_some(), "应自动加载 uif_config.json");
    for info in vfs.layer_infos() {
        assert!(
            info.source_path.starts_with(r"U:\anti\yz\raw_games\果实"),
            "VFS 层物理路径泄漏到外部: {:?}",
            info
        );
    }

    let (tf_opt, tf_src) =
        TextFixOverlay::resolve_with_priority(pure_root, "grisaia1", None, None).unwrap();
    let tf = tf_opt.expect("应从外置 patch/text_fix.json 加载");
    assert!(tf_src.starts_with(r"external:U:\anti\yz\raw_games\果实\patch\text_fix.json"));
    assert_eq!(tf.total_entries(), 15);

    // 汇总 scene.int + UPDATE00.INT + UPDATE01.INT 内全部唯一 .cst 列表（含 UPDATE01.INT 内 244 个主线 .cst 及全量 290 个 .cst）
    let mut cst_names = BTreeSet::new();
    let mut u01_cst_count = 0usize;
    for int_name in ["scene.int", "UPDATE00.INT", "UPDATE01.INT"] {
        let arc = KifArchive::open(&pure_root.join(int_name), vhash).unwrap();
        for e in arc.entries() {
            if e.key.ends_with(".cst") {
                if int_name == "UPDATE01.INT" {
                    u01_cst_count += 1;
                }
                let base = e.key.rsplit('/').next().unwrap_or(&e.key);
                cst_names.insert(base.to_string());
            }
        }
    }
    assert!(u01_cst_count >= 244, "UPDATE01.INT .cst 数量异常: {u01_cst_count}");
    assert!(cst_names.len() >= 244, "第一部 .cst 总数应 >= 244，实际={}", cst_names.len());

    // 逐一解码 244 个 .cst：核验全部 15 条 text_fix 严格生效 + 抽取全部 movie 指令引用的视频名
    let mut total_tf_applied = 0usize;
    let mut cst_movie_refs = BTreeSet::new();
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
            if entry.kind_lo == 0x30 {
                let t = entry.text.trim();
                let mut parts = t.split_whitespace();
                if let Some(cmd) = parts.next() {
                    if cmd.eq_ignore_ascii_case("movie") {
                        if let Some(arg) = parts.next() {
                            let clean = arg.trim_matches('"').to_ascii_lowercase();
                            let stem = clean
                                .rsplit(['/', '\\'])
                                .next()
                                .unwrap_or(&clean)
                                .trim_end_matches(".mpg")
                                .trim_end_matches(".ogv")
                                .to_string();
                            if !stem.is_empty() && stem != "stop" && stem != "off" {
                                cst_movie_refs.insert(stem);
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(total_tf_applied, 15, "244 个 .cst 应精确命中全部 15 条 text_fix");

    // 汇总 果实\movie\ 实际全部 .ogv 文件裸名
    let mut disk_ogvs = BTreeSet::new();
    for entry in fs::read_dir(pure_root.join("movie")).unwrap().flatten() {
        let p = entry.path();
        if p.is_file() {
            let name = p.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
            assert!(name.ends_with(".ogv"), "movie 目录发现非 .ogv 文件: {name}");
            disk_ogvs.insert(name.trim_end_matches(".ogv").to_string());
        }
    }
    assert_eq!(disk_ogvs.len(), 13, "果实\\movie\\ 必须精确包含 13 个 .ogv");

    // 断言：全部 244 个 .cst 引用的视频名 100% 命中 果实\movie\*.ogv，且 Profile 13 视频表与磁盘 13 个 .ogv 100% 一一对应
    for mv in &cst_movie_refs {
        assert!(
            disk_ogvs.contains(mv),
            ".cst 引用了缺失的视频: {mv} (disk={disk_ogvs:?})"
        );
        let resolved_p = resolve_movie_ogv_path_ci(mv, None, Some(pure_root));
        assert!(resolved_p.is_some(), "resolve_movie_ogv_path_ci 未能解析: {mv}");
    }
    let profile_movies: BTreeSet<String> = GameId::Grisaia1
        .profile()
        .movies
        .iter()
        .map(|m| m.asset_name.to_ascii_lowercase())
        .collect();
    assert_eq!(
        cst_movie_refs, disk_ogvs,
        "244+ 个 .cst 引用的全部视频名必须与 果实\\movie\\*.ogv 100% 一一对应"
    );
    assert_eq!(
        disk_ogvs, profile_movies,
        "果实\\movie\\*.ogv 必须与第一部 13 条影片表 100% 一一对应"
    );
    eprintln!(
        "[PURE_BYOA_OK] 244 cst -> text_fix_applied={total_tf_applied}/15, cst_movie_refs({}): {:?}, disk_ogvs({}): {:?}",
        cst_movie_refs.len(),
        cst_movie_refs,
        disk_ogvs.len(),
        disk_ogvs
    );
    assert!(!cst_movie_refs.is_empty());
}

#[test]
fn test_ios_apfs_scan_slow_path_bom_uif_and_traversal_guard() {
    use cs2_core::encoding::UifTable;
    use cs2_core::vfs::{
        find_file_in_dir_ci_scan, find_path_case_insensitive, find_path_case_insensitive_scan,
        find_subdir_in_dir_ci_scan,
    };
    use std::fs;
    use std::path::PathBuf;

    let tmp_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/test_ios_apfs_scan_slow_path");
    let _ = fs::remove_dir_all(&tmp_root);
    let nested = tmp_root.join("PaTcH").join("GrIsAiA1");
    fs::create_dir_all(&nested).unwrap();
    let tf_file = nested.join("TeXt_FiX.JsOn");
    fs::write(&tf_file, b"{}").unwrap();
    let mv_dir = tmp_root.join("MoViE");
    fs::create_dir_all(&mv_dir).unwrap();
    let mv_file = mv_dir.join("OpMoViE.OgV");
    fs::write(&mv_file, b"OggS").unwrap();

    // 1. 直接实跑 iOS APFS read_dir 慢路径（绕过 Windows NTFS fast-path），校验返回路径保留磁盘真实大小写
    let scanned_dir = find_subdir_in_dir_ci_scan(&tmp_root, "patch").unwrap();
    assert_eq!(scanned_dir.file_name().unwrap().to_str().unwrap(), "PaTcH");

    let scanned_file = find_file_in_dir_ci_scan(&mv_dir, "opmovie.ogv").unwrap();
    assert_eq!(scanned_file.file_name().unwrap().to_str().unwrap(), "OpMoViE.OgV");

    let scanned_deep =
        find_path_case_insensitive_scan(&tmp_root, &["patch", "grisaia1", "text_fix.json"], false)
            .unwrap();
    let comps: Vec<String> = scanned_deep
        .strip_prefix(&tmp_root)
        .unwrap()
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    assert_eq!(comps, vec!["PaTcH", "GrIsAiA1", "TeXt_FiX.JsOn"]);

    // 2. 路径穿越防护：拒绝 "." / ".." 越界逃逸 root
    assert!(find_path_case_insensitive(&tmp_root, &["..", "test_ios_apfs_scan_slow_path"], true).is_none());
    assert!(find_path_case_insensitive_scan(&tmp_root, &["PaTcH", "..", "MoViE"], true).is_none());
    assert!(find_file_in_dir_ci_scan(&tmp_root, "..").is_none());
    assert!(find_subdir_in_dir_ci_scan(&tmp_root, ".").is_none());

    // 3. UifTable 支持带 UTF-8 BOM 的 uif_config.json
    let uif_bom = "\u{feff}{\"character_substitution\":{\"enable\":true,\"source_characters\":\"槇凜\",\"target_characters\":\"吧你\"}}";
    let uif = UifTable::from_json_str(uif_bom).unwrap();
    assert!(uif.is_enabled());
    assert_eq!(uif.apply("槇凜"), "吧你");

    let _ = fs::remove_dir_all(&tmp_root);
}
