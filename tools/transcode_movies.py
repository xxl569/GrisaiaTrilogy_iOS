#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
灰色三部曲通用过场视频离线并行转码工具（KIF movie.int 解包 -> Ogg Theora/Vorbis .ogv）。

特性：
1. 支持三部曲任意加密/明文 `movie.int`（通过内置 Rust `kif_extract` 高速解包，严格只读原盘）；
2. 多线程池并行 `ffmpeg` 转码，按作品自动套用 576p（G1/G2: 1024x576）或 720p（G3: 1280x720）iOS A11/A15 友好参数（libtheora -q:v 7 -g 60 + libvorbis -q:a 5 -ar 44100 -ac 2）；
3. 支持按预设对无声图层演出视频（如 G3 `blam001..005` 共 10 条）强制追加 `-an` 剥离音轨，防止占用 iOS CoreAudio 通道；
4. 单条转码完成即刻清理对应临时 `.mpg`，避免占用数 GB 临时磁盘空间；
5. 自动调用 `ffprobe` 逐条校验编码器、分辨率、帧率、音轨数、采样率、声道数与时长，并输出 JSON 清单。
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Any


PROJECT_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_KIF_EXTRACT = PROJECT_ROOT / "target" / "release" / "examples" / "kif_extract.exe"

G3_SILENT_LAYER_STEMS: frozenset[str] = frozenset(
    {
        "blam001_bl",
        "blam001_bs",
        "blam001_fl",
        "blam001_fs",
        "blam001_ml",
        "blam001_ms",
        "blam002",
        "blam003",
        "blam004",
        "blam005",
    }
)

GAME_DEFAULTS: dict[str, dict[str, Any]] = {
    "grisaia1": {
        "movie_int": Path(r"U:\anti\yz\raw_games\灰色的果实\movie.int"),
        "out_dir": Path(r"U:\anti\yz\temp\grisaia_byoa\grisaia1\movie"),
        "width": 1024,
        "height": 576,
        "silent_stems": frozenset(),
    },
    "grisaia2": {
        "movie_int": Path(r"U:\anti\yz\raw_games\灰色的迷宫\灰色的迷宫\movie.int"),
        "out_dir": Path(r"U:\anti\yz\temp\grisaia_byoa\grisaia2\movie"),
        "width": 1024,
        "height": 576,
        "silent_stems": frozenset(),
    },
    "grisaia3": {
        "movie_int": Path(r"U:\anti\yz\raw_games\灰色的乐园\movie.int"),
        "out_dir": Path(r"U:\anti\yz\raw_games\乐园\movie"),
        "width": 1280,
        "height": 720,
        "silent_stems": G3_SILENT_LAYER_STEMS,
    },
}


def ensure_kif_extract(exe_path: Path) -> Path:
    if exe_path.is_file():
        return exe_path
    env = os.environ.copy()
    cargo_bin = str(Path.home() / ".cargo" / "bin")
    if cargo_bin not in env.get("PATH", ""):
        env["PATH"] = f"{env.get('PATH', '')};{cargo_bin}"
    cmd = [
        "cargo",
        "build",
        "--release",
        "-p",
        "cs2_core",
        "--example",
        "kif_extract",
        "--quiet",
    ]
    subprocess.run(cmd, cwd=str(PROJECT_ROOT), env=env, check=True)
    if not exe_path.is_file():
        raise RuntimeError(f"构建 kif_extract 失败，未找到: {exe_path}")
    return exe_path


def list_mpg_entries(kif_exe: Path, movie_int: Path, game: str, vcode2: str | None) -> list[tuple[str, int]]:
    cmd = [str(kif_exe), "list", "--archive", str(movie_int), "--ext", ".mpg"]
    if vcode2:
        cmd += ["--vcode2", vcode2]
    else:
        cmd += ["--game", game]
    res = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", check=True)
    entries: list[tuple[str, int]] = []
    for line in res.stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        parts = line.split("\t")
        if len(parts) >= 2:
            entries.append((parts[0], int(parts[1])))
    return entries


