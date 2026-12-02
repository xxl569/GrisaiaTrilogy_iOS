extends Node
class_name GameController
## 灰色三部曲表现层主控协调器（No Double State：全部剧情/变量/存档/偏好真相源唯一驻留 Cs2Runtime）。
##
## 职责：
## 1. 解析命令行直跳断点（--profile / --script / --skip-intro / --assets-dir / --patch-dir / --movie-dir / --save-dir）；
## 2. 启动流程编排（Logo -> 18 禁 -> Title 5 项 -> 主线剧情）；
## 3. 将 Cs2Runtime 返回的 Delta 分发给 StageLayer / AudioManager / HudLayer / ChoiceAndMovieLayer / ModalLayer；
## 4. 响应 iOS 生命周期（PAUSED / FOCUS_OUT 暂停音视频并落盘 global_state，RESUMED / FOCUS_IN 恢复，OS_MEMORY_WARNING 回收纹理）。

signal delta_applied(delta: Dictionary)
signal log_requested_signal

const DEFAULT_G1_ASSETS := "U:/anti/yz/raw_games/果实"
const DEFAULT_G2_ASSETS := "U:/anti/yz/raw_games/迷宫"
const DEFAULT_G2_RAW_ASSETS := "U:/anti/yz/raw_games/灰色的迷宫/灰色的迷宫"
const DEFAULT_G3_ASSETS := "U:/anti/yz/raw_games/乐园"
const DEFAULT_G3_RAW_ASSETS := "U:/anti/yz/raw_games/灰色的乐园"
const BYOA_CORE_ARCHIVES := [
	"image.int",
	"scene.int",
	"bgm.int",
	"se.int",
	"UPDATE00.INT",
	"UPDATE01.INT",
	"config.int",
	"fes.int",
]
const BYOA_G1_PCM_ARCHIVES := [
	"pcm_a.int",
	"pcm_c.int",
	"pcm_d.int",
	"pcm_e.int",
	"pcm_f.int",
	"pcm_g.int",
	"pcm_h.int",
	"pcm_i.int",
]
const BYOA_UIF_FILE := "uif_config.json"

const BYOA_G2_CORE_ARCHIVES := [
	"image.int",
	"scene.int",
	"bgm.int",
	"se.int",
	"config.int",
	"fes.int",
]
const BYOA_G2_PCM_ARCHIVES := [
	"pcm_a.int",
	"pcm_b.int",
	"pcm_c.int",
	"pcm_d.int",
	"pcm_e.int",
	"pcm_f.int",
	"pcm_g.int",
	"pcm_h.int",
	"pcm_i.int",
	"pcm_j.int",
	"pcm_k.int",
	"pcm_l.int",
	"pcm_m.int",
]
const BYOA_G2_EVB_FILE := "Grisaia2_cn.cpk"
const BYOA_G2_EXPECTED_MOVIES := 8

const BYOA_G3_CORE_ARCHIVES := [
	"image.lst",
	"image00.int",
	"image01.int",
	"scene.int",
	"bgm.int",
	"se.int",
	"config.int",
	"fes.int",
]
const BYOA_G3_PCM_ARCHIVES := [
	"pcm_a.int",
	"pcm_b.int",
	"pcm_c.int",
	"pcm_d.int",
	"pcm_e.int",
	"pcm_f.int",
	"pcm_g.int",
	"pcm_h.int",
	"pcm_i.int",
	"pcm_j.int",
	"pcm_k.int",
	"pcm_l.int",
]
const BYOA_G3_EXPECTED_MOVIES := 17

var runtime: Node = null
var audio_mgr: AudioManager = null
var stage_layer: StageLayer = null
var hud_layer: HudLayer = null
var choice_movie_layer: ChoiceAndMovieLayer = null
var modal_layer: ModalLayer = null

var _initialized: bool = false
var _awaiting_byoa: bool = false
var _last_byoa_report: Dictionary = {}
var _profile_meta: Dictionary = {}
var _in_gameplay: bool = false
var _in_recollection: bool = false
var _in_dave_sandbox: bool = false
var _return_to_short_stories: bool = false
var _extra_movie_playing: bool = false
var _extra_movie_queue: Array[String] = []
var _panel_opened_from_title: bool = false
var _pending_confirm_payload: Dictionary = {}
var _auto_elapsed_ms: float = 0.0
var _skip_accum_ms: float = 0.0
var _ctrl_hold_skip: bool = false
var _ctrl_prev_skip_mode: bool = false
var _log_trigger_count: int = 0
var _cli_opts: Dictionary = {}
var _runtime_errors: Array[String] = []
var _smoke_exit_remaining: float = -1.0
var _is_quitting: bool = false


func _ready() -> void:
	_cli_opts = _parse_cli_args()
	_enforce_platform_window_and_orientation(_cli_opts)
	_ensure_scene_nodes()
	_wire_signals()

	var smoke_sec := float(_cli_opts.get("smoke_exit_sec", 0.0))
	if smoke_sec > 0.0:
		_smoke_exit_remaining = smoke_sec

	if bool(_cli_opts.get("no_auto_boot", false)):
		return

	_attempt_boot_with_byoa_preflight(false, false)


func _resolve_profile_window_title(profile_id: String) -> String:
	match profile_id.strip_edges().to_lower():
		"grisaia2":
			return "灰色的迷宫"
		"grisaia3":
			return "灰色的乐园"
		_:
			return "灰色的果实"


func _enforce_platform_window_and_orientation(opts: Dictionary) -> void:
	var is_ios := OS.has_feature("ios") or OS.get_name() == "iOS"
	if is_ios:
		# 三重横屏锁（project.godot + Info.plist + 运行时 DisplayServer），防止 iOS 15/16 竖握启动或切后台回竖屏
		DisplayServer.screen_set_orientation(DisplayServer.SCREEN_SENSOR_LANDSCAPE)
		return
	if DisplayServer.get_name() != "headless":
		var pid := str(opts.get("profile", _get_default_profile())).strip_edges().to_lower()
		if pid.is_empty():
			pid = _get_default_profile()
		var win_title := _resolve_profile_window_title(pid)
		if get_window() != null:
			get_window().title = win_title
		DisplayServer.window_set_title(win_title)


func _ensure_scene_nodes() -> void:
	runtime = get_node_or_null("Cs2Runtime")
	if runtime == null:
		if ClassDB.class_exists("Cs2Runtime"):
			runtime = ClassDB.instantiate("Cs2Runtime")
			runtime.name = "Cs2Runtime"
			add_child(runtime)
		else:
			push_error("未找到 GDExtension 类 Cs2Runtime，请确认 project/bin/grisaia_godot.dll 已部署")

	audio_mgr = get_node_or_null("AudioManager") as AudioManager
	if audio_mgr == null:
		audio_mgr = AudioManager.new()
		audio_mgr.name = "AudioManager"
		add_child(audio_mgr)

	stage_layer = get_node_or_null("StageLayer") as StageLayer
	if stage_layer == null:
		stage_layer = StageLayer.new()
		stage_layer.name = "StageLayer"
		add_child(stage_layer)

	hud_layer = get_node_or_null("HudLayer") as HudLayer
	if hud_layer == null:
		hud_layer = HudLayer.new()
		hud_layer.name = "HudLayer"
		add_child(hud_layer)

	choice_movie_layer = get_node_or_null("ChoiceAndMovieLayer") as ChoiceAndMovieLayer
	if choice_movie_layer == null:
		choice_movie_layer = ChoiceAndMovieLayer.new()
		choice_movie_layer.name = "ChoiceAndMovieLayer"
		add_child(choice_movie_layer)

	modal_layer = get_node_or_null("ModalLayer") as ModalLayer
	if modal_layer == null:
		modal_layer = ModalLayer.new()
		modal_layer.name = "ModalLayer"
		add_child(modal_layer)


func _wire_signals() -> void:
	if runtime != null and runtime.has_signal("runtime_error"):
		if not runtime.is_connected("runtime_error", _on_runtime_error):
			runtime.connect("runtime_error", _on_runtime_error)

	modal_layer.intro_completed.connect(enter_title_screen)
	modal_layer.title_action_requested.connect(_on_title_action)
	modal_layer.jump_confirm_answered.connect(_on_jump_confirm_answered)
	modal_layer.generic_confirm_answered.connect(_on_generic_confirm_answered)
	modal_layer.byoa_rescan_requested.connect(_on_byoa_rescan_requested)

	modal_layer.save_load_panel.save_slot_requested.connect(_on_save_slot_requested)
	modal_layer.save_load_panel.load_slot_requested.connect(_on_load_slot_requested)
	modal_layer.save_load_panel.delete_slot_requested.connect(_on_delete_slot_requested)
	modal_layer.save_load_panel.all_delete_requested.connect(_on_all_delete_requested)
	modal_layer.save_load_panel.back_requested.connect(_on_meta_back_requested)
	modal_layer.save_load_panel.title_requested.connect(_on_meta_to_title_requested)
	modal_layer.save_load_panel.game_end_requested.connect(_on_meta_game_end_requested)

	modal_layer.config_panel.open_save_requested.connect(_on_menu_open_save)
	modal_layer.config_panel.open_load_requested.connect(_on_menu_open_load)
	modal_layer.config_panel.return_to_extra_requested.connect(exit_recollection_to_extra)
	modal_layer.config_panel.return_to_dave_requested.connect(exit_dave_to_select)
	modal_layer.config_panel.preferences_changed.connect(_on_preferences_changed)
	modal_layer.config_panel.back_requested.connect(_on_meta_back_requested)
	modal_layer.config_panel.title_requested.connect(_on_meta_to_title_requested)
	modal_layer.config_panel.game_end_requested.connect(_on_meta_game_end_requested)

	modal_layer.log_panel.close_requested.connect(_on_log_close_requested)

	modal_layer.extra_panel.close_requested.connect(_on_extra_close_requested)
	modal_layer.extra_panel.play_extra_movie_requested.connect(_on_extra_play_movie)
	modal_layer.extra_panel.start_recollection_requested.connect(_on_extra_start_recollection)

	modal_layer.scenario_select_panel.scenario_selected.connect(_on_scenario_selected)
	modal_layer.scenario_select_panel.short_stories_requested.connect(_on_open_short_stories_requested)
	modal_layer.scenario_select_panel.back_requested.connect(_on_scenario_back_to_title)
	modal_layer.scenario_select_panel.title_requested.connect(_on_scenario_back_to_title)
	modal_layer.scenario_select_panel.game_end_requested.connect(_on_scenario_game_end_requested)

	modal_layer.short_story_panel.short_story_selected.connect(_on_short_story_selected)
	modal_layer.short_story_panel.back_requested.connect(_on_short_story_back_to_scenario)
	modal_layer.short_story_panel.title_requested.connect(_on_scenario_back_to_title)
	modal_layer.short_story_panel.game_end_requested.connect(_on_scenario_game_end_requested)

	modal_layer.g3_start_select_panel.chapter_selected.connect(_on_g3_start_chapter_selected)
	modal_layer.g3_start_select_panel.back_requested.connect(_on_scenario_back_to_title)
	modal_layer.g3_start_select_panel.title_requested.connect(_on_scenario_back_to_title)
	modal_layer.g3_start_select_panel.game_end_requested.connect(_on_scenario_game_end_requested)

	modal_layer.g3_dave_select_panel.episode_selected.connect(_on_g3_dave_episode_selected)
	modal_layer.g3_dave_select_panel.prologue_play_requested.connect(_on_g3_dave_prologue_play_requested)
	modal_layer.g3_dave_select_panel.back_requested.connect(_on_g3_dave_back_to_start_select)
	modal_layer.g3_dave_select_panel.title_requested.connect(_on_scenario_back_to_title)
	modal_layer.g3_dave_select_panel.game_end_requested.connect(_on_scenario_game_end_requested)

	hud_layer.advance_requested.connect(_on_hud_advance_requested)
	hud_layer.stop_skip_auto_requested.connect(_on_stop_skip_auto)
	hud_layer.open_log_requested.connect(_on_open_log_requested)
	hud_layer.open_menu_requested.connect(_on_open_menu_requested)
	hud_layer.quick_action_requested.connect(_on_quick_action)

	choice_movie_layer.choice_selected.connect(_on_choice_selected)
	choice_movie_layer.movie_completed.connect(_on_movie_completed)
	choice_movie_layer.eyecatch_completed.connect(_on_eyecatch_completed)


