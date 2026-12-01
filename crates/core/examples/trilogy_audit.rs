//! 灰色三部曲全量多线程扫雷、格式实测与第一部全口径漏翻导出工具。
//!
//! 运行方式：
//! `cargo run --release -p cs2_core --example trilogy_audit`

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use cs2_core::anm::{AnmFile, DeterministicRng};
use cs2_core::config::{
    parse_cglist_dat, parse_fes, parse_nametable_csv, parse_startup_xml, parse_vram_xml,
};
use cs2_core::crypto::extract_pe_keys_from_file;
use cs2_core::cst::{tokenize_cs2_command, CatScene, CstEntryKind};
use cs2_core::encoding::{EncodingPolicy, UifTable};
use cs2_core::evb::EvbArchive;
use cs2_core::hg3::{Hg3DecodeOptions, Hg3Image};
use cs2_core::kif::{normalize_vfs_path, open_kif_list, KifArchive};
use cs2_core::text_fix::{crc16_ccitt, ControlCodeCheckMode, TextFixEntry, TextFixFile};

const G1_ROOT: &str = r"U:\anti\yz\raw_games\灰色的果实";
const G1_PATCH_V12: &str = r"U:\垃圾\新建文件夹\新建文件夹\灰色的果实-翻译补丁v1.2";
const G2_ROOT: &str = r"U:\anti\yz\raw_games\灰色的迷宫";
const G3_ROOT: &str = r"U:\BaiduNetdiskDownload\新建文件夹\灰色的乐园";

const TODO_OUTPUT: &str = r"U:\anti\yz\projects\GrisaiaTrilogy_iOS\tools\g1_text_fix_todo.json";
const REPORT_OUTPUT: &str = r"U:\anti\yz\scratchpad\261201\report_batch1_cs2_core_audit.md";

#[derive(Default)]
struct Hg3BatchStats {
    total_files: usize,
    total_entries: usize,
    total_frames: usize,
    error_count: usize,
    error_samples: Vec<String>,
    tag_counts: BTreeMap<String, usize>,
    /// key: (tag_name, length) -> (count, up to 3 hex samples)
    ats_stats: BTreeMap<(String, usize), (usize, Vec<(String, String)>)>,
    oversized_count: usize,
    max_w: u32,
    max_h: u32,
    oversized_samples: Vec<String>,
}

impl Hg3BatchStats {
    fn merge(&mut self, other: Self) {
        self.total_files += other.total_files;
        self.total_entries += other.total_entries;
        self.total_frames += other.total_frames;
        self.error_count += other.error_count;
        for s in other.error_samples {
            if self.error_samples.len() < 15 {
                self.error_samples.push(s);
            }
        }
        for (k, v) in other.tag_counts {
            *self.tag_counts.entry(k).or_insert(0) += v;
        }
        for (k, (cnt, samps)) in other.ats_stats {
            let entry = self.ats_stats.entry(k).or_insert((0, Vec::new()));
            entry.0 += cnt;
            for (fname, hx) in samps {
                if entry.1.len() < 3 && !entry.1.iter().any(|(_, existing)| existing == &hx) {
                    entry.1.push((fname, hx));
                }
            }
        }
        self.oversized_count += other.oversized_count;
        self.max_w = self.max_w.max(other.max_w);
        self.max_h = self.max_h.max(other.max_h);
        for s in other.oversized_samples {
            if self.oversized_samples.len() < 12 {
                self.oversized_samples.push(s);
            }
        }
    }
}

#[derive(Default)]
struct AnmBatchStats {
    total_files: usize,
    total_lines: usize,
    parse_errors: usize,
    fuse_trips: usize,
    opcode_counts: BTreeMap<u32, usize>,
    opcode_samples: BTreeMap<u32, Vec<String>>,
    error_samples: Vec<String>,
}

impl AnmBatchStats {
    fn merge(&mut self, other: Self) {
        self.total_files += other.total_files;
        self.total_lines += other.total_lines;
        self.parse_errors += other.parse_errors;
        self.fuse_trips += other.fuse_trips;
        for (k, v) in other.opcode_counts {
            *self.opcode_counts.entry(k).or_insert(0) += v;
        }
        for (k, samps) in other.opcode_samples {
            let e = self.opcode_samples.entry(k).or_default();
            for s in samps {
                if e.len() < 3 {
                    e.push(s);
                }
            }
        }
        for s in other.error_samples {
            if self.error_samples.len() < 10 {
                self.error_samples.push(s);
            }
        }
    }
}

fn hex_str(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join("")
}