def probe_ogv(ogv_path: Path) -> dict[str, Any]:
    cmd = [
        "ffprobe",
        "-v",
        "error",
        "-show_entries",
        "format=duration,size:stream=codec_type,codec_name,width,height,pix_fmt,r_frame_rate,avg_frame_rate,sample_rate,channels",
        "-of",
        "json",
        str(ogv_path),
    ]
    res = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", check=True)
    data = json.loads(res.stdout)
    fmt = data.get("format", {})
    streams = data.get("streams", [])
    v_streams = [s for s in streams if s.get("codec_type") == "video"]
    a_streams = [s for s in streams if s.get("codec_type") == "audio"]
    v_stream = v_streams[0] if v_streams else {}
    a_stream = a_streams[0] if a_streams else {}
    duration = float(fmt.get("duration", 0.0) or 0.0)
    size_bytes = int(fmt.get("size", ogv_path.stat().st_size))
    return {
        "file": ogv_path.name,
        "size_bytes": size_bytes,
        "duration_sec": round(duration, 3),
        "video_streams": len(v_streams),
        "audio_streams": len(a_streams),
        "video_codec": v_stream.get("codec_name", ""),
        "width": int(v_stream.get("width", 0) or 0),
        "height": int(v_stream.get("height", 0) or 0),
        "pix_fmt": v_stream.get("pix_fmt", ""),
        "r_frame_rate": v_stream.get("r_frame_rate", ""),
        "audio_codec": a_stream.get("codec_name", ""),
        "sample_rate": int(a_stream.get("sample_rate", 0) or 0),
        "channels": int(a_stream.get("channels", 0) or 0),
    }


def is_valid_ogv(
    info: dict[str, Any],
    expected_w: int,
    expected_h: int,
    expected_fps: int = 30,
    expect_audio: bool = True,
) -> bool:
    fps_ok = info.get("r_frame_rate") in (f"{expected_fps}/1", f"{expected_fps * 1000}/1000")
    video_ok = (
        info.get("video_streams") == 1
        and info.get("video_codec") == "theora"
        and info.get("width") == expected_w
        and info.get("height") == expected_h
        and info.get("pix_fmt") == "yuv420p"
        and fps_ok
        and float(info.get("duration_sec", 0.0)) > 0.5
    )
    if not video_ok:
        return False
    if expect_audio:
        return (
            info.get("audio_streams") == 1
            and info.get("audio_codec") == "vorbis"
            and info.get("sample_rate") == 44100
            and info.get("channels") == 2
        )
    return (
        info.get("audio_streams") == 0
        and info.get("audio_codec") == ""
        and info.get("sample_rate") == 0
        and info.get("channels") == 0
    )