func _get_default_profile() -> String:
	var cfg := str(ProjectSettings.get_setting("application/config/grisaia_default_profile", "")).strip_edges().to_lower()
	if cfg == "grisaia1" or cfg == "grisaia2" or cfg == "grisaia3":
		return cfg
	return "grisaia1"


func _get_title_bgm() -> String:
	var b := str(_profile_meta.get("title_bgm", "")).strip_edges()
	if not b.is_empty():
		return b
	if runtime != null and _initialized and runtime.has_method("get_vm_state"):
		var st: Dictionary = runtime.call("get_vm_state")
		var tb := str(st.get("title_bgm", "")).strip_edges()
		if not tb.is_empty():
			return tb
	return "bgm01"


func _parse_cli_args() -> Dictionary:
	var opts := {
		"profile": _get_default_profile(),
		"script": "",
		"skip_intro": false,
		"assets_dir": "",
		"patch_dir": "",
		"text_fix": "",
		"movie_dir": "",
		"save_dir": "",
		"no_auto_boot": false,
		"smoke_exit_sec": 0.0,
	}
	var all_args: PackedStringArray = PackedStringArray()
	for a in OS.get_cmdline_args():
		all_args.append(a)
	for a in OS.get_cmdline_user_args():
		all_args.append(a)

	var i := 0
	while i < all_args.size():
		var raw: String = str(all_args[i])
		var key := raw
		var val := ""
		var has_inline := false
		var eq := raw.find("=")
		if eq > 0:
			key = raw.substr(0, eq)
			val = raw.substr(eq + 1)
			has_inline = true

		match key:
			"--profile":
				opts["profile"] = val if has_inline else (_next_arg(all_args, i))
				if not has_inline: i += 1
			"--script":
				opts["script"] = val if has_inline else (_next_arg(all_args, i))
				if not has_inline: i += 1
			"--skip-intro":
				opts["skip_intro"] = true
			"--assets-dir":
				opts["assets_dir"] = val if has_inline else (_next_arg(all_args, i))
				if not has_inline: i += 1
			"--patch-dir":
				opts["patch_dir"] = val if has_inline else (_next_arg(all_args, i))
				if not has_inline: i += 1
			"--text-fix":
				opts["text_fix"] = val if has_inline else (_next_arg(all_args, i))
				if not has_inline: i += 1
			"--movie-dir":
				opts["movie_dir"] = val if has_inline else (_next_arg(all_args, i))
				if not has_inline: i += 1
			"--save-dir":
				opts["save_dir"] = val if has_inline else (_next_arg(all_args, i))
				if not has_inline: i += 1
			"--no-auto-boot":
				opts["no_auto_boot"] = true
			"--smoke-exit-sec":
				var v_str := val if has_inline else (_next_arg(all_args, i))
				if not has_inline: i += 1
				opts["smoke_exit_sec"] = float(v_str)
		i += 1
	return opts


func _next_arg(args: PackedStringArray, idx: int) -> String:
	if idx + 1 < args.size():
		return str(args[idx + 1])
	return ""


## 强制通过 DirAccess 遍历执行大小写不敏感子目录查找（iOS APFS 慢路径实现，保留磁盘真实大小写）。
func _find_subdir_ci_scan(parent_dir: String, target_name: String) -> String:
	if parent_dir.is_empty() or target_name.is_empty() or target_name == "." or target_name == ".." or not DirAccess.dir_exists_absolute(parent_dir):
		return ""
	var target_lo := target_name.to_lower()
	var da := DirAccess.open(parent_dir)
	if da == null:
		return ""
	da.list_dir_begin()
	var item := da.get_next()
	while not item.is_empty():
		if da.current_is_dir() and item != "." and item != ".." and item.to_lower() == target_lo:
			da.list_dir_end()
			return parent_dir.path_join(item)
		item = da.get_next()
	da.list_dir_end()
	return ""


## 在指定目录内执行 ASCII 大小写不敏感子目录查找（兼容 iOS APFS）。
func _find_subdir_ci(parent_dir: String, target_name: String) -> String:
	if parent_dir.is_empty() or target_name.is_empty() or target_name == "." or target_name == ".." or not DirAccess.dir_exists_absolute(parent_dir):
		return ""
	var direct := parent_dir.path_join(target_name)
	if DirAccess.dir_exists_absolute(direct):
		return direct
	return _find_subdir_ci_scan(parent_dir, target_name)


## 强制通过 DirAccess 遍历执行大小写不敏感文件查找（iOS APFS 慢路径实现，可选要求非空）。
func _find_file_ci_scan(parent_dir: String, target_name: String, require_non_empty: bool = false) -> String:
	if parent_dir.is_empty() or target_name.is_empty() or target_name == "." or target_name == ".." or not DirAccess.dir_exists_absolute(parent_dir):
		return ""
	var target_lo := target_name.to_lower()
	var da := DirAccess.open(parent_dir)
	if da == null:
		return ""
	da.list_dir_begin()
	var item := da.get_next()
	while not item.is_empty():
		if not da.current_is_dir() and item.to_lower() == target_lo:
			var full := parent_dir.path_join(item)
			if not require_non_empty or _file_size_positive(full):
				da.list_dir_end()
				return full
		item = da.get_next()
	da.list_dir_end()
	return ""


## 在指定目录内执行 ASCII 大小写不敏感文件查找（可选要求非空）。
func _find_file_ci(parent_dir: String, target_name: String, require_non_empty: bool = false) -> String:
	if parent_dir.is_empty() or target_name.is_empty() or target_name == "." or target_name == ".." or not DirAccess.dir_exists_absolute(parent_dir):
		return ""
	var direct := parent_dir.path_join(target_name)
	if FileAccess.file_exists(direct):
		if not require_non_empty or _file_size_positive(direct):
			return direct
	return _find_file_ci_scan(parent_dir, target_name, require_non_empty)


func _file_size_positive(path: String) -> bool:
	var f := FileAccess.open(path, FileAccess.READ)
	if f == null:
		return false
	var sz := f.get_length()
	f.close()
	return sz > 0


## 校验目录是否包含核心 BYOA 封包（大小写不敏感存在 scene.int 及 image.int / image.lst / image00.int）。
func _has_core_byoa_archives(dir_path: String) -> bool:
	if dir_path.is_empty() or not DirAccess.dir_exists_absolute(dir_path):
		return false
	var has_scene := not _find_file_ci(dir_path, "scene.int", true).is_empty()
	if not has_scene:
		return false
	var has_image := (
		(not _find_file_ci(dir_path, "image.int", true).is_empty())
		or (not _find_file_ci(dir_path, "image.lst", true).is_empty())
		or (not _find_file_ci(dir_path, "image00.int", true).is_empty())
	)
	return has_image


## 校验目录本身是否已包含内联汉化底座（G1: UPDATE01.INT/uif_config.json；G2: Grisaia2_cn.cpk）。
func _has_inline_patch_assets(dir_path: String) -> bool:
	return (
		(not _find_file_ci(dir_path, "UPDATE01.INT", true).is_empty())
		or (not _find_file_ci(dir_path, "uif_config.json", true).is_empty())
		or (not _find_file_ci(dir_path, BYOA_G2_EVB_FILE, true).is_empty())
	)


## 在指定 user:// 根目录下按冻结优先级探测 BYOA 目录（支持 iOS Documents/ 多形态与单元测试注入）。
func _auto_detect_assets_dir_from_root(user_root: String, profile_id: String, allow_pc_fallback: bool) -> String:
	var candidates: Array[String] = []

	# 1. user://byoa/<profile>（大小写不敏感匹配子目录）
	var byoa_dir := _find_subdir_ci(user_root, "byoa")
	if not byoa_dir.is_empty():
		var byoa_prof := _find_subdir_ci(byoa_dir, profile_id)
		if not byoa_prof.is_empty():
			candidates.append(byoa_prof)

	# 2. 作品专属中文短目录（G1: 果实；G2: 迷宫；G3: 乐园）
	if profile_id == "grisaia1":
		var cn_dir := _find_subdir_ci(user_root, "果实")
		if not cn_dir.is_empty():
			candidates.append(cn_dir)
	elif profile_id == "grisaia2":
		var cn_dir2 := _find_subdir_ci(user_root, "迷宫")
		if not cn_dir2.is_empty():
			candidates.append(cn_dir2)
	elif profile_id == "grisaia3":
		var cn_dir3 := _find_subdir_ci(user_root, "乐园")
		if not cn_dir3.is_empty():
			candidates.append(cn_dir3)

	# 3. user://<profile>
	var prof_dir := _find_subdir_ci(user_root, profile_id)
	if not prof_dir.is_empty():
		candidates.append(prof_dir)

	# 4. user:// 根目录（严格校验同时存在 image.int/image.lst/image00.int 与 scene.int，避免误命中空 Documents/）
	candidates.append(user_root)

	for cand in candidates:
		if _has_core_byoa_archives(cand):
			return cand

	# 5. 仅 Windows PC 开发环境回退本地目录（iOS/移动端绝不探测 Windows 盘符）
	if allow_pc_fallback:
		if profile_id == "grisaia1" and DirAccess.dir_exists_absolute(DEFAULT_G1_ASSETS):
			return DEFAULT_G1_ASSETS
		if profile_id == "grisaia2":
			if DirAccess.dir_exists_absolute(DEFAULT_G2_ASSETS) and _has_core_byoa_archives(DEFAULT_G2_ASSETS):
				return DEFAULT_G2_ASSETS
			if DirAccess.dir_exists_absolute(DEFAULT_G2_RAW_ASSETS) and _has_core_byoa_archives(DEFAULT_G2_RAW_ASSETS):
				return DEFAULT_G2_RAW_ASSETS
		if profile_id == "grisaia3":
			if DirAccess.dir_exists_absolute(DEFAULT_G3_ASSETS) and _has_core_byoa_archives(DEFAULT_G3_ASSETS):
				return DEFAULT_G3_ASSETS
			if DirAccess.dir_exists_absolute(DEFAULT_G3_RAW_ASSETS) and _has_core_byoa_archives(DEFAULT_G3_RAW_ASSETS):
				return DEFAULT_G3_RAW_ASSETS
	return ""


## 自动探测移动端 iOS Documents (user://) 多形态 BYOA 根目录，未命中则仅在 Windows PC 端回退纯净目录。
func _auto_detect_assets_dir(profile_id: String) -> String:
	var user_root := ProjectSettings.globalize_path("user://")
	var allow_pc_fallback := (OS.get_name() == "Windows") and (not OS.has_feature("mobile"))
	return _auto_detect_assets_dir_from_root(user_root, profile_id, allow_pc_fallback)