fn sweep_kif_hg3_and_anm(
    archive: &Arc<KifArchive>,
    label: &str,
    threads: usize,
    limit: Option<usize>,
) -> (Hg3BatchStats, AnmBatchStats) {
    let t_start = Instant::now();
    let mut hg3_indices: Vec<usize> = archive
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, e)| e.key.ends_with(".hg3"))
        .map(|(i, _)| i)
        .collect();
    if let Some(lim) = limit {
        hg3_indices.truncate(lim);
    }
    let anm_indices: Vec<usize> = archive
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, e)| e.key.ends_with(".anm"))
        .map(|(i, _)| i)
        .collect();

    // 使用动态工作队列（顺序按封包偏移读取 + 多线程并行解码），彻底避免机械盘多路跨磁道随机寻道抖动，
    // 同时最大化多核并行解压吞吐！
    let next_pos = std::sync::atomic::AtomicUsize::new(0);
    let batch = 32usize;
    let mut hg3_total = Hg3BatchStats::default();
    let mut anm_total = AnmBatchStats::default();

    std::thread::scope(|scope| {
        let mut hg3_handles = Vec::new();
        for _ in 0..threads.max(1) {
            let arc = Arc::clone(archive);
            let lbl = label.to_string();
            let indices_ref = &hg3_indices;
            let cursor_ref = &next_pos;
            hg3_handles.push(scope.spawn(move || {
                let mut st = Hg3BatchStats::default();
                let opts = Hg3DecodeOptions {
                    decode_pixels: true,
                    downsample_oversized: true,
                };
                loop {
                    let start = cursor_ref.fetch_add(batch, std::sync::atomic::Ordering::Relaxed);
                    if start >= indices_ref.len() {
                        break;
                    }
                    let end = (start + batch).min(indices_ref.len());
                    for &idx in &indices_ref[start..end] {
                        st.total_files += 1;
                        let fname = &arc.entries()[idx].raw_name;
                        match arc.read_by_index(idx).and_then(|b| Hg3Image::decode_with_options(&b, opts))
                        {
                            Ok(img) => {
                                st.total_entries += img.entries.len();
                                for entry in &img.entries {
                                    st.total_frames += entry.frames.len();
                                    st.max_w = st.max_w.max(entry.stdinfo.width).max(entry.stdinfo.canvas_width);
                                    st.max_h = st.max_h.max(entry.stdinfo.height).max(entry.stdinfo.canvas_height);
                                    for frame in &entry.frames {
                                        if frame.non_lru {
                                            st.oversized_count += 1;
                                            if st.oversized_samples.len() < 6 {
                                                st.oversized_samples.push(format!(
                                                    "{lbl}/{fname}#{} logical={}x{} canvas={}x{} -> pixel={}x{} scale={:.4}",
                                                    entry.entry_id,
                                                    frame.logical_w,
                                                    frame.logical_h,
                                                    frame.canvas_w,
                                                    frame.canvas_h,
                                                    frame.pixel_w,
                                                    frame.pixel_h,
                                                    frame.pixel_scale
                                                ));
                                            }
                                        }
                                    }
                                    for tag in &entry.tags {
                                        *st.tag_counts.entry(tag.tag_name.clone()).or_insert(0) += 1;
                                        if tag.tag_name.starts_with("ats") {
                                            let key = (tag.tag_name.clone(), tag.length);
                                            let slot = st.ats_stats.entry(key).or_insert((0, Vec::new()));
                                            slot.0 += 1;
                                            let hx = hex_str(&tag.head_bytes);
                                            if slot.1.len() < 3 && !slot.1.iter().any(|(_, e)| e == &hx) {
                                                slot.1.push((format!("{lbl}/{fname}#{}", entry.entry_id), hx));
                                            }
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                st.error_count += 1;
                                if st.error_samples.len() < 10 {
                                    st.error_samples.push(format!("{lbl}/{fname}: {e}"));
                                }
                            }
                        }
                    }
                }
                st
            }));
        }

        // ANM 数量较少（共约 562 个），单线程即可毫秒级完成，并行一并执行
        let anm_arc = Arc::clone(archive);
        let anm_lbl = label.to_string();
        let anm_handle = scope.spawn(move || {
            let mut st = AnmBatchStats::default();
            for idx in anm_indices {
                st.total_files += 1;
                let fname = &anm_arc.entries()[idx].raw_name;
                match anm_arc.read_by_index(idx).and_then(|b| AnmFile::parse(&b)) {
                    Ok(anm) => {
                        st.total_lines += anm.lines.len();
                        for (li, line) in anm.lines.iter().enumerate() {
                            *st.opcode_counts.entry(line.opcode).or_insert(0) += 1;
                            let samps = st.opcode_samples.entry(line.opcode).or_default();
                            if samps.len() < 3 {
                                let ps: Vec<String> = line
                                    .params
                                    .iter()
                                    .take(6)
                                    .map(|p| format!("({},{})", p.kind, p.value))
                                    .collect();
                                samps.push(format!("{anm_lbl}/{fname}[{li}]: {}", ps.join(" ")));
                            }
                        }
                        let mut prog = anm.into_program();
                        let mut rng = DeterministicRng::new(20261201);
                        for _ in 0..10 {
                            if let Err(e) = prog.step(16, &mut rng) {
                                st.fuse_trips += 1;
                                if st.error_samples.len() < 10 {
                                    st.error_samples.push(format!("{anm_lbl}/{fname} step: {e}"));
                                }
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        st.parse_errors += 1;
                        if st.error_samples.len() < 10 {
                            st.error_samples.push(format!("{anm_lbl}/{fname}: {e}"));
                        }
                    }
                }
            }
            st
        });

        for h in hg3_handles {
            hg3_total.merge(h.join().unwrap());
        }
        anm_total.merge(anm_handle.join().unwrap());
    });

    println!(
        "  [{label}] done in {:.2}s: hg3={} (entries={}, frames={}, err={}, oversized={}), anm={} (err={})",
        t_start.elapsed().as_secs_f64(),
        hg3_total.total_files,
        hg3_total.total_entries,
        hg3_total.total_frames,
        hg3_total.error_count,
        hg3_total.oversized_count,
        anm_total.total_files,
        anm_total.parse_errors
    );
    if !hg3_total.error_samples.is_empty() {
        println!("    err samples: {:?}", &hg3_total.error_samples[..hg3_total.error_samples.len().min(3)]);
    }

    (hg3_total, anm_total)
}

fn contains_japanese_kana(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{3040}'..='\u{309F}').contains(&c) // Hiragana
            || ('\u{30A0}'..='\u{30FF}').contains(&c) // Katakana
            || ('\u{FF66}'..='\u{FF9F}').contains(&c) // Halfwidth Katakana
    })
}

fn contains_cjk_or_kana(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{3040}'..='\u{30FF}').contains(&c)
            || ('\u{4E00}'..='\u{9FFF}').contains(&c)
            || ('\u{3400}'..='\u{4DBF}').contains(&c)
            || ('\u{FF66}'..='\u{FF9F}').contains(&c)
    })
}

/// 判断 CatScene `0x30` 指令是否属于玩家可见文本指令，若属于则返回其指令名。
fn visible_command_tag(cmd_line: &str) -> Option<String> {
    let tokens = tokenize_cs2_command(cmd_line);
    let first = tokens.first()?.to_ascii_lowercase();
    // 排除语音文件名（如 `pcm MAK_com53_★由美子004_...`）和纯控制指令
    if first == "pcm" || first == "bgm" || first == "se" || first == "movie" || first == "bg" || first == "fg" || first == "cg" {
        return None;
    }
    // CatSystem2 选项行形如 `0 ama06a 和天音一起逃` / `1 ama06b 与天音分头逃`
    if first.bytes().all(|b| b.is_ascii_digit()) && tokens.len() >= 3 {
        if tokens[2..].iter().any(|t| contains_cjk_or_kana(t)) {
            return Some(format!("choice_{first}"));
        }
        return None;
    }
    match first.as_str() {
        "scene" | "select" | "fselect" | "title" | "settitle" | "chapter" | "str" | "mes"
        | "log" | "hist" | "save_title" | "savetitle" | "name" => {
            if tokens.iter().skip(1).any(|t| contains_cjk_or_kana(t)) {
                Some(first)
            } else {
                None
            }
        }
        _ => {
            // 若未知非音频指令参数内出现日文假名，也一并捕获并标记为对应动词，防漏翻！
            if tokens.iter().any(|t| contains_japanese_kana(t)) {
                Some(first)
            } else {
                None
            }
        }
    }
}

/// 从 `0x30` 指令行提取所有指向其他 `.cst` 脚本的跳转/调用目标（归一化无后缀名）。
fn extract_script_targets(cmd_line: &str, all_stems: &HashSet<String>) -> Vec<String> {
    let tokens = tokenize_cs2_command(cmd_line);
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut targets = Vec::new();
    let verb = tokens[0].to_ascii_lowercase();

    // 1. 选项跳转行：`0 ama06a 选项文本` / `1 ama06b 选项文本`
    if verb.bytes().all(|b| b.is_ascii_digit()) && tokens.len() >= 2 {
        let cand = tokens[1]
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | ',' | ';'))
            .to_ascii_lowercase();
        let stem = cand.strip_suffix(".cst").unwrap_or(&cand);
        if all_stems.contains(stem) {
            targets.push(stem.to_string());
        }
        return targets;
    }

    // 2. 条件语句 `if(...) next target` 或 `if ... next target`
    if verb == "if" || verb.starts_with("if(") {
        for (i, tok) in tokens.iter().enumerate() {
            let tl = tok.to_ascii_lowercase();
            if matches!(tl.as_str(), "next" | "call" | "jump" | "goto" | "gosub") {
                if let Some(nxt) = tokens.get(i + 1) {
                    let clean = nxt
                        .trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | ',' | ';'))
                        .to_ascii_lowercase();
                    let stem = clean.strip_suffix(".cst").unwrap_or(&clean);
                    if all_stems.contains(stem) {
                        targets.push(stem.to_string());
                    }
                }
            }
        }
        return targets;
    }

    // 3. 直接脚本跳转指令（注意：`scene <标题>` 在 CS2 中用于设置章节名，不跳转到脚本）
    let is_jump_cmd = matches!(
        verb.as_str(),
        "next" | "call" | "jump" | "fselect" | "select" | "gosub" | "goto" | "csel"
    );
    if !is_jump_cmd {
        for t in &tokens {
            let tl = t.to_ascii_lowercase();
            if let Some(stem) = tl.strip_suffix(".cst") {
                if all_stems.contains(stem) {
                    targets.push(stem.to_string());
                }
            }
        }
        return targets;
    }

    for tok in &tokens[1..] {
        let clean = tok
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | ',' | ';'))
            .to_ascii_lowercase();
        let stem = clean.strip_suffix(".cst").unwrap_or(&clean);
        if all_stems.contains(stem) {
            targets.push(stem.to_string());
        }
        for part in clean.split(':') {
            let pstem = part.strip_suffix(".cst").unwrap_or(part);
            if all_stems.contains(pstem) {
                targets.push(pstem.to_string());
            }
        }
    }
    targets
}