def transcode_single(
    kif_exe: Path,
    movie_int: Path,
    game: str,
    vcode2: str | None,
    mpg_name: str,
    orig_size: int,
    temp_dir: Path,
    out_dir: Path,
    width: int,
    height: int,
    fps: int,
    force: bool,
    force_no_audio: bool = False,
) -> dict[str, Any]:
    stem = Path(mpg_name).stem.lower()
    out_ogv = out_dir / f"{stem}.ogv"
    expect_audio = not force_no_audio
    t0 = time.monotonic()

    if out_ogv.is_file() and not force:
        try:
            existing = probe_ogv(out_ogv)
            if is_valid_ogv(existing, width, height, fps, expect_audio=expect_audio):
                existing["source_mpg"] = mpg_name
                existing["source_bytes"] = orig_size
                existing["silent_no_audio"] = force_no_audio
                existing["status"] = "skipped_valid"
                existing["elapsed_sec"] = round(time.monotonic() - t0, 2)
                return existing
        except Exception:
            pass

    job_tmp = temp_dir / f"job_{stem}"
    job_tmp.mkdir(parents=True, exist_ok=True)
    tmp_mpg = job_tmp / mpg_name
    tmp_ogv = out_dir / f".{stem}.tmp.ogv"

    try:
        # 1. 解包单条 .mpg 至临时目录（严格只读原盘）
        ext_cmd = [
            str(kif_exe),
            "extract",
            "--archive",
            str(movie_int),
            "--out-dir",
            str(job_tmp),
            "--name",
            mpg_name,
        ]
        if vcode2:
            ext_cmd += ["--vcode2", vcode2]
        else:
            ext_cmd += ["--game", game]
        subprocess.run(ext_cmd, capture_output=True, text=True, encoding="utf-8", check=True)
        if not tmp_mpg.is_file():
            raise RuntimeError(f"解包未生成临时文件: {tmp_mpg}")

        # 2. 按锁定参数转码为 Ogg Theora(.ogv)；无声图层演出强制 -an 防占 iOS CoreAudio
        ff_cmd = [
            "ffmpeg",
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-threads",
            "2",
            "-i",
            str(tmp_mpg),
            "-vf",
            f"scale={width}:{height},fps={fps}",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "libtheora",
            "-q:v",
            "7",
            "-g",
            "60",
        ]
        if force_no_audio:
            ff_cmd.append("-an")
        else:
            ff_cmd += [
                "-c:a",
                "libvorbis",
                "-q:a",
                "5",
                "-ar",
                "44100",
                "-ac",
                "2",
            ]
        ff_cmd.append(str(tmp_ogv))
        subprocess.run(ff_cmd, capture_output=True, text=True, encoding="utf-8", check=True)
        os.replace(tmp_ogv, out_ogv)

        info = probe_ogv(out_ogv)
        if not is_valid_ogv(info, width, height, fps, expect_audio=expect_audio):
            raise RuntimeError(f"转码后 ffprobe 参数校验未通过: {info}")
        info["source_mpg"] = mpg_name
        info["source_bytes"] = orig_size
        info["silent_no_audio"] = force_no_audio
        info["status"] = "transcoded"
        info["elapsed_sec"] = round(time.monotonic() - t0, 2)
        return info
    finally:
        # 转完或失败均立刻清理临时 .mpg 与残留临时输出
        shutil.rmtree(job_tmp, ignore_errors=True)
        if tmp_ogv.exists():
            try:
                tmp_ogv.unlink()
            except OSError:
                pass