## 统计指定目录中命中的非空 BYOA 核心资产数量（用于多候选目录共存时优先定位用户已导入的目录）。
func _count_byoa_hits_in_dir(dir_path: String, profile_id: String) -> int:
	if dir_path.is_empty() or not DirAccess.dir_exists_absolute(dir_path):
		return 0
	var da := DirAccess.open(dir_path)
	if da == null:
		return 0
	var wanted := {}
	if profile_id == "grisaia2":
		for fn in BYOA_G2_CORE_ARCHIVES:
			wanted[str(fn).to_lower()] = true
		wanted[BYOA_G2_EVB_FILE.to_lower()] = true
		for pfn in BYOA_G2_PCM_ARCHIVES:
			wanted[str(pfn).to_lower()] = true
	elif profile_id == "grisaia3":
		for fn in BYOA_G3_CORE_ARCHIVES:
			wanted[str(fn).to_lower()] = true
		for pfn in BYOA_G3_PCM_ARCHIVES:
			wanted[str(pfn).to_lower()] = true
	else:
		for fn in BYOA_CORE_ARCHIVES:
			wanted[str(fn).to_lower()] = true
		if profile_id == "grisaia1":
			wanted[BYOA_UIF_FILE.to_lower()] = true
			for pfn in BYOA_G1_PCM_ARCHIVES:
				wanted[str(pfn).to_lower()] = true
	var hits := 0
	da.list_dir_begin()
	var item := da.get_next()
	while not item.is_empty():
		if not da.current_is_dir() and item != "." and item != "..":
			var lo := item.to_lower()
			var is_match := wanted.has(lo) or (lo.begins_with("pcm_") and lo.ends_with(".int")) or lo == "image.lst"
			if is_match and _file_size_positive(dir_path.path_join(item)):
				hits += 1
		item = da.get_next()
	da.list_dir_end()
	return hits


## 选择用于 BYOA 指引页展示的候选扫描目录（按与 _auto_detect_assets_dir_from_root 一致的候选集，优先选命中文件最多的目录，避免空目录遮挡进度）。
func _resolve_byoa_scan_dir_from_root(user_root: String, opts: Dictionary, allow_pc_fallback: bool) -> String:
	var profile_id := str(opts.get("profile", _get_default_profile())).strip_edges().to_lower()
	if profile_id.is_empty():
		profile_id = _get_default_profile()
	var explicit := str(opts.get("assets_dir", "")).strip_edges()
	if not explicit.is_empty():
		return explicit

	var detected := _auto_detect_assets_dir_from_root(user_root, profile_id, allow_pc_fallback)
	if not detected.is_empty():
		return detected

	var existing_candidates: Array[String] = []
	var byoa_dir := _find_subdir_ci(user_root, "byoa")
	if not byoa_dir.is_empty():
		var byoa_prof := _find_subdir_ci(byoa_dir, profile_id)
		if not byoa_prof.is_empty():
			existing_candidates.append(byoa_prof)
	if profile_id == "grisaia1":
		var cn_dir := _find_subdir_ci(user_root, "果实")
		if not cn_dir.is_empty():
			existing_candidates.append(cn_dir)
	elif profile_id == "grisaia2":
		var cn_dir2 := _find_subdir_ci(user_root, "迷宫")
		if not cn_dir2.is_empty():
			existing_candidates.append(cn_dir2)
	elif profile_id == "grisaia3":
		var cn_dir3 := _find_subdir_ci(user_root, "乐园")
		if not cn_dir3.is_empty():
			existing_candidates.append(cn_dir3)
	var prof_dir := _find_subdir_ci(user_root, profile_id)
	if not prof_dir.is_empty():
		existing_candidates.append(prof_dir)
	existing_candidates.append(user_root)

	var best_dir := ""
	var best_hits := -1
	for cand in existing_candidates:
		var h := _count_byoa_hits_in_dir(cand, profile_id)
		if h > best_hits:
			best_hits = h
			best_dir = cand
	if best_hits > 0:
		return best_dir

	if profile_id == "grisaia1":
		var cn_empty := _find_subdir_ci(user_root, "果实")
		if not cn_empty.is_empty():
			return cn_empty
	elif profile_id == "grisaia2":
		var cn_empty2 := _find_subdir_ci(user_root, "迷宫")
		if not cn_empty2.is_empty():
			return cn_empty2
	elif profile_id == "grisaia3":
		var cn_empty3 := _find_subdir_ci(user_root, "乐园")
		if not cn_empty3.is_empty():
			return cn_empty3
	return existing_candidates[0] if not existing_candidates.is_empty() else user_root


func _count_ogv_in_dir(scan_dir: String) -> int:
	if scan_dir.is_empty() or not DirAccess.dir_exists_absolute(scan_dir):
		return 0
	var mdir := _find_subdir_ci(scan_dir, "movie")
	if mdir.is_empty():
		mdir = _find_subdir_ci(scan_dir, "movies")
	if mdir.is_empty():
		return 0
	var da := DirAccess.open(mdir)
	if da == null:
		return 0
	var cnt := 0
	da.list_dir_begin()
	var item := da.get_next()
	while not item.is_empty():
		if not da.current_is_dir() and item.to_lower().ends_with(".ogv"):
			if _file_size_positive(mdir.path_join(item)):
				cnt += 1
		item = da.get_next()
	da.list_dir_end()
	return cnt


func _resolve_byoa_scan_dir(opts: Dictionary) -> String:
	var user_root := ProjectSettings.globalize_path("user://")
	var allow_pc_fallback := (OS.get_name() == "Windows") and (not OS.has_feature("mobile"))
	return _resolve_byoa_scan_dir_from_root(user_root, opts, allow_pc_fallback)


## 在调用 Cs2Runtime.init_engine* 前执行轻量资产完备性预检（大小写不敏感，零重度解包，不触发 Rust 初始化）。
func inspect_byoa_assets(opts: Dictionary) -> Dictionary:
	var profile_id := str(opts.get("profile", _get_default_profile())).strip_edges().to_lower()
	if profile_id.is_empty():
		profile_id = _get_default_profile()
	var scan_dir := _resolve_byoa_scan_dir(opts)
	var present_lower: Dictionary = {} # lower_filename -> true (仅非空文件)
	var pcm_any_count := 0

	if not scan_dir.is_empty() and DirAccess.dir_exists_absolute(scan_dir):
		var da := DirAccess.open(scan_dir)
		if da != null:
			da.list_dir_begin()
			var item := da.get_next()
			while not item.is_empty():
				if not da.current_is_dir() and item != "." and item != "..":
					var full := scan_dir.path_join(item)
					if _file_size_positive(full):
						var lo := item.to_lower()
						present_lower[lo] = true
						if lo.begins_with("pcm_") and lo.ends_with(".int"):
							pcm_any_count += 1
				item = da.get_next()
			da.list_dir_end()

	if profile_id == "grisaia2":
		var missing_g2: Array[String] = []
		var found_g2_base := 0
		for fname in BYOA_G2_CORE_ARCHIVES:
			if present_lower.has(str(fname).to_lower()):
				found_g2_base += 1
			else:
				missing_g2.append(str(fname))
		var has_evb := present_lower.has(BYOA_G2_EVB_FILE.to_lower())
		if not has_evb:
			missing_g2.append(BYOA_G2_EVB_FILE)

		var g2_pcm_expected := BYOA_G2_PCM_ARCHIVES.size()
		var g2_pcm_found := 0
		var missing_g2_pcm: Array[String] = []
		for pfname in BYOA_G2_PCM_ARCHIVES:
			if present_lower.has(str(pfname).to_lower()):
				g2_pcm_found += 1
			else:
				missing_g2_pcm.append(str(pfname))
		if missing_g2_pcm.size() == g2_pcm_expected:
			missing_g2.append("pcm_a..m.int（共缺 %d 卷语音包）" % g2_pcm_expected)
		else:
			for mp in missing_g2_pcm:
				missing_g2.append(mp)

		var ogv_found := _count_ogv_in_dir(scan_dir)
		var g2_found_core := found_g2_base + g2_pcm_found
		var g2_total_core := BYOA_G2_CORE_ARCHIVES.size() + g2_pcm_expected
		var g2_ready := (found_g2_base == BYOA_G2_CORE_ARCHIVES.size()) and has_evb and (g2_pcm_found == g2_pcm_expected)
		return {
			"profile": profile_id,
			"scanned_dir": scan_dir,
			"ready": g2_ready,
			"found_core_count": g2_found_core,
			"total_core_count": g2_total_core,
			"pcm_found_count": maxi(g2_pcm_found, pcm_any_count),
			"pcm_expected_count": g2_pcm_expected,
			"has_uif": false,
			"has_evb": has_evb,
			"ogv_found_count": ogv_found,
			"ogv_expected_count": BYOA_G2_EXPECTED_MOVIES,
			"missing_files": missing_g2,
		}

	if profile_id == "grisaia3":
		var missing_g3: Array[String] = []
		var found_g3_base := 0
		for fname in BYOA_G3_CORE_ARCHIVES:
			if present_lower.has(str(fname).to_lower()):
				found_g3_base += 1
			else:
				missing_g3.append(str(fname))
		var has_dual_image := present_lower.has("image00.int") and present_lower.has("image01.int")
		var g3_pcm_expected := BYOA_G3_PCM_ARCHIVES.size()
		var g3_pcm_found := 0
		var missing_g3_pcm: Array[String] = []
		for pfname in BYOA_G3_PCM_ARCHIVES:
			if present_lower.has(str(pfname).to_lower()):
				g3_pcm_found += 1
			else:
				missing_g3_pcm.append(str(pfname))
		if missing_g3_pcm.size() == g3_pcm_expected:
			missing_g3.append("pcm_a..l.int（共缺 %d 卷语音包）" % g3_pcm_expected)
		else:
			for mp in missing_g3_pcm:
				missing_g3.append(mp)

		var ogv_found3 := _count_ogv_in_dir(scan_dir)
		var g3_found_core := found_g3_base + g3_pcm_found
		var g3_total_core := BYOA_G3_CORE_ARCHIVES.size() + g3_pcm_expected
		var g3_ready := (found_g3_base == BYOA_G3_CORE_ARCHIVES.size()) and has_dual_image and (g3_pcm_found == g3_pcm_expected)
		return {
			"profile": profile_id,
			"scanned_dir": scan_dir,
			"ready": g3_ready,
			"found_core_count": g3_found_core,
			"total_core_count": g3_total_core,
			"pcm_found_count": maxi(g3_pcm_found, pcm_any_count),
			"pcm_expected_count": g3_pcm_expected,
			"has_uif": false,
			"has_evb": false,
			"has_dual_image": has_dual_image,
			"ogv_found_count": ogv_found3,
			"ogv_expected_count": BYOA_G3_EXPECTED_MOVIES,
			"missing_files": missing_g3,
		}

	if profile_id != "grisaia1":
		var has_scene := present_lower.has("scene.int")
		var has_image := present_lower.has("image.int") or present_lower.has("image.lst") or present_lower.has("image00.int")
		var g_missing: Array[String] = []
		if not has_image:
			g_missing.append("image.int / image.lst / image00.int")
		if not has_scene:
			g_missing.append("scene.int")
		var g_found := (1 if has_image else 0) + (1 if has_scene else 0)
		return {
			"profile": profile_id,
			"scanned_dir": scan_dir,
			"ready": has_scene and has_image,
			"found_core_count": g_found,
			"total_core_count": 2,
			"pcm_found_count": pcm_any_count,
			"pcm_expected_count": 0,
			"has_uif": present_lower.has(BYOA_UIF_FILE.to_lower()),
			"missing_files": g_missing,
		}

	var missing_files: Array[String] = []
	var found_base := 0
	for fname in BYOA_CORE_ARCHIVES:
		if present_lower.has(str(fname).to_lower()):
			found_base += 1
		else:
			missing_files.append(str(fname))

	var has_uif := present_lower.has(BYOA_UIF_FILE.to_lower())
	if not has_uif:
		missing_files.append(BYOA_UIF_FILE)

	var pcm_expected_count := BYOA_G1_PCM_ARCHIVES.size()
	var found_expected_pcm := 0
	var missing_pcm: Array[String] = []
	for pfname in BYOA_G1_PCM_ARCHIVES:
		if present_lower.has(str(pfname).to_lower()):
			found_expected_pcm += 1
		else:
			missing_pcm.append(str(pfname))

	if missing_pcm.size() == pcm_expected_count:
		missing_files.append("pcm_*.int（共缺 %d 个语音包）" % pcm_expected_count)
	else:
		for mp in missing_pcm:
			missing_files.append(mp)

	var found_core_count := found_base + found_expected_pcm
	var total_core_count := BYOA_CORE_ARCHIVES.size() + pcm_expected_count
	var is_ready := (found_base == BYOA_CORE_ARCHIVES.size()) and has_uif and (found_expected_pcm == pcm_expected_count)

	return {
		"profile": profile_id,
		"scanned_dir": scan_dir,
		"ready": is_ready,
		"found_core_count": found_core_count,
		"total_core_count": total_core_count,
		"pcm_found_count": maxi(found_expected_pcm, pcm_any_count),
		"pcm_expected_count": pcm_expected_count,
		"has_uif": has_uif,
		"missing_files": missing_files,
	}