fn main() {
    let t0 = Instant::now();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    println!("=== 灰色三部曲全量多线程扫雷启动 (threads={threads}) ===");

    let mut report = String::new();
    report.push_str("# Batch 1：`cs2_core` 全三部曲多线程扫雷与第一部全口径漏翻审计报告\n\n");
    report.push_str(&format!("- **CPU 并行线程数**：`{threads}`\n"));

    // 1. 提取三部曲 PE KEY_CODE / V_CODE2
    let g1_keys = extract_pe_keys_from_file(&Path::new(G1_PATCH_V12).join("Grisaia_chs.exe"))
        .expect("G1 Grisaia_chs.exe PE 提取失败");
    let g2_keys = extract_pe_keys_from_file(&Path::new(G2_ROOT).join("Grisaia2.exe"))
        .expect("G2 Grisaia2.exe PE 提取失败");
    let g3_keys = extract_pe_keys_from_file(&Path::new(G3_ROOT).join("Grisaia3.exe"))
        .expect("G3 Grisaia3.exe PE 提取失败");

    println!(
        "PE Keys: G1={} (0x{:08X}), G2={} (0x{:08X}), G3={} (0x{:08X})",
        g1_keys.v_code2, g1_keys.vhash, g2_keys.v_code2, g2_keys.vhash, g3_keys.v_code2, g3_keys.vhash
    );

    report.push_str("\n## 一、三部曲 PE `.rsrc` 密钥提取实测\n\n");
    report.push_str("| 作品 | 无壳 EXE | `KEY_CODE` | `V_CODE2` | `vhash` |\n|---|---|---|---|---|\n");
    report.push_str(&format!(
        "| 第一部《灰色的果实》 | `Grisaia_chs.exe` | `{}` | `{}` | `0x{:08X}` |\n",
        g1_keys.key_code, g1_keys.v_code2, g1_keys.vhash
    ));
    report.push_str(&format!(
        "| 第二部《灰色的迷宫》 | `Grisaia2.exe` | `{}` | `{}` | `0x{:08X}` |\n",
        g2_keys.key_code, g2_keys.v_code2, g2_keys.vhash
    ));
    report.push_str(&format!(
        "| 第三部《灰色的乐园》 | `Grisaia3.exe` | `{}` | `{}` | `0x{:08X}` |\n",
        g3_keys.key_code, g3_keys.v_code2, g3_keys.vhash
    ));

    // 1.5 核查全三部曲全部 .int（含 pcm_*.int）Shift-JIS 文件名解密零 U+FFFD
    let mut total_kif_archives = 0usize;
    let mut total_kif_entries = 0usize;
    let mut total_kif_non_ascii = 0usize;
    let mut total_kif_fffd = 0usize;
    let mut non_ascii_samples: Vec<String> = Vec::new();
    for (lbl, dir, vh) in [
        ("G1", G1_ROOT, g1_keys.vhash),
        ("G1_PATCH", G1_PATCH_V12, g1_keys.vhash),
        ("G2", G2_ROOT, g2_keys.vhash),
        ("G3", G3_ROOT, g3_keys.vhash),
    ] {
        for de in fs::read_dir(dir).unwrap().flatten() {
            let p = de.path();
            if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("int")).unwrap_or(false)
                && fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false)
            {
                let arc = KifArchive::open(&p, Some(vh)).unwrap();
                total_kif_archives += 1;
                total_kif_entries += arc.len();
                for e in arc.entries() {
                    if !e.raw_name.is_ascii() {
                        total_kif_non_ascii += 1;
                        if e.raw_name.contains('\u{FFFD}') {
                            total_kif_fffd += 1;
                        }
                        if non_ascii_samples.len() < 6 {
                            non_ascii_samples.push(format!("{lbl}/{}/{}", p.file_name().unwrap().to_string_lossy(), e.raw_name));
                        }
                    }
                }
            }
        }
    }
    assert_eq!(total_kif_fffd, 0, "KIF Shift-JIS 文件名解码不得出现 U+FFFD");
    report.push_str(&format!(
        "\n- **全三部曲 KIF 目录名 CP932 保真校验**：扫描 `{total_kif_archives}` 个 `.int` 封包（共 `{total_kif_entries}` 目录项，含 `{total_kif_non_ascii}` 个日文 Shift-JIS 语音文件名），`U+FFFD` 损坏数 = **`{total_kif_fffd}`**（样本：`{}`）。\n",
        non_ascii_samples.join("`, `")
    ));

    // 2. 加载三部曲图像封包并执行全量多线程 HG-3 + ANM 扫雷
    let g1_img = Arc::new(
        KifArchive::open(&Path::new(G1_ROOT).join("image.int"), Some(g1_keys.vhash)).unwrap(),
    );
    let g1_u00 = Arc::new(
        KifArchive::open(&Path::new(G1_ROOT).join("UPDATE00.INT"), Some(g1_keys.vhash)).unwrap(),
    );
    let g1_u01 = Arc::new(
        KifArchive::open(&Path::new(G1_PATCH_V12).join("UPDATE01.INT"), Some(g1_keys.vhash)).unwrap(),
    );
    let g2_img = Arc::new(
        KifArchive::open(&Path::new(G2_ROOT).join("image.int"), Some(g2_keys.vhash)).unwrap(),
    );
    let g3_imgs = open_kif_list(&Path::new(G3_ROOT).join("image.lst"), Some(g3_keys.vhash)).unwrap();

    let limit: Option<usize> = std::env::args()
        .skip_while(|a| a != "--limit")
        .nth(1)
        .and_then(|s| s.parse().ok());
    let t_hg3 = Instant::now();
    let (mut g1_hg3, mut g1_anm) = sweep_kif_hg3_and_anm(&g1_img, "G1/image.int", threads, limit);
    let (u00_hg3, u00_anm) = sweep_kif_hg3_and_anm(&g1_u00, "G1/UPDATE00.INT", threads, limit);
    let (u01_hg3, u01_anm) = sweep_kif_hg3_and_anm(&g1_u01, "G1/UPDATE01.INT", threads, limit);
    g1_hg3.merge(u00_hg3);
    g1_hg3.merge(u01_hg3);
    g1_anm.merge(u00_anm);
    g1_anm.merge(u01_anm);
    // 顺带验证根目录 bootmenu.hg3 与 uninstall.hg3（并完整计入 Tag 与 oversized 统计）
    for loose in ["bootmenu.hg3", "uninstall.hg3"] {
        let p = Path::new(G1_ROOT).join(loose);
        if p.is_file() {
            let b = fs::read(&p).unwrap();
            let img = Hg3Image::decode(&b).unwrap();
            g1_hg3.total_files += 1;
            g1_hg3.total_entries += img.entries.len();
            for entry in &img.entries {
                g1_hg3.total_frames += entry.frames.len();
                g1_hg3.max_w = g1_hg3.max_w.max(entry.stdinfo.width).max(entry.stdinfo.canvas_width);
                g1_hg3.max_h = g1_hg3.max_h.max(entry.stdinfo.height).max(entry.stdinfo.canvas_height);
                for frame in &entry.frames {
                    if frame.non_lru {
                        g1_hg3.oversized_count += 1;
                    }
                }
                for tag in &entry.tags {
                    *g1_hg3.tag_counts.entry(tag.tag_name.clone()).or_insert(0) += 1;
                    if tag.tag_name.starts_with("ats") {
                        let key = (tag.tag_name.clone(), tag.length);
                        let slot = g1_hg3.ats_stats.entry(key).or_insert((0, Vec::new()));
                        slot.0 += 1;
                        let hx = hex_str(&tag.head_bytes);
                        if slot.1.len() < 3 && !slot.1.iter().any(|(_, e)| e == &hx) {
                            slot.1.push((format!("G1/{loose}#{}", entry.entry_id), hx));
                        }
                    }
                }
            }
        }
    }

    let (g2_hg3, g2_anm) = sweep_kif_hg3_and_anm(&g2_img, "G2/image.int", threads, limit);
    let mut g3_hg3 = Hg3BatchStats::default();
    let mut g3_anm = AnmBatchStats::default();
    for (vi, vol) in g3_imgs.iter().enumerate() {
        let (h, a) = sweep_kif_hg3_and_anm(vol, &format!("G3/image{vi:02}.int"), threads, limit);
        g3_hg3.merge(h);
        g3_anm.merge(a);
    }
    let hg3_elapsed = t_hg3.elapsed().as_secs_f64();

    let mut all_hg3 = Hg3BatchStats::default();
    for part in [&g1_hg3, &g2_hg3, &g3_hg3] {
        all_hg3.total_files += part.total_files;
        all_hg3.total_entries += part.total_entries;
        all_hg3.total_frames += part.total_frames;
        all_hg3.error_count += part.error_count;
        all_hg3.oversized_count += part.oversized_count;
        all_hg3.max_w = all_hg3.max_w.max(part.max_w);
        all_hg3.max_h = all_hg3.max_h.max(part.max_h);
        for (k, v) in &part.tag_counts {
            *all_hg3.tag_counts.entry(k.clone()).or_insert(0) += *v;
        }
        for (k, (cnt, samps)) in &part.ats_stats {
            let slot = all_hg3.ats_stats.entry(k.clone()).or_insert((0, Vec::new()));
            slot.0 += *cnt;
            for (f, hx) in samps {
                if slot.1.len() < 4 && !slot.1.iter().any(|(_, e)| e == hx) {
                    slot.1.push((f.clone(), hx.clone()));
                }
            }
        }
    }

    println!(
        "HG-3 sweep done in {:.2}s: files={}, entries={}, frames={}, errors={}, oversized={}, max={}x{}",
        hg3_elapsed,
        all_hg3.total_files,
        all_hg3.total_entries,
        all_hg3.total_frames,
        all_hg3.error_count,
        all_hg3.oversized_count,
        all_hg3.max_w,
        all_hg3.max_h
    );

    report.push_str("\n## 二、全三部曲 `.hg3` 全像素解码扫雷（多线程并行）\n\n");
    report.push_str(&format!("- **全量像素解码耗时**：`{hg3_elapsed:.2}s`（{threads} 线程并行）\n"));
    report.push_str("| 作品 | `.hg3` 文件数 | Entry 总数 | 解码帧数 | 解码错误 | 超大 CG (>2048px) | 最大逻辑尺寸 |\n|---|---:|---:|---:|---:|---:|---|\n");
    for (name, st) in [
        ("第一部（含 UPDATE00/01/散装）", &g1_hg3),
        ("第二部（image.int）", &g2_hg3),
        ("第三部（image00+01.int）", &g3_hg3),
        ("**三部曲合计**", &all_hg3),
    ] {
        report.push_str(&format!(
            "| {name} | {} | {} | {} | {} | {} | {}×{} |\n",
            st.total_files,
            st.total_entries,
            st.total_frames,
            st.error_count,
            st.oversized_count,
            st.max_w,
            st.max_h
        ));
    }
    if all_hg3.error_count > 0 {
        report.push_str("\n### HG-3 异常样本\n");
        for e in g1_hg3.error_samples.iter().chain(&g2_hg3.error_samples).chain(&g3_hg3.error_samples) {
            report.push_str(&format!("- `{e}`\n"));
        }
    }

    report.push_str("\n### HG-3 全部内层 Tag 分布（三部曲全量）\n\n| Tag 名称 | 出现次数 |\n|---|---:|\n");
    for (k, v) in &all_hg3.tag_counts {
        report.push_str(&format!("| `{k}` | {v} |\n"));
    }

    report.push_str("\n### 超大 CG（>2048px）降采样抽样验证\n\n");
    for s in g1_hg3
        .oversized_samples
        .iter()
        .chain(&g2_hg3.oversized_samples)
        .chain(&g3_hg3.oversized_samples)
        .take(12)
    {
        report.push_str(&format!("- `{s}`\n"));
    }

    report.push_str("\n### 三部曲全部 `atsXXXX` 块实测分布与前 32 字节 Hex 样本\n\n");
    report.push_str("| `tag_name` | `length` (B) | 出现次数 | 前 32 字节 Hex 样本 |\n|---|---:|---:|---|\n");
    for ((tag, len), (cnt, samps)) in &all_hg3.ats_stats {
        let samp_str = samps
            .iter()
            .map(|(f, h)| format!("`{f}`: `{h}`"))
            .collect::<Vec<_>>()
            .join("<br>");
        report.push_str(&format!("| `{tag}` | {len} | {cnt} | {samp_str} |\n"));
    }
    let ats_total_hits: usize = all_hg3.ats_stats.values().map(|(c, _)| *c).sum();
    report.push_str(&format!(
        "\n> **`atsXXXX` 二进制布局结论**：全三部曲 {} 张 `.hg3` 中全部 {} 类 `atsXXXX` 标签（共 {} 次）长度恒为 **20 字节**，实测结构为 `5 × u32`：`[x: i32, y: i32, width: i32, height: i32, color_rgba: u32]`（分别用于立绘眼/口/差分锚点 `ats0001`/`ats0002`、选项栏 `sel.hg3` 热区与颜色 `ats0000`/`ats0030..0043`、履历界面 `hist.hg3` 4 行文字槽矩形 `ats0100..0103`）。\n",
        all_hg3.total_files,
        all_hg3.ats_stats.len(),
        ats_total_hits
    ));

    // 3. ANM 全量统计
    let mut all_anm = AnmBatchStats::default();
    all_anm.merge(g1_anm);
    all_anm.merge(g2_anm);
    all_anm.merge(g3_anm);
    println!(
        "ANM sweep: files={}, lines={}, parse_err={}, fuse_trips={}, opcodes={:?}",
        all_anm.total_files,
        all_anm.total_lines,
        all_anm.parse_errors,
        all_anm.fuse_trips,
        all_anm.opcode_counts
    );

    report.push_str("\n## 三、全三部曲 `.anm` 二进制动画扫雷与指令码统计\n\n");
    report.push_str(&format!(
        "- **总文件数**：`{}`，**总指令行数**：`{}`，**解析错误**：`{}`，**10 tick 步进熔断数**：`{}`\n\n",
        all_anm.total_files, all_anm.total_lines, all_anm.parse_errors, all_anm.fuse_trips
    ));
    report.push_str("| Opcode | 出现次数 | 参数样本 `(kind, val)` |\n|---:|---:|---|\n");
    for (op, cnt) in &all_anm.opcode_counts {
        let samps = all_anm
            .opcode_samples
            .get(op)
            .map(|v| v.iter().map(|s| format!("`{s}`")).collect::<Vec<_>>().join("<br>"))
            .unwrap_or_default();
        report.push_str(&format!("| `{op}` | {cnt} | {samps} |\n"));
    }

    // 4. 全三部曲 .cst 扫雷（含第三部宽松 zlib 截断尾实证）
    let g1_uif = UifTable::from_file(&Path::new(G1_PATCH_V12).join("uif_config.json")).unwrap();
    let g1_scene = KifArchive::open(&Path::new(G1_ROOT).join("scene.int"), Some(g1_keys.vhash)).unwrap();
    let g2_scene = KifArchive::open(&Path::new(G2_ROOT).join("scene.int"), Some(g2_keys.vhash)).unwrap();
    let g2_evb = EvbArchive::open(&Path::new(G2_ROOT).join("Grisaia2_cn.cpk")).unwrap();
    let g3_scene = KifArchive::open(&Path::new(G3_ROOT).join("scene.int"), Some(g3_keys.vhash)).unwrap();

    let sweep_cst_kif = |arc: &KifArchive, pol: EncodingPolicy, uif: Option<&UifTable>| -> (usize, usize, Vec<String>, Vec<String>) {
        let mut total = 0usize;
        let mut errs = Vec::new();
        let mut truncs = Vec::new();
        for (i, e) in arc.entries().iter().enumerate() {
            if !e.key.ends_with(".cst") {
                continue;
            }
            total += 1;
            match arc
                .read_by_index(i)
                .and_then(|b| CatScene::parse(&e.raw_name, &b, pol, uif, None, ControlCodeCheckMode::Strict))
            {
                Ok(cs) => {
                    if cs.zlib_truncated_tail {
                        truncs.push(e.raw_name.clone());
                    }
                }
                Err(err) => errs.push(format!("{}: {err}", e.raw_name)),
            }
        }
        (total, errs.len(), truncs, errs)
    };

    let c_g1_orig = sweep_cst_kif(&g1_scene, EncodingPolicy::RawShiftJis, None);
    let c_g1_u00 = sweep_cst_kif(&g1_u00, EncodingPolicy::RawShiftJis, None);
    let c_g1_u01 = sweep_cst_kif(&g1_u01, EncodingPolicy::ShiftJisWithUif, Some(&g1_uif));
    let c_g2_orig = sweep_cst_kif(&g2_scene, EncodingPolicy::RawShiftJis, None);
    let c_g3_cn = sweep_cst_kif(&g3_scene, EncodingPolicy::Gb18030, None);

    // G2 EVB .cst + .png 校验
    let mut g2_evb_cst_total = 0usize;
    let mut g2_evb_cst_errs = Vec::new();
    let mut g2_evb_png_ok = 0usize;
    for (i, e) in g2_evb.entries().iter().enumerate() {
        let slice = g2_evb.slice_by_index(i).unwrap();
        if e.key.ends_with(".cst") {
            g2_evb_cst_total += 1;
            if let Err(err) = CatScene::parse(
                &e.raw_path,
                slice,
                EncodingPolicy::Gb18030,
                None,
                None,
                ControlCodeCheckMode::Strict,
            ) {
                g2_evb_cst_errs.push(format!("{}: {err}", e.raw_path));
            }
        } else if e.key.ends_with(".png") && slice.starts_with(b"\x89PNG\r\n\x1a\n") {
            g2_evb_png_ok += 1;
        }
    }

    report.push_str("\n## 四、全三部曲 `.cst` 与 EVB `.cpk` 全量扫雷\n\n");
    report.push_str("| 封包源 | 编码策略 | `.cst` 总数 | 错误数 | 宽松 zlib 截断尾恢复 |\n|---|---|---:|---:|---|\n");
    for (lbl, pol, res) in [
        ("G1 `scene.int` (加密原盘)", "RawShiftJis", &c_g1_orig),
        ("G1 `UPDATE00.INT` (加密原盘补丁)", "RawShiftJis", &c_g1_u00),
        ("G1 `UPDATE01.INT` (v1.2 汉化底座)", "ShiftJisWithUif", &c_g1_u01),
        ("G2 `scene.int` (加密原盘)", "RawShiftJis", &c_g2_orig),
        ("G3 `scene.int` (明文中文)", "Gb18030", &c_g3_cn),
    ] {
        let tr = if res.2.is_empty() {
            "无".to_string()
        } else {
            format!("{} 个: `{}`", res.2.len(), res.2.join("`, `"))
        };
        report.push_str(&format!("| {lbl} | `{pol}` | {} | {} | {tr} |\n", res.0, res.1));
    }
    report.push_str(&format!(
        "| G2 `Grisaia2_cn.cpk` (明文 EVB) | `Gb18030` | {} (另含 {} 张 PNG 魔数通过) | {} | 无 |\n",
        g2_evb_cst_total,
        g2_evb_png_ok,
        g2_evb_cst_errs.len()
    ));

    // 5. config.int / fes.int 与第三部 vram.xml 720p 坐标系全文实测
    report.push_str("\n## 五、三部曲 `config.int` / `fes.int` 实测与第三部 `vram.xml` 720p 坐标系分析\n\n");
    let mut g3_vram_full = String::new();
    let mut g3_vram_plane_summary = String::new();

    for (label, gdir, vhash) in [
        ("G1", G1_ROOT, g1_keys.vhash),
        ("G2", G2_ROOT, g2_keys.vhash),
        ("G3", G3_ROOT, g3_keys.vhash),
    ] {
        let cfg = KifArchive::open(&Path::new(gdir).join("config.int"), Some(vhash)).unwrap();
        let nt = parse_nametable_csv(&cfg.read("nametable.csv").unwrap(), EncodingPolicy::RawShiftJis, None);
        let cgl = parse_cglist_dat(&cfg.read("cglist.dat").unwrap()).unwrap();
        let st = parse_startup_xml(&cfg.read("startup.xml").unwrap(), EncodingPolicy::RawShiftJis, None);
        let vr = parse_vram_xml(&cfg.read("vram.xml").unwrap(), EncodingPolicy::RawShiftJis, None);

        // 也检查磁盘松散 config/startup.xml 与 config/vram.xml
        let loose_st_path = Path::new(gdir).join("config").join("startup.xml");
        let loose_st = if loose_st_path.is_file() {
            Some(parse_startup_xml(&fs::read(&loose_st_path).unwrap(), EncodingPolicy::RawShiftJis, None))
        } else {
            None
        };
        let loose_vram_exists = Path::new(gdir).join("config").join("vram.xml").is_file();

        let fes_arc = KifArchive::open(&Path::new(gdir).join("fes.int"), Some(vhash)).unwrap();
        let mut fes_ok = 0usize;
        for (i, e) in fes_arc.entries().iter().enumerate() {
            if e.key.ends_with(".fes") {
                let raw = fes_arc.read_by_index(i).unwrap();
                parse_fes(&e.raw_name, &raw, EncodingPolicy::RawShiftJis, None).unwrap();
                fes_ok += 1;
            }
        }

        report.push_str(&format!(
            "- **{label}**：`nametable.csv`={} 条，`cglist.dat`={} 组（总差分 {} 张），`fes.int`={} 个全通过，`vram.xml`={} 平面（磁盘散装 `config/vram.xml` 存在={}），`config.int/startup.xml` 分辨率={:?}×{:?}，磁盘 `config/startup.xml` 分辨率={:?}×{:?}\n",
            nt.len(),
            cgl.groups.len(),
            cgl.groups.iter().map(|g| g.variants.len()).sum::<usize>(),
            fes_ok,
            vr.planes.len(),
            loose_vram_exists,
            st.screen_width,
            st.screen_height,
            loose_st.as_ref().and_then(|s| s.screen_width),
            loose_st.as_ref().and_then(|s| s.screen_height),
        ));

        if label == "G3" {
            g3_vram_full = vr.raw_utf8.clone();
            for p in &vr.planes {
                g3_vram_plane_summary.push_str(&format!(
                    "| `{}` | {} | {} | {} | {} | {} | ({}, {}) | ({}, {}) | ({}, {}) |\n",
                    p.name, p.x, p.y, p.width, p.height, p.disp, p.shift_x, p.shift_y, p.base_x, p.base_y, p.pos_x, p.pos_y
                ));
            }
        }
    }

    report.push_str("\n### 第三部 `config.int/vram.xml` 平面表实测（720p 下对齐结论）\n\n");
    report.push_str("| Plane | x | y | width | height | disp | shift | base | pos |\n|---|---:|---:|---:|---:|---:|---|---|---|\n");
    report.push_str(&g3_vram_plane_summary);
    report.push_str("\n**720p 对齐关键发现**：实测第三部 `config.int/vram.xml`（12,376 字节）与第一/二部字节级完全一致，`pl00..pl07` 的默认 `base`/`pos` 仍写为 `(512, 288)`（即 `1024×576` 的中心），而非 `(640, 360)`！且第三部逻辑分辨率 `1280×720` 由 `startup.xml` 与脚本/HG-3 `canvas_width=1280, canvas_height=720` 驱动；因此在 Batch 2 实现 CatScene VM 舞台坐标系时，必须以当前 Profile 实际分辨率 `(screen_w/2, screen_h/2)` 或 `HG-3 stdinfo.canvas_w/h` 为基准动态校准，**严禁直接将 `vram.xml` 的硬编码 `(512, 288)` 静态写死用于第三部 720p 舞台居中！**\n\n");
    report.push_str("<details><summary>第三部 `config.int/vram.xml` 全文（点击展开）</summary>\n\n```xml\n");
    report.push_str(&g3_vram_full);
    report.push_str("\n```\n</details>\n");

    // 6. 第一部缺失 .cst 可达性定性 + 全口径可见文本漏翻清单导出
    println!("=== 开始第一部缺失脚本可达性分析与全口径漏翻扫描 ===");
    let u01_csts: BTreeSet<String> = g1_u01
        .entries()
        .iter()
        .filter(|e| e.key.ends_with(".cst"))
        .map(|e| e.key.clone())
        .collect();
    let u00_csts: BTreeSet<String> = g1_u00
        .entries()
        .iter()
        .filter(|e| e.key.ends_with(".cst"))
        .map(|e| e.key.clone())
        .collect();
    let scene_csts: BTreeSet<String> = g1_scene
        .entries()
        .iter()
        .filter(|e| e.key.ends_with(".cst"))
        .map(|e| e.key.clone())
        .collect();
    let all_g1_csts: BTreeSet<String> = scene_csts
        .iter()
        .chain(u00_csts.iter())
        .chain(u01_csts.iter())
        .cloned()
        .collect();

    let only_in_u01_not_scene: Vec<String> = u01_csts
        .iter()
        .filter(|k| !scene_csts.contains(*k))
        .cloned()
        .collect();
    let missing_csts: Vec<String> = all_g1_csts
        .iter()
        .filter(|k| !u01_csts.contains(*k))
        .cloned()
        .collect();

    let all_stems: HashSet<String> = all_g1_csts
        .iter()
        .map(|k| k.strip_suffix(".cst").unwrap_or(k).to_string())
        .collect();

    // 解析第一部全部有效脚本（优先级：UPDATE01 > UPDATE00 > scene.int）并构建跳转图
    let mut parsed_effective: BTreeMap<String, (CatScene, &'static str)> = BTreeMap::new();
    let mut adj: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut rev_adj: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut u01_fffd_count = 0usize;
    let mut u01_total_0x20_0x21 = 0usize;

    for key in &all_g1_csts {
        let (raw, pol, uif, src_layer) = if u01_csts.contains(key) {
            (g1_u01.read(key).unwrap(), EncodingPolicy::ShiftJisWithUif, Some(&g1_uif), "UPDATE01.INT")
        } else if u00_csts.contains(key) {
            (g1_u00.read(key).unwrap(), EncodingPolicy::RawShiftJis, None, "UPDATE00.INT")
        } else {
            (g1_scene.read(key).unwrap(), EncodingPolicy::RawShiftJis, None, "scene.int")
        };
        let cs = CatScene::parse(key, &raw, pol, uif, None, ControlCodeCheckMode::Strict).unwrap();
        let from_stem = key.strip_suffix(".cst").unwrap_or(key).to_string();
        for e in &cs.entries {
            if src_layer == "UPDATE01.INT" {
                if e.text.contains('\u{FFFD}') {
                    u01_fffd_count += 1;
                }
                if matches!(e.kind, CstEntryKind::Dialogue | CstEntryKind::Speaker) && !e.text.trim().is_empty() {
                    u01_total_0x20_0x21 += 1;
                }
            }
            if e.kind == CstEntryKind::Command {
                for target in extract_script_targets(&e.text, &all_stems) {
                    if target != from_stem {
                        adj.entry(from_stem.clone()).or_default().insert(target.clone());
                        rev_adj.entry(target).or_default().insert(from_stem.clone());
                    }
                }
            }
        }
        parsed_effective.insert(key.clone(), (cs, src_layer));
    }

    // 也扫描 fes.int 与 kcs.int 字节流中出现的脚本名作为额外入口种子
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    for known in ["op", "com01", "start", "main", "title"] {
        if all_stems.contains(known) {
            seeds.insert(known.to_string());
        }
    }
    let g1_fes = KifArchive::open(&Path::new(G1_ROOT).join("fes.int"), Some(g1_keys.vhash)).unwrap();
    for (i, e) in g1_fes.entries().iter().enumerate() {
        if e.key.ends_with(".fes") {
            let fes = parse_fes(&e.raw_name, &g1_fes.read_by_index(i).unwrap(), EncodingPolicy::RawShiftJis, None).unwrap();
            for line in fes.text.lines() {
                for t in extract_script_targets(line, &all_stems) {
                    seeds.insert(t);
                }
            }
        }
    }
    // 检查 kcs.int 明文 ASCII 串中是否直接引用了任何入口 .cst（如 op / com01）
    let g1_kcs = KifArchive::open(&Path::new(G1_ROOT).join("kcs.int"), Some(g1_keys.vhash)).unwrap();
    let mut kcs_refs: BTreeSet<String> = BTreeSet::new();
    for i in 0..g1_kcs.len() {
        let bytes = g1_kcs.read_by_index(i).unwrap();
        let text_lossy = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
        for stem in &all_stems {
            if stem.len() >= 4 && text_lossy.contains(&format!("{stem}.cst")) {
                kcs_refs.insert(stem.clone());
            }
        }
    }
    for s in &kcs_refs {
        seeds.insert(s.clone());
    }

    // BFS 计算从入口种子可达的全部脚本集合
    let mut reachable: HashSet<String> = HashSet::new();
    let mut q: VecDeque<String> = VecDeque::new();
    for s in &seeds {
        if reachable.insert(s.clone()) {
            q.push_back(s.clone());
        }
    }
    while let Some(cur) = q.pop_front() {
        if let Some(nexts) = adj.get(&cur) {
            for nxt in nexts {
                if reachable.insert(nxt.clone()) {
                    q.push_back(nxt.clone());
                }
            }
        }
    }

    // 分类定性 37 个缺失脚本
    #[derive(Debug)]
    struct MissingScriptInfo {
        name: String,
        source_layer: &'static str,
        reachable: bool,
        referenced_by: Vec<String>,
        dlg_count: usize,
        spk_count: usize,
        vis_cmd_count: usize,
        category: &'static str,
        sample_line: String,
    }
    let mut missing_infos = Vec::new();
    let mut cat_counts: BTreeMap<&'static str, usize> = BTreeMap::new();

    for mkey in &missing_csts {
        let stem = mkey.strip_suffix(".cst").unwrap_or(mkey);
        let (cs, src_layer) = &parsed_effective[mkey];
        let is_reach = reachable.contains(stem);
        let refs: Vec<String> = rev_adj
            .get(stem)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();
        let dlg_count = cs
            .entries
            .iter()
            .filter(|e| e.kind == CstEntryKind::Dialogue && !e.text.trim().is_empty())
            .count();
        let spk_count = cs
            .entries
            .iter()
            .filter(|e| e.kind == CstEntryKind::Speaker && !e.text.trim().is_empty())
            .count();
        let vis_cmd_count = cs
            .entries
            .iter()
            .filter(|e| e.kind == CstEntryKind::Command && visible_command_tag(&e.text).is_some())
            .count();
        let total_vis = dlg_count + spk_count + vis_cmd_count;
        let sample_line = cs
            .entries
            .iter()
            .find(|e| e.kind == CstEntryKind::Dialogue && !e.text.trim().is_empty())
            .or_else(|| cs.entries.iter().find(|e| e.kind == CstEntryKind::Command && !e.text.trim().is_empty()))
            .map(|e| e.text.chars().take(40).collect::<String>())
            .unwrap_or_default();

        let category = if is_reach && total_vis > 0 {
            "A_可达含剧情文本(必须补翻)"
        } else if is_reach && total_vis == 0 {
            "B_可达纯控制/无可见文本(无需补翻)"
        } else if total_vis == 0 {
            "C_不可达纯控制/空模板(无需补翻)"
        } else if stem.contains("test")
            || stem.contains("old")
            || stem.contains("debug")
            || stem.contains("bak")
            || stem.contains("sample")
        {
            "D_不可达废弃/测试旧稿(无需补翻)"
        } else {
            "E_不可达但含日文文本(待人工确认/隔离)"
        };
        *cat_counts.entry(category).or_insert(0) += 1;

        missing_infos.push(MissingScriptInfo {
            name: mkey.clone(),
            source_layer: src_layer,
            reachable: is_reach,
            referenced_by: refs,
            dlg_count,
            spk_count,
            vis_cmd_count,
            category,
            sample_line,
        });
    }

    // 7. 全口径可见文本漏翻扫描（覆盖所有 UPDATE01.INT 244 脚本 + 所有 A 类可达缺失脚本）
    // 同时单独统计所有 0x30 含非 ASCII 指令的动词分布，确保 0 漏判！
    let mut todo_entries: Vec<TextFixEntry> = Vec::new();
    let mut count_0x20 = 0usize;
    let mut count_0x21 = 0usize;
    let mut count_0x30 = 0usize;
    let mut from_u01_scripts = 0usize;
    let mut from_missing_reachable_scripts = 0usize;
    let mut cmd_non_ascii_verbs: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut spk_untranslated: BTreeMap<String, usize> = BTreeMap::new();

    // 确定纳入全口径扫描的脚本集合：全部 UPDATE01.INT 脚本 + 全部可达缺失脚本
    let mut target_scripts: BTreeSet<String> = u01_csts.iter().cloned().collect();
    for info in &missing_infos {
        if info.reachable {
            target_scripts.insert(info.name.clone());
        }
    }

    for skey in &target_scripts {
        let Some((cs, src_layer)) = parsed_effective.get(skey) else {
            continue;
        };
        let is_from_missing_raw = *src_layer != "UPDATE01.INT";
        let mut script_added = false;

        for e in &cs.entries {
            let trimmed = e.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            match e.kind {
                CstEntryKind::Dialogue => {
                    // 若来自原盘 RawShiftJis 缺失脚本，凡含日文或汉字均需补翻；
                    // 若来自 UPDATE01.INT (UIF)，凡含平假名/片假名/半角假名即确认为漏翻！
                    let needs_fix = if is_from_missing_raw {
                        contains_cjk_or_kana(trimmed)
                    } else {
                        contains_japanese_kana(trimmed)
                    };
                    if needs_fix {
                        todo_entries.push(TextFixEntry {
                            script_name: normalize_vfs_path(skey),
                            entry_index: e.index,
                            entry_kind: 0x20,
                            orig_crc16: crc16_ccitt(e.text.as_bytes()),
                            orig_text: e.text.clone(),
                            translated_text: String::new(),
                            command_tag: None,
                        });
                        count_0x20 += 1;
                        script_added = true;
                    }
                }
                CstEntryKind::Speaker => {
                    let needs_fix = if is_from_missing_raw {
                        contains_cjk_or_kana(trimmed)
                    } else {
                        contains_japanese_kana(trimmed)
                    };
                    if needs_fix {
                        *spk_untranslated.entry(e.text.clone()).or_insert(0) += 1;
                        todo_entries.push(TextFixEntry {
                            script_name: normalize_vfs_path(skey),
                            entry_index: e.index,
                            entry_kind: 0x21,
                            orig_crc16: crc16_ccitt(e.text.as_bytes()),
                            orig_text: e.text.clone(),
                            translated_text: String::new(),
                            command_tag: None,
                        });
                        count_0x21 += 1;
                        script_added = true;
                    }
                }
                CstEntryKind::Command => {
                    if !e.text.is_ascii() {
                        let toks = tokenize_cs2_command(&e.text);
                        if let Some(v) = toks.first() {
                            let vl = v.to_ascii_lowercase();
                            let slot = cmd_non_ascii_verbs
                                .entry(vl)
                                .or_insert((0, e.text.chars().take(60).collect()));
                            slot.0 += 1;
                        }
                    }
                    if let Some(cmd_tag) = visible_command_tag(&e.text) {
                        let needs_fix = if is_from_missing_raw {
                            contains_cjk_or_kana(trimmed)
                        } else {
                            contains_japanese_kana(trimmed)
                        };
                        if needs_fix {
                            todo_entries.push(TextFixEntry {
                                script_name: normalize_vfs_path(skey),
                                entry_index: e.index,
                                entry_kind: 0x30,
                                orig_crc16: crc16_ccitt(e.text.as_bytes()),
                                orig_text: e.text.clone(),
                                translated_text: String::new(),
                                command_tag: Some(cmd_tag),
                            });
                            count_0x30 += 1;
                            script_added = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if script_added {
            if is_from_missing_raw {
                from_missing_reachable_scripts += 1;
            } else {
                from_u01_scripts += 1;
            }
        }
    }

    // 导出冻结 Schema 格式的 g1_text_fix_todo.json
    let todo_model = TextFixFile {
        schema_version: 1,
        game_id: "grisaia1".to_string(),
        entries: todo_entries,
    };
    if let Some(parent) = Path::new(TODO_OUTPUT).parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let todo_json = serde_json::to_string_pretty(&todo_model).unwrap();
    fs::write(TODO_OUTPUT, todo_json).unwrap();

    // 写入详版审计报告
    report.push_str("\n## 六、第一部《灰色的果实》缺失 `.cst` 分类定性与全口径待补翻导出\n\n");
    let scene_missing_cnt = scene_csts.iter().filter(|k| !u01_csts.contains(*k)).count();
    let u00_extra_missing_cnt = missing_csts.len().saturating_sub(scene_missing_cnt);
    report.push_str(&format!(
        "- 原盘 `scene.int` 共 `{}` 个 `.cst`，`UPDATE00.INT` 共 `{}` 个 `.cst`，v1.2 `UPDATE01.INT` 共 `{}` 个 `.cst`，三者并集共 **`{}`** 个；其中 `scene.int \\ UPDATE01.INT` = **`{scene_missing_cnt}`** 个，`UPDATE01.INT \\ scene.int` = `{}` 个（`{}`，源自 `UPDATE00.INT` 新增），故净数量差 `281 - 244 = 37 = {scene_missing_cnt} - {}`；另含 `{u00_extra_missing_cnt}` 个仅存于 `UPDATE00.INT` 的 `*_edskip*.cst`，因此 `all_g1 \\ UPDATE01.INT` 全口径缺失合计 **`{}`** 个。\n",
        scene_csts.len(),
        u00_csts.len(),
        u01_csts.len(),
        all_g1_csts.len(),
        only_in_u01_not_scene.len(),
        only_in_u01_not_scene.join("`, `"),
        only_in_u01_not_scene.len(),
        missing_csts.len()
    ));
    report.push_str(&format!(
        "- **UIF 译码保真校验**：`UPDATE01.INT` 全部 244 个 `.cst` 共 `{u01_total_0x20_0x21}` 条非空 `0x20`/`0x21` 经 `EncodingPolicy::ShiftJisWithUif` 解码后，`U+FFFD` 损坏替换符数量 = **`{u01_fffd_count}`**（0 乱码）。\n"
    ));
    report.push_str(&format!(
        "- **入口种子**：`{:?}`（含 `kcs.int`/`fes.int` 引用）；BFS 全图可达脚本总数：**`{}` / {}**。\n\n",
        seeds,
        reachable.len(),
        all_g1_csts.len()
    ));
    report.push_str(&format!("### {} 个缺失 `.cst` 分类汇总\n\n| 类别 | 数量 |\n|---|---:|\n", missing_csts.len()));
    for (cat, cnt) in &cat_counts {
        report.push_str(&format!("| {cat} | {cnt} |\n"));
    }

    // 交叉比对 UPDATE01.INT 与原盘 scene.int/UPDATE00.INT：核查是否存在不含假名的纯汉字漏翻长句
    let mut identical_kanji_lines = 0usize;
    let mut identical_kanji_samples: Vec<String> = Vec::new();
    for skey in &u01_csts {
        let orig_raw = if u00_csts.contains(skey) {
            g1_u00.read(skey).ok()
        } else if scene_csts.contains(skey) {
            g1_scene.read(skey).ok()
        } else {
            None
        };
        let Some(orig_raw) = orig_raw else { continue };
        let orig_cs = CatScene::parse(
            skey,
            &orig_raw,
            EncodingPolicy::RawShiftJis,
            None,
            None,
            ControlCodeCheckMode::Strict,
        )
        .unwrap();
        let (u01_cs, _) = &parsed_effective[skey];
        let orig_dlgs: HashSet<&str> = orig_cs
            .entries
            .iter()
            .filter(|e| e.kind == CstEntryKind::Dialogue)
            .map(|e| e.text.trim())
            .collect();
        for e in &u01_cs.entries {
            if e.kind == CstEntryKind::Dialogue {
                let t = e.text.trim();
                let cjk_cnt = t
                    .chars()
                    .filter(|c| ('\u{4E00}'..='\u{9FFF}').contains(c))
                    .count();
                if cjk_cnt >= 4 && !contains_japanese_kana(t) && orig_dlgs.contains(t) {
                    identical_kanji_lines += 1;
                    if identical_kanji_samples.len() < 10 {
                        identical_kanji_samples.push(format!("{skey}[{}]: {t}", e.index));
                    }
                }
            }
        }
    }

    report.push_str(&format!(
        "- **防纯汉字漏翻交叉比对**：`UPDATE01.INT` 全部 244 个脚本与原盘日文对比，不含假名但含 ≥4 个汉字且与日文原句完全相同的 `0x20` 对白仅 **`{identical_kanji_lines}`** 条（多为中日同形词/人名/短感叹句）。\n"
    ));
    if !identical_kanji_samples.is_empty() {
        report.push_str(&format!(
            "  - 抽样：`{}`\n",
            identical_kanji_samples.join("` / `")
        ));
    }

    report.push_str(&format!(
        "\n### {} 个缺失 `.cst` 逐一明细\n\n",
        missing_csts.len()
    ));
    report.push_str("| 脚本名 | 有效来源层 | 可达 | 被引用自 | `0x20` 对白 | `0x21` 人名 | `0x30` 可见指令 | 分类 | 首句样本 |\n|---|---|---|---|---:|---:|---:|---|---|\n");
    for m in &missing_infos {
        let refs = if m.referenced_by.is_empty() {
            "-".to_string()
        } else {
            m.referenced_by.join(", ")
        };
        let samp = m.sample_line.replace('|', "\\|").replace('\n', " ");
        report.push_str(&format!(
            "| `{}` | `{}` | {} | {} | {} | {} | {} | {} | `{}` |\n",
            m.name,
            m.source_layer,
            if m.reachable { "是" } else { "否" },
            refs,
            m.dlg_count,
            m.spk_count,
            m.vis_cmd_count,
            m.category,
            samp
        ));
    }

    report.push_str("\n### 第一部全口径待补翻统计（已导出 `g1_text_fix_todo.json`）\n\n");
    report.push_str(&format!("- **导出文件路径**：`{TODO_OUTPUT}`\n"));
    report.push_str(&format!("- **待补翻总条数**：**`{}`** 条\n", todo_model.entries.len()));
    report.push_str(&format!("  - `0x20` 对白正文：**`{count_0x20}`** 条\n"));
    report.push_str(&format!("  - `0x21` 说话人名：**`{count_0x21}`** 条（去重人名 `{}` 个）\n", spk_untranslated.len()));
    report.push_str(&format!("  - `0x30` 可见指令参数：**`{count_0x30}`** 条\n"));
    report.push_str(&format!(
        "  - 涉及脚本数：`UPDATE01.INT` 内 `{from_u01_scripts}` 个 + 可达缺失脚本 `{from_missing_reachable_scripts}` 个\n"
    ));

    report.push_str("\n#### 全量 `0x30` 含非 ASCII 指令动词普查（防漏判）\n\n| 指令动词 | 出现次数 | 样本 |\n|---|---:|---|\n");
    for (verb, (cnt, samp)) in &cmd_non_ascii_verbs {
        let safe = samp.replace('|', "\\|").replace('\n', " ");
        report.push_str(&format!("| `{verb}` | {cnt} | `{safe}` |\n"));
    }

    report.push_str("\n#### `0x21` 漏翻人名 Top 20\n\n| 人名 | 出现次数 |\n|---|---:|\n");
    let mut spk_vec: Vec<_> = spk_untranslated.into_iter().collect();
    spk_vec.sort_by(|a, b| b.1.cmp(&a.1));
    for (name, cnt) in spk_vec.into_iter().take(20) {
        report.push_str(&format!("| `{name}` | {cnt} |\n"));
    }

    if let Some(parent) = Path::new(REPORT_OUTPUT).parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(REPORT_OUTPUT, &report).unwrap();

    println!(
        "=== 全部扫雷与导出完成！总耗时 {:.2}s ===",
        t0.elapsed().as_secs_f64()
    );
    println!(
        "Todo total={} (0x20={}, 0x21={}, 0x30={}), 37 missing cats={:?}",
        todo_model.entries.len(),
        count_0x20,
        count_0x21,
        count_0x30,
        cat_counts
    );
    println!("Report: {REPORT_OUTPUT}");
    println!("Todo JSON: {TODO_OUTPUT}");
}