def main() -> int:
    parser = argparse.ArgumentParser(description="灰色三部曲 movie.int 离线并行转码为 .ogv 工具")
    parser.add_argument("--game", default="grisaia1", choices=["grisaia1", "grisaia2", "grisaia3"])
    parser.add_argument("--movie-int", type=Path, default=None, help="源 movie.int 路径（严格只读）")
    parser.add_argument("--vcode2", type=str, default=None, help="可选自定义 V_CODE2")
    parser.add_argument("--out-dir", type=Path, default=None, help="输出 .ogv 目录")
    parser.add_argument("--temp-dir", type=Path, default=Path(r"U:\anti\yz\temp\grisaia_mpg_tmp"))
    parser.add_argument("--width", type=int, default=None, help="目标宽（默认按作品预设：G1/G2=1024，G3=1280）")
    parser.add_argument("--height", type=int, default=None, help="目标高（默认按作品预设：G1/G2=576，G3=720）")
    parser.add_argument("--fps", type=int, default=30)
    parser.add_argument("--workers", type=int, default=min(6, max(2, (os.cpu_count() or 4) // 2)))
    parser.add_argument("--force", action="store_true", help="强制重新转码已存在的有效 .ogv")
    parser.add_argument("--manifest", type=Path, default=None, help="可选 JSON 验收清单输出路径")
    args = parser.parse_args()

    defaults = GAME_DEFAULTS[args.game]
    movie_int: Path = args.movie_int or defaults["movie_int"]
    out_dir: Path = args.out_dir or defaults["out_dir"]
    width: int = args.width if args.width is not None else int(defaults["width"])
    height: int = args.height if args.height is not None else int(defaults["height"])
    silent_stems: frozenset[str] = defaults.get("silent_stems", frozenset())
    if not movie_int.is_file():
        print(f"ERROR: 未找到 movie.int: {movie_int}", file=sys.stderr)
        return 1

    out_dir.mkdir(parents=True, exist_ok=True)
    args.temp_dir.mkdir(parents=True, exist_ok=True)

    kif_exe = ensure_kif_extract(DEFAULT_KIF_EXTRACT)
    entries = list_mpg_entries(kif_exe, movie_int, args.game, args.vcode2)
    if not entries:
        print(f"ERROR: {movie_int} 内无 .mpg 条目", file=sys.stderr)
        return 1

    silent_matched = sum(1 for name, _ in entries if Path(name).stem.lower() in silent_stems)
    print(
        f"[{args.game}] 共发现 {len(entries)} 条视频（{width}x{height}@{args.fps}fps，"
        f"其中 {silent_matched} 条强制 -an 无声图层 / {len(entries) - silent_matched} 条保留 Vorbis 音轨），"
        f"启动 {args.workers} 路并行转码 -> {out_dir}",
        flush=True,
    )
    t_all = time.monotonic()
    results: list[dict[str, Any]] = []
    errors: list[str] = []

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
        future_map = {
            pool.submit(
                transcode_single,
                kif_exe,
                movie_int,
                args.game,
                args.vcode2,
                name,
                size,
                args.temp_dir,
                out_dir,
                width,
                height,
                args.fps,
                args.force,
                Path(name).stem.lower() in silent_stems,
            ): name
            for name, size in entries
        }
        for fut in concurrent.futures.as_completed(future_map):
            name = future_map[fut]
            try:
                info = fut.result()
                results.append(info)
                audio_desc = (
                    f"{info['audio_codec']} {info['sample_rate']}Hz {info['channels']}ch"
                    if info["audio_streams"] > 0
                    else "no-audio(-an)"
                )
                print(
                    f"  OK {info['file']:18s} {info['duration_sec']:6.2f}s "
                    f"{info['width']}x{info['height']}@{info['r_frame_rate']} "
                    f"v={info['video_streams']} a={info['audio_streams']} {audio_desc:22s} "
                    f"{info['size_bytes'] / (1024*1024):5.2f}MB ({info['status']}, {info['elapsed_sec']}s)",
                    flush=True,
                )
            except Exception as exc:
                msg = f"{name}: {exc}"
                errors.append(msg)
                print(f"  FAIL {msg}", file=sys.stderr, flush=True)

    shutil.rmtree(args.temp_dir, ignore_errors=True)
    results.sort(key=lambda r: r["file"])
    total_src = sum(r["source_bytes"] for r in results)
    total_dst = sum(r["size_bytes"] for r in results)
    silent_ok = sum(1 for r in results if r.get("audio_streams") == 0)
    audio_ok = sum(1 for r in results if r.get("audio_streams") == 1)
    elapsed_all = round(time.monotonic() - t_all, 2)

    manifest = {
        "game": args.game,
        "movie_int": str(movie_int),
        "out_dir": str(out_dir),
        "target_width": width,
        "target_height": height,
        "target_fps": args.fps,
        "count_expected": len(entries),
        "count_ok": len(results),
        "count_failed": len(errors),
        "silent_count": silent_ok,
        "audio_count": audio_ok,
        "total_source_bytes": total_src,
        "total_ogv_bytes": total_dst,
        "compression_ratio": round(total_dst / total_src, 4) if total_src else 0.0,
        "elapsed_sec": elapsed_all,
        "videos": results,
        "errors": errors,
    }

    manifest_path = args.manifest or (Path(r"U:\anti\yz\temp") / f"movie_manifest_{args.game}.json")
    manifest_path.parent.mkdir(parents=True, exist_ok=True)
    manifest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")

    print(
        f"完成: {len(results)}/{len(entries)} 成功（无声 -an: {silent_ok}, 有声 Vorbis: {audio_ok}）, "
        f"失败 {len(errors)}, 体积 {total_src / (1024*1024):.1f}MB -> {total_dst / (1024*1024):.1f}MB, "
        f"耗时 {elapsed_all}s, 清单: {manifest_path}",
        flush=True,
    )
    return 0 if not errors and len(results) == len(entries) else 1


if __name__ == "__main__":
    raise SystemExit(main())