func _attempt_boot_with_byoa_preflight(from_user_trigger: bool, seamless_title_on_ready: bool) -> bool:
	if _initialized:
		return true
	var report := inspect_byoa_assets(_cli_opts)
	_last_byoa_report = report

	if not bool(report.get("ready", false)):
		_awaiting_byoa = true
		modal_layer.show_byoa_guide(report)
		var missing_arr: Array = report.get("missing_files", [])
		print("[BYOA_PREFLIGHT] waiting_for_assets found=%d/%d uif=%s pcm=%d/%d missing_count=%d scanned_dir=%s" % [
			int(report.get("found_core_count", 0)),
			int(report.get("total_core_count", 16)),
			str(bool(report.get("has_uif", false))),
			int(report.get("pcm_found_count", 0)),
			int(report.get("pcm_expected_count", 8)),
			missing_arr.size(),
			str(report.get("scanned_dir", "")),
		])
		if from_user_trigger:
			modal_layer.show_toast("仍缺少 %d 项核心资产，请确认完整导入后再试" % missing_arr.size(), 2.8)
		return false

	var ok := initialize_from_options(_cli_opts)
	if not ok:
		# 若封包文件损坏导致初始化失败，必须保持在 BYOA 指引页并允许继续重扫，严禁隐藏指引页卡死黑屏
		var err_msg := str(runtime.call("get_last_error")) if runtime != null else "Cs2Runtime 未加载"
		_awaiting_byoa = true
		var fail_report := report.duplicate(true)
		var fail_missing: Array = fail_report.get("missing_files", []).duplicate()
		fail_missing.append("引擎挂载失败（疑似封包损坏或拷贝不完整）：%s" % err_msg)
		fail_report["missing_files"] = fail_missing
		fail_report["ready"] = false
		_last_byoa_report = fail_report
		modal_layer.show_byoa_guide(fail_report)
		modal_layer.show_toast("引擎初始化失败：" + err_msg, 5.0)
		return false

	_awaiting_byoa = false
	modal_layer.hide_byoa_guide()

	var jump_script := str(_cli_opts.get("script", "")).strip_edges()
	var skip_intro := bool(_cli_opts.get("skip_intro", false))
	if not jump_script.is_empty():
		start_script_directly(jump_script)
	elif seamless_title_on_ready or skip_intro:
		enter_title_screen()
	else:
		start_intro_flow()
	return true


func _on_byoa_rescan_requested() -> void:
	_attempt_boot_with_byoa_preflight(true, true)


## 按外部注入目录初始化 Cs2Runtime 及全部表现层组件（支持运行时与自动化脚本复用）。
func initialize_from_options(opts: Dictionary) -> bool:
	if runtime == null:
		return false
	var profile_id := str(opts.get("profile", _get_default_profile())).strip_edges().to_lower()
	if profile_id.is_empty():
		profile_id = _get_default_profile()
	_enforce_platform_window_and_orientation({"profile": profile_id})

	var assets_dir := str(opts.get("assets_dir", "")).strip_edges()
	var explicit_assets_dir := not assets_dir.is_empty()
	var patch_dir := str(opts.get("patch_dir", "")).strip_edges()
	var text_fix := str(opts.get("text_fix", "")).strip_edges()
	var movie_dir := str(opts.get("movie_dir", "")).strip_edges()
	var save_dir := str(opts.get("save_dir", "")).strip_edges()

	# 1. 无 --assets-dir 时走 iOS Documents/ 多形态探测链 -> PC 纯净目录回退
	if not explicit_assets_dir:
		assets_dir = _auto_detect_assets_dir(profile_id)

	# 2. Trap A 全链路隔离：显式传参或资产目录已自包含 UPDATE01.INT/uif_config.json 时，严禁任何外部默认回退
	var _isolated := explicit_assets_dir or _has_inline_patch_assets(assets_dir)
	if _isolated:
		# 不做任何外部 patch_dir / movie_dir 隐式回退；若未显式传入则完全由 assets_dir 内部自洽解析
		pass

	# 3. Trap B：将 .pck 内嵌 res://patch/<profile>/text_fix.json 读为内存字符串直传 Rust，
	#    绝不调用 ProjectSettings.globalize_path("res://...")，也绝不落盘 user://cache；
	#    Rust 侧严格保证外置 assets_dir/patch/(<profile>/)?text_fix.json 优先于此内嵌 JSON。
	if runtime.has_method("set_embedded_text_fix_json"):
		var res_fix_uri := "res://patch/%s/text_fix.json" % profile_id
		var embedded_json := ""
		if FileAccess.file_exists(res_fix_uri):
			embedded_json = FileAccess.get_file_as_string(res_fix_uri)
		runtime.call("set_embedded_text_fix_json", embedded_json)

	if save_dir.is_empty():
		save_dir = ProjectSettings.globalize_path("user://saves/%s" % profile_id)
	DirAccess.make_dir_recursive_absolute(save_dir)

	var ok: bool = bool(runtime.call("init_engine_with_patches", profile_id, assets_dir, patch_dir, text_fix, save_dir))
	if not ok:
		return false

	# 仅当显式传入 --movie-dir 时覆写外部影片目录；否则由 Rust 自动大小写不敏感扫描 assets_dir/movie(s)
	if not movie_dir.is_empty() and runtime.has_method("set_movie_ogv_dir"):
		runtime.call("set_movie_ogv_dir", movie_dir)

	var res_dict: Dictionary = runtime.call("get_logical_resolution")
	var lw := int(res_dict.get("width", 1024))
	var lh := int(res_dict.get("height", 576))
	var win := get_window()
	if win != null and win.content_scale_size != Vector2i(lw, lh):
		win.content_scale_size = Vector2i(lw, lh)

	_profile_meta = runtime.call("get_profile_metadata") if runtime.has_method("get_profile_metadata") else {}

	audio_mgr.setup(runtime)
	stage_layer.setup(runtime, lw, lh)
	hud_layer.setup(runtime, lw, lh)
	choice_movie_layer.setup(runtime, audio_mgr, lw, lh)
	modal_layer.setup(runtime, lw, lh, audio_mgr)
	hud_layer.apply_preferences()

	_initialized = true
	return true


func start_intro_flow() -> void:
	_in_gameplay = false
	hud_layer.set_hud_enabled(false)
	choice_movie_layer.hide_choices()
	stage_layer.clear_all_slots()
	modal_layer.start_intro_sequence()


func enter_title_screen() -> void:
	_in_gameplay = false
	_in_recollection = false
	_in_dave_sandbox = false
	_return_to_short_stories = false
	_extra_movie_playing = false
	_extra_movie_queue.clear()
	_panel_opened_from_title = false
	if runtime != null:
		if bool(runtime.call("is_recollection_mode")):
			runtime.call("exit_recollection")
		if runtime.has_method("exit_dave_channel"):
			var need_dave_cleanup := (
				(runtime.has_method("is_dave_sandbox_mode") and bool(runtime.call("is_dave_sandbox_mode")))
				or (
					bool(_profile_meta.get("has_dave_channel", false))
					and runtime.has_method("get_global_var")
					and (int(runtime.call("get_global_var", 999)) != 0 or int(runtime.call("get_global_var", 540)) == 301)
				)
			)
			if need_dave_cleanup:
				runtime.call("exit_dave_channel")
		runtime.call("set_skip_mode", false)
		runtime.call("set_auto_mode", false)
	stage_layer.clear_all_slots()
	stage_layer.set_skip_suppress_videos(false)
	audio_mgr.stop_all()
	choice_movie_layer.hide_choices()
	choice_movie_layer.stop_eyecatch_immediately(false)
	choice_movie_layer.stop_movie_immediately(false)
	hud_layer.clear_fw_slots()
	hud_layer.set_hud_enabled(false)
	modal_layer.show_title()
	# 标题页 BGM Profile 化（G1: bgm01；G2: bgm67）与标题 System Voice
	audio_mgr.apply_audio_deltas([{"op": "play_bgm", "name": _get_title_bgm(), "volume": 0.9, "fade_ms": 400, "loop_all": true}])
	audio_mgr.play_sysvoice_event("title")


func start_new_game_flow() -> void:
	if not _initialized:
		return
	_in_recollection = false
	_in_dave_sandbox = false
	_return_to_short_stories = false
	_extra_movie_playing = false
	_extra_movie_queue.clear()
	_panel_opened_from_title = false
	modal_layer.hide_title()
	modal_layer.hide_jump_confirm()
	modal_layer.close_all_meta_panels()
	choice_movie_layer.hide_choices()
	choice_movie_layer.stop_eyecatch_immediately(false)
	hud_layer.clear_fw_slots()
	stage_layer.clear_all_slots()
	_on_stop_skip_auto()
	audio_mgr.stop_all()
	_in_gameplay = true
	hud_layer.set_ui_hidden(false)
	hud_layer.set_hud_enabled(true)
	hud_layer.apply_preferences()
	var delta: Dictionary = runtime.call("start_new_game")
	_apply_vm_delta(delta)


func start_script_directly(script_name: String, return_to_ss: bool = false) -> void:
	if not _initialized:
		return
	_in_recollection = false
	_in_dave_sandbox = false
	_return_to_short_stories = return_to_ss
	_extra_movie_playing = false
	_extra_movie_queue.clear()
	_panel_opened_from_title = false
	modal_layer.cancel_intro_silently()
	modal_layer.hide_title()
	modal_layer.hide_jump_confirm()
	modal_layer.close_all_meta_panels()
	choice_movie_layer.hide_choices()
	choice_movie_layer.stop_eyecatch_immediately(false)
	hud_layer.clear_fw_slots()
	stage_layer.clear_all_slots()
	_on_stop_skip_auto()
	audio_mgr.stop_all()
	_in_gameplay = true
	hud_layer.set_ui_hidden(false)
	hud_layer.set_hud_enabled(true)
	hud_layer.apply_preferences()
	var delta: Dictionary = runtime.call("start_script", script_name)
	_apply_vm_delta(delta)


func _on_title_action(action_id: String) -> void:
	match action_id:
		"new_game":
			var ss_mode := str(_profile_meta.get("start_select_mode", "g2_scenario" if bool(_profile_meta.get("has_scenario_select", false)) else "none"))
			if ss_mode == "g3_startselect":
				audio_mgr.play_sysvoice_event("new_game")
				_panel_opened_from_title = true
				modal_layer.hide_title()
				modal_layer.g3_start_select_panel.open_panel()
			elif ss_mode == "g2_scenario":
				audio_mgr.play_sysvoice_event("scenario_select")
				_panel_opened_from_title = true
				modal_layer.hide_title()
				modal_layer.scenario_select_panel.open_panel()
			else:
				audio_mgr.play_sysvoice_event("new_game")
				start_new_game_flow()
		"continue":
			audio_mgr.play_sysvoice_event("continue")
			_panel_opened_from_title = true
			modal_layer.save_load_panel.open_panel("load", true)
		"config":
			audio_mgr.play_sysvoice_event("config")
			_panel_opened_from_title = true
			modal_layer.config_panel.open_panel("sound", true, false)
		"extra":
			var st: Dictionary = runtime.call("get_vm_state")
			if bool(st.get("extra_unlocked", false)):
				audio_mgr.play_sysvoice_event("extra")
				_panel_opened_from_title = true
				modal_layer.hide_title()
				modal_layer.extra_panel.open_panel("cg", false)
			else:
				modal_layer.show_toast("尚未通关：可在「环境设置 → System」开启『鉴赏全解锁预览』", 3.2)
		"exit":
			# 决策 4：标题页 GameEnd 保存全局后退出
			audio_mgr.play_sysvoice_event("exit_confirm")
			var prefs: Dictionary = runtime.call("get_preferences")
			if bool(prefs.get("confirm_game_end", true)):
				_pending_confirm_payload = {}
				modal_layer.show_generic_confirm("title_exit", "结束游戏", "确定要保存全局进度并退出游戏吗？", "退出游戏", "取消")
			else:
				_save_global_and_quit()


func _save_global_and_quit() -> void:
	if _is_quitting:
		return
	_is_quitting = true
	# 1. 严格同步原子落盘全局状态（*.tmp -> sync_all -> rename），防止强退丢失进度
	if runtime != null:
		runtime.call("save_global_state")
	# 2. 立即隐藏确认框并静音/停止全部音视频，防止退出瞬间 CoreAudio 爆音
	if modal_layer != null:
		modal_layer.hide_generic_confirm()
	if choice_movie_layer != null:
		choice_movie_layer.stop_movie_immediately(false)
		choice_movie_layer.stop_eyecatch_immediately(false)
	if stage_layer != null:
		stage_layer.stop_all_stage_videos()
	if audio_mgr != null:
		audio_mgr.stop_all()
	AudioServer.set_bus_mute(0, true)
	# 3. iOS 平台 get_tree().quit() 为空操作，排空 50ms 静音缓冲后优先走 Rust POSIX exit(0)，再以 quit/OS.kill 兜底
	if OS.has_feature("ios") or OS.get_name() == "iOS":
		await get_tree().create_timer(0.05).timeout
		if runtime != null and runtime.has_method("force_exit_process"):
			runtime.call("force_exit_process", 0)
		get_tree().quit(0)
		OS.kill(OS.get_process_id())
		return
	get_tree().quit(0)


func _on_scenario_selected(script_name: String) -> void:
	if script_name.is_empty():
		return
	start_script_directly(script_name, false)


func _on_open_short_stories_requested() -> void:
	modal_layer.scenario_select_panel.close_panel()
	modal_layer.short_story_panel.open_panel()


func _on_short_story_selected(script_name: String, _story_id: int) -> void:
	if script_name.is_empty():
		return
	start_script_directly(script_name, true)


func _on_short_story_back_to_scenario() -> void:
	modal_layer.short_story_panel.close_panel()
	modal_layer.scenario_select_panel.open_panel()


func _on_scenario_back_to_title() -> void:
	var was_dave_select := modal_layer.g3_dave_select_panel != null and modal_layer.g3_dave_select_panel.visible
	modal_layer.scenario_select_panel.close_panel()
	modal_layer.short_story_panel.close_panel()
	modal_layer.g3_start_select_panel.close_panel()
	modal_layer.g3_dave_select_panel.close_panel()
	_panel_opened_from_title = false
	if was_dave_select or _in_dave_sandbox or (runtime != null and runtime.has_method("is_dave_sandbox_mode") and bool(runtime.call("is_dave_sandbox_mode"))):
		enter_title_screen()
		return
	modal_layer.show_title()


func _on_g3_start_chapter_selected(script_name: String, is_dave: bool) -> void:
	if script_name.is_empty():
		return
	if is_dave:
		start_dave_channel_flow(script_name, -1)
	else:
		start_script_directly(script_name, false)


func _on_g3_dave_episode_selected(script_name: String, prologue_enabled: bool) -> void:
	if script_name.is_empty():
		return
	start_dave_channel_flow(script_name, 1 if prologue_enabled else 0)


func _on_g3_dave_prologue_play_requested() -> void:
	start_dave_channel_flow("dav_op", 1)


func _on_g3_dave_back_to_start_select() -> void:
	modal_layer.g3_dave_select_panel.close_panel()
	_in_dave_sandbox = false
	if runtime != null and runtime.has_method("exit_dave_channel"):
		runtime.call("exit_dave_channel")
	audio_mgr.stop_all()
	audio_mgr.apply_audio_deltas([{"op": "play_bgm", "name": _get_title_bgm(), "volume": 0.9, "fade_ms": 400, "loop_all": true}])
	_panel_opened_from_title = true
	modal_layer.hide_title()
	modal_layer.g3_start_select_panel.open_panel()


## 启动第三部戴夫冲冲频道沙箱（硬锁主线存读档与自动存档，退出或命中 Go_DaveSelect 时原子清零回 720p 选篇页）。
func start_dave_channel_flow(script_name: String, prologue_mode: int = -1) -> void:
	if not _initialized or runtime == null:
		return
	_in_recollection = false
	_in_dave_sandbox = true
	_return_to_short_stories = false
	_extra_movie_playing = false
	_extra_movie_queue.clear()
	_panel_opened_from_title = false
	modal_layer.cancel_intro_silently()
	modal_layer.hide_title()
	modal_layer.hide_jump_confirm()
	modal_layer.close_all_meta_panels()
	choice_movie_layer.hide_choices()
	choice_movie_layer.stop_eyecatch_immediately(false)
	choice_movie_layer.stop_movie_immediately(false)
	hud_layer.clear_fw_slots()
	stage_layer.clear_all_slots()
	_on_stop_skip_auto()
	audio_mgr.stop_all()
	_in_gameplay = true
	hud_layer.set_ui_hidden(false)
	hud_layer.set_hud_enabled(true)
	hud_layer.apply_preferences()
	var delta: Dictionary = runtime.call("start_dave_channel", script_name, prologue_mode)
	_apply_vm_delta(delta)


## 原子退出第三部戴夫频道沙箱：清零 #540/#999、清空舞台与视频纹理并直回 720p 戴夫 8 选篇页（绝不串档或误回标题）。
func exit_dave_to_select() -> void:
	_in_gameplay = false
	_in_recollection = false
	_in_dave_sandbox = false
	_extra_movie_playing = false
	_extra_movie_queue.clear()
	if runtime != null:
		if runtime.has_method("exit_dave_channel"):
			runtime.call("exit_dave_channel")
		runtime.call("set_skip_mode", false)
		runtime.call("set_auto_mode", false)
	modal_layer.close_all_meta_panels()
	modal_layer.hide_jump_confirm()
	modal_layer.hide_generic_confirm()
	modal_layer.hide_title()
	choice_movie_layer.hide_choices()
	choice_movie_layer.stop_eyecatch_immediately(false)
	choice_movie_layer.stop_movie_immediately(false)
	hud_layer.clear_fw_slots()
	hud_layer.set_hud_enabled(false)
	stage_layer.clear_all_slots()
	stage_layer.set_skip_suppress_videos(false)
	audio_mgr.stop_all()
	if runtime != null and runtime.has_method("purge_unused_textures"):
		runtime.call("purge_unused_textures")
	modal_layer.g3_dave_select_panel.open_panel()
	audio_mgr.apply_audio_deltas([{"op": "play_bgm", "name": "bgm22", "volume": 0.9, "fade_ms": 400, "loop_all": true}])


func _on_scenario_game_end_requested() -> void:
	audio_mgr.play_sysvoice_event("exit_confirm")
	var prefs: Dictionary = runtime.call("get_preferences")
	if bool(prefs.get("confirm_game_end", true)):
		_pending_confirm_payload = {}
		modal_layer.show_generic_confirm("title_exit", "结束游戏", "确定要保存全局进度并退出游戏吗？", "退出游戏", "取消")
	else:
		_save_global_and_quit()


func return_to_short_story_select() -> void:
	_in_gameplay = false
	_in_recollection = false
	_return_to_short_stories = false
	_extra_movie_playing = false
	_panel_opened_from_title = true
	if runtime != null:
		runtime.call("set_skip_mode", false)
		runtime.call("set_auto_mode", false)
	choice_movie_layer.hide_choices()
	choice_movie_layer.stop_eyecatch_immediately(false)
	choice_movie_layer.stop_movie_immediately(false)
	hud_layer.clear_fw_slots()
	hud_layer.set_hud_enabled(false)
	stage_layer.clear_all_slots()
	stage_layer.set_skip_suppress_videos(false)
	audio_mgr.stop_all()
	if runtime != null and runtime.has_method("purge_unused_textures"):
		runtime.call("purge_unused_textures")
	modal_layer.hide_title()
	modal_layer.short_story_panel.open_panel()
	audio_mgr.apply_audio_deltas([{"op": "play_bgm", "name": _get_title_bgm(), "volume": 0.9, "fade_ms": 400, "loop_all": true}])


func _on_hud_advance_requested() -> void:
	if not _in_gameplay or choice_movie_layer.is_choice_visible() or choice_movie_layer.is_movie_active() or choice_movie_layer.is_eyecatch_active() or modal_layer.is_any_blocking_modal_open():
		return
	if stage_layer.is_transition_active():
		stage_layer.finish_transition_immediately()
		return
	var delta: Dictionary = runtime.call("advance_click")
	_apply_vm_delta(delta)


func _on_stop_skip_auto() -> void:
	_ctrl_hold_skip = false
	_ctrl_prev_skip_mode = false
	if runtime == null:
		return
	runtime.call("set_skip_mode", false)
	runtime.call("set_auto_mode", false)
	if stage_layer != null:
		stage_layer.set_skip_suppress_videos(false)
	_auto_elapsed_ms = 0.0
	_skip_accum_ms = 0.0
	hud_layer.sync_mode_buttons()


func _is_save_blocked() -> bool:
	if _in_recollection or _in_dave_sandbox:
		return true
	if runtime != null:
		if runtime.has_method("is_save_blocked") and bool(runtime.call("is_save_blocked")):
			return true
		if runtime.has_method("is_recollection_mode") and bool(runtime.call("is_recollection_mode")):
			return true
		if runtime.has_method("is_dave_sandbox_mode") and bool(runtime.call("is_dave_sandbox_mode")):
			return true
	return false


func _on_open_log_requested() -> void:
	if not _in_gameplay or choice_movie_layer.is_movie_active() or choice_movie_layer.is_eyecatch_active() or modal_layer.is_any_blocking_modal_open():
		return
	_on_stop_skip_auto()
	hud_layer.reset_gesture_state()
	_log_trigger_count += 1
	log_requested_signal.emit()
	modal_layer.log_panel.open_panel()


func _on_log_close_requested() -> void:
	modal_layer.log_panel.close_panel()


func _on_open_menu_requested() -> void:
	if not _in_gameplay or choice_movie_layer.is_movie_active() or choice_movie_layer.is_eyecatch_active() or modal_layer.is_any_blocking_modal_open():
		return
	_on_stop_skip_auto()
	hud_layer.reset_gesture_state()
	_panel_opened_from_title = false
	audio_mgr.play_sysvoice_event("menu_open")
	modal_layer.config_panel.open_panel("menu", false, _in_recollection, _in_dave_sandbox)


func _on_menu_open_save() -> void:
	if _is_save_blocked():
		modal_layer.show_toast("戴夫频道沙箱下禁止存档" if _in_dave_sandbox else "回想模式下禁止存档")
		return
	modal_layer.config_panel.close_panel()
	audio_mgr.play_sysvoice_event("save_open")
	modal_layer.save_load_panel.open_panel("save", false)


func _on_menu_open_load() -> void:
	if _is_save_blocked():
		modal_layer.show_toast("戴夫频道沙箱下禁止读档" if _in_dave_sandbox else "回想模式下禁止读档")
		return
	modal_layer.config_panel.close_panel()
	audio_mgr.play_sysvoice_event("load_open")
	modal_layer.save_load_panel.open_panel("load", _panel_opened_from_title)


func _on_preferences_changed() -> void:
	if audio_mgr != null:
		audio_mgr.refresh_volumes_from_prefs()
	if hud_layer != null:
		hud_layer.apply_preferences()
	if modal_layer != null:
		modal_layer.refresh_title_buttons()


func _on_meta_back_requested() -> void:
	if modal_layer.save_load_panel.visible:
		modal_layer.save_load_panel.close_panel()
		if _panel_opened_from_title:
			modal_layer.refresh_title_buttons()
		else:
			modal_layer.config_panel.open_panel("menu", false, _in_recollection, _in_dave_sandbox)
		return
	if modal_layer.config_panel.visible:
		modal_layer.config_panel.close_panel()
		if _panel_opened_from_title:
			modal_layer.refresh_title_buttons()
		return
	if modal_layer.log_panel.visible:
		modal_layer.log_panel.close_panel()


func _on_meta_to_title_requested() -> void:
	audio_mgr.play_sysvoice_event("to_title")
	var prefs: Dictionary = runtime.call("get_preferences")
	if bool(prefs.get("confirm_to_title", true)):
		_pending_confirm_payload = {}
		modal_layer.show_generic_confirm("to_title", "返回标题", "确定要返回标题画面吗？未保存的当前进度将丢失。", "返回标题", "取消")
	else:
		enter_title_screen()


func _on_meta_game_end_requested() -> void:
	# 决策 4：菜单内 GameEnd 确认返回标题或退出
	audio_mgr.play_sysvoice_event("exit_confirm")
	_pending_confirm_payload = {}
	if _panel_opened_from_title:
		modal_layer.show_generic_confirm("title_exit", "结束游戏", "确定要保存全局进度并退出游戏吗？", "退出游戏", "取消")
	else:
		modal_layer.show_generic_confirm("menu_game_end", "结束游戏", "请选择直接退出游戏，或先返回标题画面：", "退出游戏", "取消", "返回标题")


func _on_save_slot_requested(tab: String, slot_index: int, is_overwrite: bool) -> void:
	if _is_save_blocked():
		modal_layer.show_toast("戴夫频道沙箱下禁止存档" if _in_dave_sandbox else "回想模式下禁止存档")
		return
	var prefs: Dictionary = runtime.call("get_preferences")
	if is_overwrite and bool(prefs.get("confirm_save_overwrite", true)):
		_pending_confirm_payload = {"tab": tab, "slot_index": slot_index}
		modal_layer.show_generic_confirm("save_overwrite", "覆盖存档", "确定要覆盖槽位 %s-%02d 的存档吗？" % [tab, slot_index + 1], "覆盖保存", "取消")
	else:
		_perform_save_slot(tab, slot_index)


func _perform_save_slot(tab: String, slot_index: int) -> bool:
	var thumb: PackedByteArray = stage_layer.capture_stage_thumbnail()
	var res: Dictionary = runtime.call("save_to_slot_with_thumb", tab, slot_index, thumb)
	if bool(res.get("ok", false)):
		audio_mgr.play_sysvoice_event("save_done")
		modal_layer.save_load_panel.refresh_current_page()
		modal_layer.show_toast("已保存至槽位 %s-%02d" % [tab, slot_index + 1])
		return true
	modal_layer.show_toast(str(res.get("error_message", "存档失败")))
	return false


func _on_load_slot_requested(tab: String, slot_index: int) -> void:
	if _is_save_blocked():
		modal_layer.show_toast("戴夫频道沙箱下禁止读档" if _in_dave_sandbox else "回想模式下禁止读档")
		return
	var prefs: Dictionary = runtime.call("get_preferences")
	if bool(prefs.get("confirm_load", true)):
		_pending_confirm_payload = {"tab": tab, "slot_index": slot_index}
		modal_layer.show_generic_confirm("load_slot", "读取存档", "确定要读取槽位 %s-%02d 的进度吗？" % [tab, slot_index + 1], "读取进度", "取消")
	else:
		_perform_load_slot(tab, slot_index)


func _perform_load_slot(tab: String, slot_index: int) -> bool:
	_on_stop_skip_auto()
	var d: Dictionary = runtime.call("load_from_slot", tab, slot_index)
	if bool(d.get("ok", false)):
		modal_layer.close_all_meta_panels()
		modal_layer.hide_title()
		_panel_opened_from_title = false
		_in_recollection = false
		_in_dave_sandbox = false
		_in_gameplay = true
		hud_layer.set_ui_hidden(false)
		hud_layer.set_hud_enabled(true)
		hud_layer.apply_preferences()
		choice_movie_layer.stop_eyecatch_immediately(false)
		hud_layer.clear_fw_slots()
		stage_layer.clear_all_slots()
		_apply_vm_delta(d)
		audio_mgr.play_sysvoice_event("load_done")
		modal_layer.show_toast("已读取槽位 %s-%02d" % [tab, slot_index + 1])
		return true
	modal_layer.show_toast(str(d.get("error_message", "读档失败")))
	return false


func _on_delete_slot_requested(tab: String, slot_index: int) -> void:
	audio_mgr.play_sysvoice_event("delete_confirm")
	var prefs: Dictionary = runtime.call("get_preferences")
	if bool(prefs.get("confirm_delete", true)):
		_pending_confirm_payload = {"tab": tab, "slot_index": slot_index}
		modal_layer.show_generic_confirm("delete_slot", "删除存档", "确定要删除槽位 %s-%02d 的存档吗？" % [tab, slot_index + 1], "确认删除", "取消")
	else:
		_perform_delete_slot(tab, slot_index)


func _perform_delete_slot(tab: String, slot_index: int) -> void:
	var ok := bool(runtime.call("delete_save_slot", tab, slot_index))
	modal_layer.save_load_panel.refresh_current_page()
	modal_layer.show_toast("已删除槽位 %s-%02d" % [tab, slot_index + 1] if ok else "删除失败")


func _on_all_delete_requested() -> void:
	# All Delete 必须强制弹出确认框，绝不跳过
	audio_mgr.play_sysvoice_event("all_delete_confirm")
	_pending_confirm_payload = {}
	var norm_pages := int(_profile_meta.get("save_normal_pages", 9))
	modal_layer.show_generic_confirm(
		"all_delete",
		"清空全部存档",
		"确定要删除全部存档槽（01~%02d / QL / Auto）吗？\n全局通关、CG 鉴赏与环境设置将被完整保留。" % norm_pages,
		"全部清空",
		"取消"
	)


func _on_generic_confirm_answered(action_tag: String, choice: String) -> void:
	var payload := _pending_confirm_payload.duplicate()
	_pending_confirm_payload = {}
	if choice == "no":
		return
	match action_tag:
		"title_exit":
			if choice == "yes":
				_save_global_and_quit()
		"menu_game_end":
			if choice == "yes":
				_save_global_and_quit()
			elif choice == "alt":
				enter_title_screen()
		"to_title":
			if choice == "yes":
				enter_title_screen()
		"save_overwrite":
			if choice == "yes":
				_perform_save_slot(str(payload.get("tab", "01")), int(payload.get("slot_index", 0)))
		"load_slot":
			if choice == "yes":
				_perform_load_slot(str(payload.get("tab", "01")), int(payload.get("slot_index", 0)))
		"delete_slot":
			if choice == "yes":
				_perform_delete_slot(str(payload.get("tab", "01")), int(payload.get("slot_index", 0)))
		"all_delete":
			if choice == "yes":
				var removed := int(runtime.call("delete_all_saves"))
				modal_layer.save_load_panel.refresh_current_page()
				modal_layer.show_toast("已清空 %d 个存档槽（全局进度完好保留）" % removed)


func _on_extra_close_requested() -> void:
	modal_layer.extra_panel.close_panel()
	enter_title_screen()


func _on_extra_play_movie(movie_name: String) -> void:
	_extra_movie_playing = true
	_extra_movie_queue.clear()
	if movie_name.to_lower() == "blam001_fl":
		# 原盘 BLA_M001.cst 依次三段连播 blam001_fl -> blam001_ml -> blam001_bl
		_extra_movie_queue.append("blam001_ml")
		_extra_movie_queue.append("blam001_bl")
	modal_layer.extra_panel.visible = false
	var prefs: Dictionary = runtime.call("get_preferences")
	var skippable := bool(prefs.get("movie_skip_enabled", true))
	choice_movie_layer.play_movie(movie_name, skippable, 100)


func _on_extra_start_recollection(script_name: String, kaisou_id: int) -> void:
	if not _initialized:
		return
	modal_layer.extra_panel.visible = false
	modal_layer.hide_title()
	modal_layer.hide_jump_confirm()
	choice_movie_layer.hide_choices()
	choice_movie_layer.stop_eyecatch_immediately(false)
	hud_layer.clear_fw_slots()
	stage_layer.clear_all_slots()
	_on_stop_skip_auto()
	audio_mgr.stop_all()
	_in_recollection = true
	_in_gameplay = true
	hud_layer.set_ui_hidden(false)
	hud_layer.set_hud_enabled(true)
	hud_layer.apply_preferences()
	var delta: Dictionary = runtime.call("start_recollection", script_name, kaisou_id)
	_apply_vm_delta(delta)


## 回想沙箱原子清理并返回 Extra 原页签与 Extra BGM（零串档零残留）。
func exit_recollection_to_extra() -> void:
	_in_gameplay = false
	_in_recollection = false
	_extra_movie_playing = false
	if runtime != null:
		runtime.call("exit_recollection")
	modal_layer.close_all_meta_panels()
	modal_layer.hide_jump_confirm()
	modal_layer.hide_generic_confirm()
	choice_movie_layer.hide_choices()
	choice_movie_layer.stop_eyecatch_immediately(false)
	choice_movie_layer.stop_movie_immediately(false)
	hud_layer.clear_fw_slots()
	hud_layer.set_hud_enabled(false)
	stage_layer.clear_all_slots()
	stage_layer.set_skip_suppress_videos(false)
	audio_mgr.stop_all()
	if runtime != null and runtime.has_method("purge_unused_textures"):
		runtime.call("purge_unused_textures")
	# 精确恢复 Extra 回想原页签（recollection / hscene）与原分组/页码 + Profile 化标题曲
	modal_layer.extra_panel.open_panel("", true)
	audio_mgr.play_extra_bgm(_get_title_bgm())


func _on_quick_action(action_id: String) -> void:
	if not _in_gameplay or runtime == null:
		return
	if choice_movie_layer.is_movie_active() or choice_movie_layer.is_eyecatch_active() or modal_layer.is_any_blocking_modal_open():
		return
	var st: Dictionary = runtime.call("get_vm_state")
	match action_id:
		"voice":
			var vname := str(st.get("last_voice_name", "")).strip_edges()
			if not vname.is_empty():
				var vch := int(st.get("last_voice_channel", 11))
				audio_mgr.apply_audio_deltas([{"op": "play_voice", "name": vname, "channel_id": vch, "interrupt_prev": true}])
		"skip":
			_ctrl_hold_skip = false
			_ctrl_prev_skip_mode = false
			var new_skip := not bool(st.get("skip_mode", false))
			runtime.call("set_auto_mode", false)
			runtime.call("set_skip_mode", new_skip)
			stage_layer.set_skip_suppress_videos(new_skip)
			if new_skip:
				hud_layer.complete_typing_instantly()
			hud_layer.sync_mode_buttons()
		"auto":
			_ctrl_hold_skip = false
			_ctrl_prev_skip_mode = false
			var new_auto := not bool(st.get("auto_mode", false))
			runtime.call("set_skip_mode", false)
			runtime.call("set_auto_mode", new_auto)
			stage_layer.set_skip_suppress_videos(false)
			_auto_elapsed_ms = 0.0
			hud_layer.sync_mode_buttons()
		"save":
			if _is_save_blocked():
				modal_layer.show_toast("当前模式下禁止存档")
				return
			_on_stop_skip_auto()
			hud_layer.reset_gesture_state()
			_panel_opened_from_title = false
			audio_mgr.play_sysvoice_event("save_open")
			modal_layer.save_load_panel.open_panel("save", false)
		"next":
			_on_stop_skip_auto()
			var prefs: Dictionary = runtime.call("get_preferences")
			if bool(prefs.get("skip_jump_confirm", false)):
				_execute_jump_to_next_choice()
			else:
				audio_mgr.play_sysvoice_event("jump_confirm")
				modal_layer.show_jump_confirm(false)
		"prev":
			_on_stop_skip_auto()
			var d: Dictionary = runtime.call("step_back")
			if bool(d.get("ok", false)) and int(d.get("dirty_mask", 0)) != 0:
				_apply_vm_delta(d)
			else:
				modal_layer.show_toast("已到达可回退最早位置")
		"qsave":
			if _is_save_blocked():
				modal_layer.show_toast("当前模式下禁止快速存档")
				return
			var thumb: PackedByteArray = stage_layer.capture_stage_thumbnail()
			var ok: bool = bool(runtime.call("quick_save_with_thumb", thumb))
			if ok:
				audio_mgr.play_sysvoice_event("qsave")
			modal_layer.show_toast("快速存档已保存" if ok else "快速存档失败")
		"qload":
			if _is_save_blocked():
				modal_layer.show_toast("当前模式下禁止快速读档")
				return
			_on_stop_skip_auto()
			var d: Dictionary = runtime.call("quick_load")
			if bool(d.get("ok", false)):
				choice_movie_layer.stop_eyecatch_immediately(false)
				hud_layer.clear_fw_slots()
				stage_layer.clear_all_slots()
				_apply_vm_delta(d)
				audio_mgr.play_sysvoice_event("qload")
				modal_layer.show_toast("已读取最近快速存档")
			else:
				modal_layer.show_toast("尚无快速存档")


func _on_jump_confirm_answered(confirmed: bool, skip_next_time: bool) -> void:
	if not confirmed:
		return
	if skip_next_time and runtime != null:
		runtime.call("set_preference", "skip_jump_confirm", true)
	_execute_jump_to_next_choice()


func _execute_jump_to_next_choice() -> void:
	if runtime == null:
		return
	stage_layer.finish_transition_immediately()
	stage_layer.stop_all_stage_videos()
	var delta: Dictionary = runtime.call("jump_to_next_choice")
	_apply_vm_delta(delta)


func _on_choice_selected(choice_seq: int, option_index: int) -> void:
	if runtime == null:
		return
	var delta: Dictionary = runtime.call("submit_choice", choice_seq, option_index)
	_apply_vm_delta(delta)


func _on_movie_completed(_movie_name: String, _played: bool, _purged_bytes: int) -> void:
	if _extra_movie_playing:
		if not _extra_movie_queue.is_empty():
			var next_mv: String = str(_extra_movie_queue.pop_front())
			var prefs: Dictionary = runtime.call("get_preferences")
			var skippable := bool(prefs.get("movie_skip_enabled", true))
			choice_movie_layer.play_movie(next_mv, skippable, 100)
			return
		_extra_movie_playing = false
		modal_layer.extra_panel.open_panel("movie", true)
		audio_mgr.play_extra_bgm(_get_title_bgm())
		return
	if runtime == null or not _in_gameplay:
		return
	var delta: Dictionary = runtime.call("notify_movie_finished")
	_apply_vm_delta(delta)


func _on_eyecatch_completed(kind: String, _skipped: bool) -> void:
	if runtime == null or not _in_gameplay:
		return
	# G3 720p eyecatch 或 G1/G2 eyecatch02 / eyecatch_no_se 退场先清纯舞台与头像槽，确保新场从纯黑淡入不闪回旧背景
	var klo := kind.to_lower()
	var is_g3_ec := choice_movie_layer != null and choice_movie_layer.get_last_eyecatch_style() == "grisaia3"
	if is_g3_ec or klo == "eyecatch02" or klo == "eyecatch_no_se":
		stage_layer.clear_all_slots()
		hud_layer.clear_fw_slots()
	var delta: Dictionary = runtime.call("notify_eyecatch_finished")
	_apply_vm_delta(delta)


func _can_accept_gameplay_shortcut() -> bool:
	return (
		_initialized
		and _in_gameplay
		and not choice_movie_layer.is_choice_visible()
		and not choice_movie_layer.is_movie_active()
		and not choice_movie_layer.is_eyecatch_active()
		and not modal_layer.is_any_blocking_modal_open()
	)


func _start_ctrl_hold_skip() -> void:
	if _ctrl_hold_skip:
		return
	if hud_layer != null and hud_layer.is_ui_hidden():
		hud_layer.set_ui_hidden(false)
	var prev_skip := false
	if runtime != null and runtime.has_method("get_vm_state"):
		prev_skip = bool((runtime.call("get_vm_state") as Dictionary).get("skip_mode", false))
	_ctrl_prev_skip_mode = prev_skip
	_ctrl_hold_skip = true
	_skip_accum_ms = 0.0
	if runtime != null and _initialized:
		runtime.call("set_auto_mode", false)
		runtime.call("set_skip_mode", true)
	if audio_mgr != null:
		audio_mgr.stop_voice()
	if stage_layer != null:
		stage_layer.set_skip_suppress_videos(true)
	if hud_layer != null:
		hud_layer.sync_mode_buttons()


func _stop_ctrl_hold_skip(restore_prev: bool = true) -> void:
	if not _ctrl_hold_skip:
		return
	_ctrl_hold_skip = false
	_skip_accum_ms = 0.0
	var keep_skip := restore_prev and _ctrl_prev_skip_mode
	_ctrl_prev_skip_mode = false
	if runtime != null and _initialized:
		runtime.call("set_skip_mode", keep_skip)
	if stage_layer != null:
		stage_layer.set_skip_suppress_videos(keep_skip)
	if hud_layer != null:
		hud_layer.sync_mode_buttons()


func _input(event: InputEvent) -> void:
	if not _initialized:
		return
	if event is InputEventKey:
		var k: InputEventKey = event
		if k.keycode == KEY_CTRL:
			if k.pressed:
				if not k.echo and _can_accept_gameplay_shortcut():
					_start_ctrl_hold_skip()
					get_viewport().set_input_as_handled()
			else:
				if _ctrl_hold_skip:
					_stop_ctrl_hold_skip(true)
					get_viewport().set_input_as_handled()
			return
		if k.pressed and (k.keycode == KEY_SPACE or k.keycode == KEY_ENTER or k.keycode == KEY_KP_ENTER):
			if _can_accept_gameplay_shortcut():
				if not k.echo:
					hud_layer.trigger_primary_tap_from_shortcut()
				get_viewport().set_input_as_handled()
			return
		if k.pressed and not k.echo:
			if k.keycode == KEY_ESCAPE:
				if modal_layer.is_generic_confirm_visible():
					modal_layer.hide_generic_confirm()
					get_viewport().set_input_as_handled()
				elif modal_layer.is_jump_confirm_visible():
					modal_layer.hide_jump_confirm()
					get_viewport().set_input_as_handled()
				elif modal_layer.log_panel.visible:
					modal_layer.log_panel.close_panel()
					get_viewport().set_input_as_handled()
				elif modal_layer.save_load_panel.visible or modal_layer.config_panel.visible:
					_on_meta_back_requested()
					get_viewport().set_input_as_handled()
				elif modal_layer.short_story_panel.visible:
					_on_short_story_back_to_scenario()
					get_viewport().set_input_as_handled()
				elif modal_layer.g3_dave_select_panel.visible:
					_on_g3_dave_back_to_start_select()
					get_viewport().set_input_as_handled()
				elif modal_layer.scenario_select_panel.visible or modal_layer.g3_start_select_panel.visible:
					_on_scenario_back_to_title()
					get_viewport().set_input_as_handled()
				elif modal_layer.extra_panel.visible:
					if modal_layer.extra_panel.is_cg_fullscreen_active():
						modal_layer.extra_panel.close_cg_fullscreen()
					else:
						_on_extra_close_requested()
					get_viewport().set_input_as_handled()
				elif _in_gameplay and not choice_movie_layer.is_movie_active() and not choice_movie_layer.is_eyecatch_active():
					_on_open_menu_requested()
					get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.pressed and mb.device != InputEvent.DEVICE_ID_EMULATION:
			if mb.button_index == MOUSE_BUTTON_WHEEL_UP:
				if _can_accept_gameplay_shortcut():
					_on_open_log_requested()
					get_viewport().set_input_as_handled()
			elif mb.button_index == MOUSE_BUTTON_WHEEL_DOWN:
				if _can_accept_gameplay_shortcut():
					hud_layer.trigger_primary_tap_from_shortcut()
					get_viewport().set_input_as_handled()


func _apply_vm_delta(delta: Dictionary) -> void:
	if not bool(delta.get("ok", false)):
		return
	_auto_elapsed_ms = 0.0

	# 1. 舞台增量更新（StageLayer 渲染 bg/eg/cg/fg/pl；HudLayer 接管 fw 头像层）
	var stage_d: Variant = delta.get("stage_delta", null)
	if stage_d is Dictionary and bool(stage_d.get("changed", false)):
		var can_grab_vp := (not hud_layer.is_hud_visually_visible()) and (not choice_movie_layer.is_choice_visible()) and (not modal_layer.is_any_blocking_modal_open())
		stage_layer.apply_stage_delta(stage_d, can_grab_vp)
		hud_layer.apply_fw_stage_delta(stage_d)

	# 分支挂起自动存档已在 Rust 落盘，此处顺手补写 192×108 纯舞台缩略图（绝不重复占槽）
	if bool(delta.get("auto_save_requested", false)) and not _is_save_blocked() and runtime != null and runtime.has_method("update_latest_auto_thumbnail"):
		var auto_thumb: PackedByteArray = stage_layer.capture_stage_thumbnail()
		if auto_thumb.size() > 0:
			runtime.call("update_latest_auto_thumbnail", auto_thumb)

	# 2. 音频增量更新（线性淡入淡出 + 26 路角色音量）
	var audio_arr: Variant = delta.get("audio_deltas", [])
	if audio_arr is Array and not audio_arr.is_empty():
		audio_mgr.apply_audio_deltas(audio_arr)

	# 3. 富文本 / NVL / Ruby 对白更新与 meswnd02 窗口模式同步
	hud_layer.sync_window_mode_from_delta(delta)
	var dirty_mask := int(delta.get("dirty_mask", 0))
	var state_str := str(delta.get("state", "idle"))
	if (dirty_mask & (1 << 1)) != 0 or (dirty_mask & (1 << 4)) != 0 or state_str == "waiting_click":
		hud_layer.apply_dialogue_delta(delta)

	# 4. 分支 / 影片 / Eyecatch 过场 / 终局回标题
	match state_str:
		"waiting_choice":
			_on_stop_skip_auto()
			hud_layer.reset_gesture_state()
			var seq := int(delta.get("choice_seq", 0))
			var opts: Array = delta.get("choices", [])
			var cfes := str(delta.get("choice_fes", ""))
			choice_movie_layer.show_choices(seq, opts, cfes)
		"waiting_movie":
			_on_stop_skip_auto()
			hud_layer.reset_gesture_state()
			choice_movie_layer.hide_choices()
			stage_layer.stop_all_stage_videos()
			var mname := str(delta.get("movie_name", ""))
			var prefs: Dictionary = runtime.call("get_preferences")
			var mskip := bool(delta.get("movie_skippable", true)) and bool(prefs.get("movie_skip_enabled", true))
			var mvol := int(delta.get("movie_volume", 100))
			choice_movie_layer.play_movie(mname, mskip, mvol)
		"waiting_eyecatch":
			_on_stop_skip_auto()
			hud_layer.reset_gesture_state()
			choice_movie_layer.hide_choices()
			stage_layer.stop_all_stage_videos()
			var ec_var: Variant = delta.get("eyecatch", null)
			if ec_var is Dictionary:
				choice_movie_layer.play_eyecatch(ec_var)
			else:
				call_deferred("_on_eyecatch_completed", "", true)
		"waiting_fes":
			# 屏蔽 PC 外链 award.fes 与桌面特典 export，其他轻量过场事件自动推进
			call_deferred("_advance_fes_automatically")
		"ended_recollection":
			exit_recollection_to_extra()
		"ended_to_dave_select":
			exit_dave_to_select()
		"ended_to_title":
			if _in_recollection:
				exit_recollection_to_extra()
			elif _in_dave_sandbox:
				exit_dave_to_select()
			elif _return_to_short_stories:
				return_to_short_story_select()
			else:
				enter_title_screen()
		_:
			choice_movie_layer.hide_choices()

	hud_layer.sync_mode_buttons()
	delta_applied.emit(delta)


func _advance_fes_automatically() -> void:
	if _in_gameplay and runtime != null:
		var d: Dictionary = runtime.call("advance_click")
		_apply_vm_delta(d)


func _process(delta: float) -> void:
	if _smoke_exit_remaining > 0.0:
		_smoke_exit_remaining -= delta
		if _smoke_exit_remaining <= 0.0:
			print("[BAT_SMOKE_OK] initialized=%s title_visible=%s byoa_guide_visible=%s in_gameplay=%s" % [
				str(_initialized),
				str(modal_layer != null and modal_layer.is_title_visible()),
				str(modal_layer != null and modal_layer.is_byoa_guide_visible()),
				str(_in_gameplay),
			])
			get_tree().quit(0)
			return
	if not _initialized or not _in_gameplay:
		_stop_ctrl_hold_skip(false)
		return
	if choice_movie_layer.is_movie_active() or choice_movie_layer.is_eyecatch_active() or modal_layer.is_any_blocking_modal_open():
		_stop_ctrl_hold_skip(false)
		return
	if _ctrl_hold_skip and choice_movie_layer.is_choice_visible():
		_stop_ctrl_hold_skip(false)

	var st: Dictionary = runtime.call("get_vm_state")
	var state_str := str(st.get("state", "idle"))
	var dt_ms := int(round(delta * 1000.0))

	# 每帧推进舞台持续循环动效（mcmove / mcarc / mcscalecos）与 pl 父子 2D 仿射变换
	if bool(st.get("has_active_stage_anims", false)) and runtime.has_method("tick_stage_animations"):
		var anim_d: Dictionary = runtime.call("tick_stage_animations", maxi(dt_ms, 1))
		if bool(anim_d.get("changed", false)):
			stage_layer.apply_stage_delta(anim_d, false)
			hud_layer.apply_fw_stage_delta(anim_d)

	if state_str == "waiting_timer":
		if _ctrl_hold_skip:
			stage_layer.finish_transition_immediately()
			var d_fast: Dictionary = runtime.call("advance_click")
			_apply_vm_delta(d_fast)
			return
		var d: Dictionary = runtime.call("tick", maxi(dt_ms, 1))
		if int(d.get("dirty_mask", 0)) != 0 or str(d.get("state", "")) != "waiting_timer":
			_apply_vm_delta(d)
		return

	if state_str == "waiting_click":
		if _ctrl_hold_skip:
			var cprefs: Dictionary = runtime.call("get_preferences")
			var cskip_interval := float(cprefs.get("skip_speed_ms", 35))
			_skip_accum_ms += delta * 1000.0
			if _skip_accum_ms >= cskip_interval:
				_skip_accum_ms = 0.0
				stage_layer.finish_transition_immediately()
				hud_layer.complete_typing_instantly()
				var d_ctrl: Dictionary = runtime.call("advance_click")
				_apply_vm_delta(d_ctrl)
		elif bool(st.get("skip_mode", false)):
			var sprefs: Dictionary = runtime.call("get_preferences")
			var skip_interval := float(sprefs.get("skip_speed_ms", 35))
			_skip_accum_ms += delta * 1000.0
			if _skip_accum_ms >= skip_interval:
				_skip_accum_ms = 0.0
				hud_layer.complete_typing_instantly()
				var d: Dictionary = runtime.call("tick", int(round(skip_interval)))
				if int(d.get("dirty_mask", 0)) != 0 or str(d.get("state", "")) != "waiting_click":
					_apply_vm_delta(d)
				else:
					hud_layer.sync_mode_buttons()
		elif bool(st.get("auto_mode", false)):
			if hud_layer.is_waiting_inline_click() and not stage_layer.is_transition_active():
				_auto_elapsed_ms += delta * 1000.0
				var prefs_inline: Dictionary = runtime.call("get_preferences")
				var wait_inline_ms := float(prefs_inline.get("auto_wait_ms", 1800))
				if _auto_elapsed_ms >= wait_inline_ms:
					_auto_elapsed_ms = 0.0
					hud_layer.resume_inline_click()
			elif hud_layer.is_typing_complete() and not audio_mgr.is_voice_playing() and not stage_layer.is_transition_active():
				_auto_elapsed_ms += delta * 1000.0
				var prefs: Dictionary = runtime.call("get_preferences")
				var wait_ms := float(prefs.get("auto_wait_ms", 1800))
				if _auto_elapsed_ms >= wait_ms:
					_auto_elapsed_ms = 0.0
					var d: Dictionary = runtime.call("advance_click")
					_apply_vm_delta(d)
			else:
				_auto_elapsed_ms = 0.0


func _notification(what: int) -> void:
	match what:
		NOTIFICATION_APPLICATION_PAUSED, NOTIFICATION_APPLICATION_FOCUS_OUT:
			_stop_ctrl_hold_skip(true)
			if hud_layer != null:
				hud_layer.reset_gesture_state()
			if audio_mgr != null:
				audio_mgr.pause_all_for_lifecycle()
			if choice_movie_layer != null:
				choice_movie_layer.set_movie_paused(true)
			if stage_layer != null:
				stage_layer.set_stage_videos_paused(true)
			if runtime != null and _initialized:
				runtime.call("save_global_state")
		NOTIFICATION_APPLICATION_RESUMED, NOTIFICATION_APPLICATION_FOCUS_IN:
			if OS.has_feature("ios") or OS.get_name() == "iOS":
				DisplayServer.screen_set_orientation(DisplayServer.SCREEN_SENSOR_LANDSCAPE)
			if _awaiting_byoa and not _initialized:
				_attempt_boot_with_byoa_preflight(false, true)
			if audio_mgr != null:
				audio_mgr.resume_all_from_lifecycle()
			if choice_movie_layer != null:
				choice_movie_layer.set_movie_paused(false)
			if stage_layer != null:
				stage_layer.set_stage_videos_paused(false)
		NOTIFICATION_OS_MEMORY_WARNING:
			if runtime != null and _initialized:
				runtime.call("purge_unused_textures")


func _on_runtime_error(code: String, message: String) -> void:
	var line := "[%s] %s" % [code, message]
	_runtime_errors.append(line)
	push_error("Cs2RuntimeError: " + line)


func get_debug_summary() -> Dictionary:
	return {
		"initialized": _initialized,
		"in_gameplay": _in_gameplay,
		"log_trigger_count": _log_trigger_count,
		"runtime_errors": _runtime_errors.duplicate(),
		"vm_state": runtime.call("get_vm_state") if runtime != null and _initialized else {},
		"stage_pool": stage_layer.get_pool_stats() if stage_layer != null else {},
		"stage_videos": stage_layer.get_video_pool_stats() if stage_layer != null else {},
		"fw_0": hud_layer.get_fw_debug_state("fw_0") if hud_layer != null else {},
		"typewriter": hud_layer.get_typewriter_state() if hud_layer != null else {},
		"eyecatch": choice_movie_layer.get_eyecatch_debug_state() if choice_movie_layer != null else {},
		"movie": choice_movie_layer.get_movie_debug_state() if choice_movie_layer != null else {},
		"dave_select": choice_movie_layer.get_dave_debug_state() if choice_movie_layer != null else {},
		"profile_meta": _profile_meta.duplicate(true),
	}
