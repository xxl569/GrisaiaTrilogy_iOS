extends CanvasLayer
class_name ChoiceAndMovieLayer
## 第三层分支选项与过场视频层（CanvasLayer 20）：
## 1. fselect 分支选项面板（预分配固定 8 按钮池，加载 sel2.hg3/sys_sel.hg3 贴图，激活时 STOP 全屏防穿透）；
## 2. 全屏 VideoStreamPlayer 播放 .ogv：
##    - 起播前强制调用 Cs2Runtime.purge_unused_textures() 并暂停 BGM；
##    - 缺失 .ogv 时平滑跳过绝不卡死；
##    - 播完或点击跳过后立刻将 video_player.stream = null 释放解码器缓冲。

signal choice_selected(choice_seq: int, option_index: int)
signal movie_completed(movie_name: String, played: bool, purged_bytes: int)
signal eyecatch_completed(kind: String, skipped: bool)

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const MAX_CHOICE_BUTTONS := 8
const SKIP_DEBOUNCE_MS := 300

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null

# 分支选项层
var _choice_blocker: Control = null
var _choice_vbox: VBoxContainer = null
var _choice_buttons: Array[Button] = []
var _active_choice_seq: int = -1
var _choice_submitting: bool = false
var _choice_tex_normal: Texture2D = null
var _choice_tex_hover: Texture2D = null

# 影片播放层
var _movie_overlay: ColorRect = null
var _video_player: VideoStreamPlayer = null
var _movie_skip_hint: Label = null
var _movie_active: bool = false
var _movie_name: String = ""
var _movie_skippable: bool = true
var _movie_started_ms: int = 0
var _movie_press_started: bool = false
var _movie_touch_idx: int = -1
var _last_purge_freed_bytes: int = 0
var _movie_played_count: int = 0

# Eyecatch 过场演出层（全固定预分配节点，0 add_child；Non-LRU 纹理离场归零）
var _ec_overlay: ColorRect = null
var _ec_stage: Control = null
var _ec_pl0: Control = null
var _ec_bg_rect: TextureRect = null
var _ec_ebg0_rect: TextureRect = null
var _ec_pl1: Control = null
var _ec_ebg1_rect: TextureRect = null
var _ec_digit_rects: Dictionary = {} # key -> TextureRect (min0, min1, hr0, hr1, day0, day1, mon0, mon1, year0, year1)
var _ec_pl2: Control = null
var _ec_hamon_rect: TextureRect = null
var _ec_hamonbg_rect: TextureRect = null
var _ec_pl3: Control = null
var _ec_place_rect: TextureRect = null
var _ec_card_rect: TextureRect = null

var _ec_active: bool = false
var _ec_kind: String = ""
var _ec_elapsed: float = 0.0
var _ec_started_ms: int = 0
var _ec_press_started: bool = false
var _ec_touch_idx: int = -1
var _ec_hamon_frame: int = -1
var _ec_datedisp_started: bool = false
var _ec_placedisp_started: bool = false
var _ec_fadeout_started: bool = false
var _ec_fadeout_start_t: float = 0.0
var _ec_played_count: int = 0


func _ready() -> void:
	layer = 20
	_font = load(FONT_PATH)
	_build_choice_ui()
	_build_eyecatch_ui()
	_build_movie_ui()


func _build_choice_ui() -> void:
	_choice_blocker = Control.new()
	_choice_blocker.name = "ChoiceBlocker"
	_choice_blocker.mouse_filter = Control.MOUSE_FILTER_STOP
	_choice_blocker.visible = false
	_choice_blocker.gui_input.connect(func(ev: InputEvent) -> void:
		if ev is InputEventMouseButton or ev is InputEventScreenTouch:
			get_viewport().set_input_as_handled()
	)
	add_child(_choice_blocker)
	_choice_blocker.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var dim := ColorRect.new()
	dim.name = "ChoiceDim"
	dim.color = Color(0.0, 0.0, 0.0, 0.35)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_choice_blocker.add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var center := CenterContainer.new()
	center.name = "ChoiceCenter"
	center.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_choice_blocker.add_child(center)
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_choice_vbox = VBoxContainer.new()
	_choice_vbox.name = "ChoiceVBox"
	_choice_vbox.add_theme_constant_override("separation", 14)
	_choice_vbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
	center.add_child(_choice_vbox)

	# 预分配 8 个固定分支按钮，运行期零 add_child
	for i in range(MAX_CHOICE_BUTTONS):
		var btn := Button.new()
		btn.name = "ChoiceBtn_%d" % i
		btn.custom_minimum_size = Vector2(560.0, 56.0)
		btn.visible = false
		btn.mouse_filter = Control.MOUSE_FILTER_STOP
		btn.focus_mode = Control.FOCUS_NONE
		if _font != null:
			btn.add_theme_font_override("font", _font)
		btn.add_theme_font_size_override("font_size", 21)
		btn.add_theme_color_override("font_color", Color(0.98, 0.98, 1.0, 1.0))
		btn.add_theme_color_override("font_hover_color", Color(1.0, 0.92, 0.48, 1.0))
		btn.add_theme_color_override("font_outline_color", Color(0.05, 0.05, 0.08, 0.95))
		btn.add_theme_constant_override("outline_size", 3)
		_apply_choice_btn_fallback_style(btn)
		btn.gui_input.connect(_on_choice_btn_gui_input.bind(i))
		_choice_vbox.add_child(btn)
		_choice_buttons.append(btn)


func _apply_choice_btn_fallback_style(btn: Button) -> void:
	var n := StyleBoxFlat.new()
	n.bg_color = Color(0.08, 0.11, 0.18, 0.88)
	n.border_color = Color(0.80, 0.84, 0.94, 0.78)
	n.set_border_width_all(2)
	n.set_corner_radius_all(6)

	var h := n.duplicate()
	h.bg_color = Color(0.20, 0.27, 0.42, 0.94)
	h.border_color = Color(1.0, 0.88, 0.45, 0.95)

	var p := h.duplicate()
	p.bg_color = Color(0.32, 0.40, 0.56, 0.98)

	btn.add_theme_stylebox_override("normal", n)
	btn.add_theme_stylebox_override("hover", h)
	btn.add_theme_stylebox_override("pressed", p)


func _make_ec_rect(node_name: String) -> TextureRect:
	var tr := TextureRect.new()
	tr.name = node_name
	tr.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	tr.stretch_mode = TextureRect.STRETCH_SCALE
	tr.mouse_filter = Control.MOUSE_FILTER_IGNORE
	tr.visible = false
	return tr


func _build_eyecatch_ui() -> void:
	_ec_overlay = ColorRect.new()
	_ec_overlay.name = "EyecatchOverlay"
	_ec_overlay.color = Color(0.0, 0.0, 0.0, 1.0)
	_ec_overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	_ec_overlay.visible = false
	_ec_overlay.gui_input.connect(_on_eyecatch_overlay_gui_input)
	add_child(_ec_overlay)
	_ec_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_ec_stage = Control.new()
	_ec_stage.name = "EyecatchStage"
	_ec_stage.position = Vector2.ZERO
	_ec_stage.size = Vector2(1024.0, 576.0)
	_ec_stage.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ec_overlay.add_child(_ec_stage)

	# pl[0]：背景 $str50 + e_bg[0]
	_ec_pl0 = Control.new()
	_ec_pl0.name = "EcPl0"
	_ec_pl0.size = Vector2(1024.0, 576.0)
	_ec_pl0.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ec_stage.add_child(_ec_pl0)

	_ec_bg_rect = _make_ec_rect("EcBg")
	_ec_bg_rect.size = Vector2(1024.0, 576.0)
	_ec_pl0.add_child(_ec_bg_rect)

	_ec_ebg0_rect = _make_ec_rect("EcEBg0")
	_ec_ebg0_rect.size = Vector2(1024.0, 576.0)
	_ec_pl0.add_child(_ec_ebg0_rect)

	# pl[1]：左侧斜切时间底板 e_bg[1] + 10 位数字（BASE=(0,0) X 轴展开）
	_ec_pl1 = Control.new()
	_ec_pl1.name = "EcPl1"
	_ec_pl1.size = Vector2(1024.0, 576.0)
	_ec_pl1.pivot_offset = Vector2(0.0, 0.0)
	_ec_pl1.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ec_stage.add_child(_ec_pl1)

	_ec_ebg1_rect = _make_ec_rect("EcEBg1")
	_ec_pl1.add_child(_ec_ebg1_rect)

	for dk in ["year1", "year0", "mon1", "mon0", "day1", "day0", "hr1", "hr0", "min1", "min0"]:
		var drect := _make_ec_rect("EcDigit_%s" % dk)
		_ec_pl1.add_child(drect)
		_ec_digit_rects[dk] = drect

	# pl[2]：26 帧白色圆弧波纹 hamon + hamonbg
	_ec_pl2 = Control.new()
	_ec_pl2.name = "EcPl2"
	_ec_pl2.size = Vector2(1024.0, 576.0)
	_ec_pl2.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ec_stage.add_child(_ec_pl2)

	_ec_hamon_rect = _make_ec_rect("EcHamon")
	_ec_pl2.add_child(_ec_hamon_rect)

	_ec_hamonbg_rect = _make_ec_rect("EcHamonBg")
	_ec_pl2.add_child(_ec_hamonbg_rect)

	# pl[3]：地点标题（BASE=(512,0) X 轴展开）
	_ec_pl3 = Control.new()
	_ec_pl3.name = "EcPl3"
	_ec_pl3.size = Vector2(1024.0, 576.0)
	_ec_pl3.pivot_offset = Vector2(512.0, 0.0)
	_ec_pl3.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ec_stage.add_child(_ec_pl3)

	_ec_place_rect = _make_ec_rect("EcPlace")
	_ec_pl3.add_child(_ec_place_rect)

	# 单卡模式（eyecatch / eyecatch_no_se）
	_ec_card_rect = _make_ec_rect("EcCard")
	_ec_card_rect.size = Vector2(1024.0, 576.0)
	_ec_stage.add_child(_ec_card_rect)


func _build_movie_ui() -> void:
	_movie_overlay = ColorRect.new()
	_movie_overlay.name = "MovieOverlay"
	_movie_overlay.color = Color(0.0, 0.0, 0.0, 1.0)
	_movie_overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	_movie_overlay.visible = false
	_movie_overlay.gui_input.connect(_on_movie_overlay_gui_input)
	add_child(_movie_overlay)
	_movie_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_video_player = VideoStreamPlayer.new()
	_video_player.name = "MovieVideoPlayer"
	_video_player.expand = true
	_video_player.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_video_player.finished.connect(_on_video_finished)
	_movie_overlay.add_child(_video_player)
	_video_player.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_movie_skip_hint = Label.new()
	_movie_skip_hint.name = "MovieSkipHint"
	_movie_skip_hint.text = "点击画面跳过影片"
	_movie_skip_hint.anchor_left = 1.0
	_movie_skip_hint.anchor_top = 1.0
	_movie_skip_hint.anchor_right = 1.0
	_movie_skip_hint.anchor_bottom = 1.0
	_movie_skip_hint.offset_left = -244.0
	_movie_skip_hint.offset_top = -42.0
	_movie_skip_hint.offset_right = -24.0
	_movie_skip_hint.offset_bottom = -14.0
	_movie_skip_hint.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_movie_skip_hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_movie_skip_hint.add_theme_font_override("font", _font)
	_movie_skip_hint.add_theme_font_size_override("font_size", 14)
	_movie_skip_hint.add_theme_color_override("font_color", Color(1.0, 1.0, 1.0, 0.65))
	_movie_skip_hint.add_theme_color_override("font_outline_color", Color(0.0, 0.0, 0.0, 0.9))
	_movie_skip_hint.add_theme_constant_override("outline_size", 2)
	_movie_overlay.add_child(_movie_skip_hint)


func setup(runtime_node: Node, audio_mgr: Node) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_load_vfs_choice_textures()


func _load_vfs_choice_textures() -> void:
	if _runtime == null or not _runtime.has_method("load_ui_hg3_entry"):
		return
	var n_res: Dictionary = _runtime.call("load_ui_hg3_entry", "sel2", 100)
	if not bool(n_res.get("ok", false)):
		n_res = _runtime.call("load_ui_hg3_entry", "sys_sel", 0)
	var h_res: Dictionary = _runtime.call("load_ui_hg3_entry", "sel2", 300)
	if not bool(h_res.get("ok", false)):
		h_res = _runtime.call("load_ui_hg3_entry", "sys_sel", 2)

	if bool(n_res.get("ok", false)):
		_choice_tex_normal = n_res.get("texture", null)
	if bool(h_res.get("ok", false)):
		_choice_tex_hover = h_res.get("texture", null)

	if _choice_tex_normal != null:
		var sn := StyleBoxTexture.new()
		sn.texture = _choice_tex_normal
		var sh := StyleBoxTexture.new()
		sh.texture = _choice_tex_hover if _choice_tex_hover != null else _choice_tex_normal
		for btn in _choice_buttons:
			btn.add_theme_stylebox_override("normal", sn)
			btn.add_theme_stylebox_override("hover", sh)
			btn.add_theme_stylebox_override("pressed", sh)


func show_choices(choice_seq: int, options: Array) -> void:
	_active_choice_seq = choice_seq
	_choice_submitting = false
	for i in range(MAX_CHOICE_BUTTONS):
		var btn := _choice_buttons[i]
		if i < options.size() and options[i] is Dictionary:
			var opt: Dictionary = options[i]
			btn.text = str(opt.get("label", "选项 %d" % (i + 1)))
			btn.visible = true
		else:
			btn.visible = false
	_choice_blocker.visible = true


func hide_choices() -> void:
	_choice_blocker.visible = false
	_active_choice_seq = -1
	_choice_submitting = false
	for btn in _choice_buttons:
		btn.visible = false


func is_choice_visible() -> bool:
	return _choice_blocker != null and _choice_blocker.visible


func _on_choice_btn_gui_input(event: InputEvent, idx: int) -> void:
	var clicked := false
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		# 忽略 iOS/移动端由触控自动仿真的鼠标事件，严防单次轻点双重触发
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.button_index == MOUSE_BUTTON_LEFT and mb.pressed:
			clicked = true
	elif event is InputEventScreenTouch:
		var st: InputEventScreenTouch = event
		if st.pressed:
			clicked = true
	if clicked:
		get_viewport().set_input_as_handled()
		if not _choice_submitting and _active_choice_seq >= 0:
			_choice_submitting = true
			var seq := _active_choice_seq
			hide_choices()
			choice_selected.emit(seq, idx)


func get_choice_button_global_rect(idx: int) -> Rect2:
	if idx >= 0 and idx < _choice_buttons.size() and _choice_buttons[idx].visible:
		return _choice_buttons[idx].get_global_rect()
	return Rect2()


## 播放过场视频（.ogv）：
## 1. 起播前强制调用 Cs2Runtime.purge_unused_textures() 释放非活跃纹理；
## 2. 暂停 BGM；
## 3. 若 .ogv 缺失则平滑跳过绝不卡死；
## 4. 播完或点击跳过立即将 video_player.stream = null 释放解码器缓冲。
func play_movie(movie_name: String, skippable: bool, vol_percent: int) -> void:
	if _movie_active:
		stop_movie_immediately(false)

	_movie_name = movie_name
	_movie_skippable = skippable

	# 起播前强制回收未引用 GPU/CPU 纹理，严守 iPhone 8 Plus 内存水位
	_last_purge_freed_bytes = 0
	if _runtime != null and _runtime.has_method("purge_unused_textures"):
		_last_purge_freed_bytes = int(_runtime.call("purge_unused_textures"))
	print("[Movie] 起播前 purge_unused_textures 回收 %d 字节 (movie=%s)" % [_last_purge_freed_bytes, movie_name])

	if _audio_mgr != null and _audio_mgr.has_method("pause_for_movie"):
		_audio_mgr.call("pause_for_movie")

	var ogv_path := ""
	if _runtime != null and _runtime.has_method("resolve_movie_ogv_path"):
		ogv_path = str(_runtime.call("resolve_movie_ogv_path", movie_name))

	if ogv_path.is_empty() or not FileAccess.file_exists(ogv_path):
		push_warning("[Movie] 未找到对应 .ogv 文件，安全平滑跳过: %s" % movie_name)
		if _audio_mgr != null and _audio_mgr.has_method("resume_after_movie"):
			_audio_mgr.call("resume_after_movie")
		call_deferred("_emit_movie_completed", movie_name, false, _last_purge_freed_bytes)
		return

	var stream := VideoStreamTheora.new()
	stream.file = ogv_path
	_video_player.stream = stream
	if _audio_mgr != null and _audio_mgr.has_method("get_effective_movie_db"):
		_video_player.volume_db = float(_audio_mgr.call("get_effective_movie_db", vol_percent))
	else:
		_video_player.volume_db = 0.0
	_video_player.paused = false
	_movie_skip_hint.visible = skippable
	_movie_overlay.visible = true
	_movie_active = true
	_movie_started_ms = Time.get_ticks_msec()
	_movie_press_started = false
	_movie_touch_idx = -1
	_movie_played_count += 1
	_video_player.play()


func _emit_movie_completed(mname: String, played: bool, freed: int) -> void:
	movie_completed.emit(mname, played, freed)


func _on_movie_overlay_gui_input(event: InputEvent) -> void:
	if not _movie_active:
		return
	# 坑 4：严格拦截 iOS 模拟鼠标事件 + 300ms 防抖 + 按下起点校验（has_start），杜绝上一句抬起事件误跳影片
	var elapsed_ms := Time.get_ticks_msec() - _movie_started_ms
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.button_index == MOUSE_BUTTON_LEFT:
			get_viewport().set_input_as_handled()
			if mb.pressed:
				if elapsed_ms >= SKIP_DEBOUNCE_MS:
					_movie_press_started = true
					_movie_touch_idx = -1
			else:
				if _movie_press_started and _movie_touch_idx == -1:
					_movie_press_started = false
					if elapsed_ms >= SKIP_DEBOUNCE_MS and _movie_skippable:
						stop_movie_immediately(true)
	elif event is InputEventScreenTouch:
		var st: InputEventScreenTouch = event
		get_viewport().set_input_as_handled()
		if st.pressed:
			if elapsed_ms >= SKIP_DEBOUNCE_MS and not _movie_press_started:
				_movie_press_started = true
				_movie_touch_idx = st.index
		else:
			if _movie_press_started and _movie_touch_idx == st.index:
				_movie_press_started = false
				_movie_touch_idx = -1
				if elapsed_ms >= SKIP_DEBOUNCE_MS and _movie_skippable:
					stop_movie_immediately(true)


func _on_video_finished() -> void:
	if _movie_active:
		stop_movie_immediately(true)


func stop_movie_immediately(notify_vm: bool) -> void:
	var mname := _movie_name
	var freed := _last_purge_freed_bytes
	_movie_active = false
	_movie_name = ""
	_movie_press_started = false
	_movie_touch_idx = -1
	if _video_player != null:
		_video_player.stop()
		# 播完或跳过后立刻置 null 释放 Theora/Vorbis 解码缓冲
		_video_player.stream = null
	if _movie_overlay != null:
		_movie_overlay.visible = false
	if _audio_mgr != null and _audio_mgr.has_method("resume_after_movie"):
		_audio_mgr.call("resume_after_movie")
	if notify_vm:
		movie_completed.emit(mname, true, freed)


func set_movie_paused(paused: bool) -> void:
	if _movie_active and _video_player != null:
		_video_player.paused = paused


func is_movie_active() -> bool:
	return _movie_active


func get_movie_debug_state() -> Dictionary:
	return {
		"active": _movie_active,
		"movie_name": _movie_name,
		"stream_is_null": _video_player == null or _video_player.stream == null,
		"last_purge_freed_bytes": _last_purge_freed_bytes,
		"played_count": _movie_played_count,
	}


func _exit_tree() -> void:
	stop_eyecatch_immediately(false)
	stop_movie_immediately(false)


## 按 eyecatch02.fes 原厂规则拆解两位数字（返回 [ones_idx, tens_idx]，范围 0..10，10 表示 '-' 占位）。
func _split_ec_digits(val: int, is_year: bool) -> Array[int]:
	if is_year:
		if val >= 110 or val < 0:
			return [10, 10]
		if val >= 100:
			return [10, clampi(val - 100, 0, 10)]
		var ones := val % 10
		var tens := mini(val / 10, 5)
		return [ones, tens]
	if val >= 60 or val < 0:
		return [10, 10]
	return [val % 10, clampi(val / 10, 0, 5)]


func _bind_ec_entry(rect: TextureRect, slot_tag: String, entry_id: int) -> bool:
	if _runtime == null or not _runtime.has_method("load_eyecatch_entry"):
		return false
	var res: Dictionary = _runtime.call("load_eyecatch_entry", slot_tag, "eyecatch", entry_id)
	if not bool(res.get("ok", false)):
		rect.texture = null
		rect.visible = false
		return false
	var tex: Texture2D = res.get("texture", null)
	if tex == null:
		rect.texture = null
		rect.visible = false
		return false
	rect.texture = tex
	rect.position = Vector2(float(res.get("offset_x", 0)), float(res.get("offset_y", 0)))
	rect.size = Vector2(float(res.get("width", tex.get_width())), float(res.get("height", tex.get_height())))
	rect.visible = true
	return true


## 启动原版 Eyecatch 过场演出（覆盖 eyecatch02 / eyecatch / eyecatch_no_se）。
func play_eyecatch(ec_dict: Dictionary) -> void:
	if _ec_active:
		stop_eyecatch_immediately(false)
	if _runtime == null:
		call_deferred("_emit_eyecatch_completed", str(ec_dict.get("kind", "")), false)
		return

	# 自适应逻辑画布比例（G1/G2 1024x576 为 1:1，G3 1280x720 自动缩放 1.25x）
	var vp_sz := get_viewport().get_visible_rect().size if get_viewport() != null else Vector2(1024.0, 576.0)
	if vp_sz.x > 0.0 and vp_sz.y > 0.0:
		_ec_stage.scale = Vector2(vp_sz.x / 1024.0, vp_sz.y / 576.0)

	_ec_kind = str(ec_dict.get("kind", "eyecatch02")).to_lower()
	_ec_elapsed = 0.0
	_ec_hamon_frame = -1
	_ec_datedisp_started = false
	_ec_placedisp_started = false
	_ec_fadeout_started = false
	_ec_fadeout_start_t = 0.0
	_ec_played_count += 1

	_clear_ec_visuals_only()

	if _ec_kind == "eyecatch02":
		# 1. 背景 $str50 + e_bg[0]
		var bg_name := str(ec_dict.get("bg_name", "")).strip_edges()
		if not bg_name.is_empty() and _runtime.has_method("load_eyecatch_bg"):
			var bg_res: Dictionary = _runtime.call("load_eyecatch_bg", bg_name)
			if bool(bg_res.get("ok", false)):
				var btex: Texture2D = bg_res.get("texture", null)
				if btex != null:
					_ec_bg_rect.texture = btex
					_ec_bg_rect.position = Vector2.ZERO
					_ec_bg_rect.size = Vector2(1024.0, 576.0)
					_ec_bg_rect.visible = true
		_bind_ec_entry(_ec_ebg0_rect, "ebg0", 0)
		_bind_ec_entry(_ec_ebg1_rect, "ebg1", 1)

		# 2. 日期与时间数字（严格对齐 eyecatch02.fes #START）
		var d_min := _split_ec_digits(int(ec_dict.get("minute", 0)), false)
		var d_hr := _split_ec_digits(int(ec_dict.get("hour", 0)), false)
		var d_day := _split_ec_digits(int(ec_dict.get("day", 0)), false)
		var d_mon := _split_ec_digits(int(ec_dict.get("month", 0)), false)
		var d_yr := _split_ec_digits(int(ec_dict.get("year", 0)), true)
		_bind_ec_entry(_ec_digit_rects["min0"], "min0", 100 + d_min[0])
		_bind_ec_entry(_ec_digit_rects["min1"], "min1", 200 + d_min[1])
		_bind_ec_entry(_ec_digit_rects["hr0"], "hr0", 300 + d_hr[0])
		_bind_ec_entry(_ec_digit_rects["hr1"], "hr1", 400 + d_hr[1])
		_bind_ec_entry(_ec_digit_rects["day0"], "day0", 500 + d_day[0])
		_bind_ec_entry(_ec_digit_rects["day1"], "day1", 600 + d_day[1])
		_bind_ec_entry(_ec_digit_rects["mon0"], "mon0", 700 + d_mon[0])
		_bind_ec_entry(_ec_digit_rects["mon1"], "mon1", 800 + d_mon[1])
		_bind_ec_entry(_ec_digit_rects["year0"], "year0", 900 + d_yr[0])
		_bind_ec_entry(_ec_digit_rects["year1"], "year1", 950 + d_yr[1])

		# 3. 地点文字（1000 + place_id，完整覆盖 UPDATE01.INT/eyecatch.hg3 全部 33 个地点 1000..1032）
		var pid := maxi(int(ec_dict.get("place_id", 0)), 0)
		_bind_ec_entry(_ec_place_rect, "place", 1000 + pid)
		_bind_ec_entry(_ec_hamonbg_rect, "hamonbg", 1106)
		_ec_hamonbg_rect.visible = false

		_ec_pl0.visible = true
		_ec_pl0.modulate = Color(1.0, 1.0, 1.0, 0.0)
		_ec_pl1.visible = false
		_ec_pl1.scale = Vector2(0.0, 1.0)
		_ec_pl1.modulate = Color(1.0, 1.0, 1.0, 0.0)
		_ec_pl2.visible = true
		_ec_pl2.modulate = Color(1.0, 1.0, 1.0, 1.0)
		_ec_pl3.visible = false
		_ec_pl3.scale = Vector2(0.1, 1.0)
		_ec_pl3.modulate = Color(1.0, 1.0, 1.0, 0.0)
		_ec_card_rect.visible = false
	else:
		# eyecatch / eyecatch_no_se：随机卡片 0..5 + 可选 se906；若封包仅含部分卡片 ID（如 G1 仅含 0/1）则自动安全回退防黑屏
		var cidx := clampi(int(ec_dict.get("card_index", 0)), 0, 5)
		if not _bind_ec_entry(_ec_card_rect, "card", cidx):
			if cidx != 0:
				_bind_ec_entry(_ec_card_rect, "card", 0)
		var bg_name := str(ec_dict.get("bg_name", "")).strip_edges()
		if not bg_name.is_empty() and _runtime.has_method("load_eyecatch_bg"):
			var bg_res: Dictionary = _runtime.call("load_eyecatch_bg", bg_name)
			if bool(bg_res.get("ok", false)):
				var btex: Texture2D = bg_res.get("texture", null)
				if btex != null:
					_ec_bg_rect.texture = btex
					_ec_bg_rect.position = Vector2.ZERO
					_ec_bg_rect.size = Vector2(1024.0, 576.0)
					_ec_bg_rect.visible = true
					_ec_pl0.visible = true
					_ec_pl0.modulate = Color(1.0, 1.0, 1.0, 0.0)
		else:
			_ec_pl0.visible = false
		_ec_card_rect.modulate = Color(1.0, 1.0, 1.0, 0.0)
		_ec_pl1.visible = false
		_ec_pl2.visible = false
		_ec_pl3.visible = false
		var se_name := str(ec_dict.get("se_name", "")).strip_edges()
		if not se_name.is_empty() and _audio_mgr != null and _audio_mgr.has_method("apply_audio_deltas"):
			_audio_mgr.call("apply_audio_deltas", [{"op": "play_se", "slot": 0, "name": se_name, "looping": false, "volume": 1.0, "fade_ms": 0}])

	_ec_overlay.visible = true
	_ec_active = true
	_ec_started_ms = Time.get_ticks_msec()
	_ec_press_started = false
	_ec_touch_idx = -1


func _process(delta: float) -> void:
	if not _ec_active:
		return
	_ec_elapsed += delta
	if _ec_kind == "eyecatch02":
		_step_eyecatch02()
	else:
		_step_eyecatch_card()


func _step_eyecatch02() -> void:
	# 1. pl[0] 淡入 25 帧 (0.417s)
	if not _ec_fadeout_started:
		_ec_pl0.modulate.a = clampf(_ec_elapsed / 0.417, 0.0, 1.0)

	# 2. 26 帧波纹 hamon（每 2 帧 = 0.0333s 步进一帧，0..25）
	if _ec_elapsed >= 0.017 and not _ec_fadeout_started:
		var target_frame := int(floor((_ec_elapsed - 0.017) / 0.033333))
		if target_frame <= 25:
			if target_frame != _ec_hamon_frame:
				_ec_hamon_frame = target_frame
				_bind_ec_entry(_ec_hamon_rect, "hamon", 1100 + _ec_hamon_frame)
				if _ec_hamon_frame >= 1 and not _ec_datedisp_started:
					_ec_datedisp_started = true
					_ec_pl1.visible = true
				if _ec_hamon_frame >= 6 and not _ec_placedisp_started:
					_ec_placedisp_started = true
					_ec_hamonbg_rect.visible = true
					_ec_pl3.visible = true
		else:
			# 26 帧波纹完毕后保留短暂定格，随后 60 帧 (1.0s) 整体淡出（#END）
			if _ec_elapsed >= 1.25:
				_ec_fadeout_started = true
				_ec_fadeout_start_t = _ec_elapsed

	# 3. pl[1] DATEDISP 展开（10 帧 X 缩放 + 20 帧淡入）
	if _ec_datedisp_started and not _ec_fadeout_started:
		var dt1 := maxf(_ec_elapsed - 0.050, 0.0)
		_ec_pl1.scale.x = clampf(dt1 / 0.167, 0.0, 1.0)
		_ec_pl1.modulate.a = clampf(dt1 / 0.333, 0.0, 1.0)

	# 4. pl[3] PLACEDISP 展开（8 帧 X 缩放 + 10 帧淡入）
	if _ec_placedisp_started and not _ec_fadeout_started:
		var dt3 := maxf(_ec_elapsed - 0.217, 0.0)
		_ec_pl3.scale.x = lerpf(0.1, 1.0, clampf(dt3 / 0.133, 0.0, 1.0))
		_ec_pl3.modulate.a = clampf(dt3 / 0.167, 0.0, 1.0)

	# 5. #END 全体 60 帧 (1.0s) 淡出至黑，结束后立刻清理释放全部 Non-LRU 纹理
	if _ec_fadeout_started:
		var fd := clampf(1.0 - (_ec_elapsed - _ec_fadeout_start_t) / 1.0, 0.0, 1.0)
		_ec_pl0.modulate.a = fd
		_ec_pl1.modulate.a = fd
		_ec_pl2.modulate.a = fd
		_ec_pl3.modulate.a = fd
		if fd <= 0.001:
			stop_eyecatch_immediately(true, false)


func _step_eyecatch_card() -> void:
	# 60 帧 (1.0s) 淡入 -> 1.2s 停留 -> 60 帧 (1.0s) 淡出
	var a := 0.0
	if _ec_elapsed < 1.0:
		a = clampf(_ec_elapsed / 1.0, 0.0, 1.0)
	elif _ec_elapsed < 2.2:
		a = 1.0
	elif _ec_elapsed < 3.2:
		a = clampf(1.0 - (_ec_elapsed - 2.2) / 1.0, 0.0, 1.0)
	else:
		stop_eyecatch_immediately(true, false)
		return
	_ec_card_rect.modulate.a = a
	if _ec_pl0.visible:
		_ec_pl0.modulate.a = a


func _on_eyecatch_overlay_gui_input(event: InputEvent) -> void:
	if not _ec_active:
		return
	# 坑 4：严格拦截 iOS 模拟鼠标事件 + 300ms 防抖 + 按下起点校验（has_start）
	var elapsed_ms := Time.get_ticks_msec() - _ec_started_ms
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.button_index == MOUSE_BUTTON_LEFT:
			get_viewport().set_input_as_handled()
			if mb.pressed:
				if elapsed_ms >= SKIP_DEBOUNCE_MS:
					_ec_press_started = true
					_ec_touch_idx = -1
			else:
				if _ec_press_started and _ec_touch_idx == -1:
					_ec_press_started = false
					if elapsed_ms >= SKIP_DEBOUNCE_MS:
						stop_eyecatch_immediately(true, true)
	elif event is InputEventScreenTouch:
		var st: InputEventScreenTouch = event
		get_viewport().set_input_as_handled()
		if st.pressed:
			if elapsed_ms >= SKIP_DEBOUNCE_MS and not _ec_press_started:
				_ec_press_started = true
				_ec_touch_idx = st.index
		else:
			if _ec_press_started and _ec_touch_idx == st.index:
				_ec_press_started = false
				_ec_touch_idx = -1
				if elapsed_ms >= SKIP_DEBOUNCE_MS:
					stop_eyecatch_immediately(true, true)


func _clear_ec_visuals_only() -> void:
	if _ec_bg_rect != null:
		_ec_bg_rect.texture = null
		_ec_bg_rect.visible = false
	if _ec_ebg0_rect != null:
		_ec_ebg0_rect.texture = null
		_ec_ebg0_rect.visible = false
	if _ec_ebg1_rect != null:
		_ec_ebg1_rect.texture = null
		_ec_ebg1_rect.visible = false
	for dk in _ec_digit_rects:
		var dr: TextureRect = _ec_digit_rects[dk]
		dr.texture = null
		dr.visible = false
	if _ec_hamon_rect != null:
		_ec_hamon_rect.texture = null
		_ec_hamon_rect.visible = false
	if _ec_hamonbg_rect != null:
		_ec_hamonbg_rect.texture = null
		_ec_hamonbg_rect.visible = false
	if _ec_place_rect != null:
		_ec_place_rect.texture = null
		_ec_place_rect.visible = false
	if _ec_card_rect != null:
		_ec_card_rect.texture = null
		_ec_card_rect.visible = false


func stop_eyecatch_immediately(notify_vm: bool, skipped: bool = true) -> void:
	var kind := _ec_kind
	_ec_active = false
	_ec_kind = ""
	_ec_press_started = false
	_ec_touch_idx = -1
	_clear_ec_visuals_only()
	if _ec_overlay != null:
		_ec_overlay.visible = false
	if _runtime != null and _runtime.has_method("release_eyecatch_textures"):
		_runtime.call("release_eyecatch_textures")
	if notify_vm:
		eyecatch_completed.emit(kind, skipped)


func _emit_eyecatch_completed(kind: String, skipped: bool) -> void:
	eyecatch_completed.emit(kind, skipped)


func is_eyecatch_active() -> bool:
	return _ec_active


func get_eyecatch_debug_state() -> Dictionary:
	return {
		"active": _ec_active,
		"kind": _ec_kind,
		"elapsed": _ec_elapsed,
		"hamon_frame": _ec_hamon_frame,
		"datedisp_started": _ec_datedisp_started,
		"placedisp_started": _ec_placedisp_started,
		"played_count": _ec_played_count,
		"ec_textures_alive": int(_runtime.call("get_eyecatch_texture_count")) if _runtime != null and _runtime.has_method("get_eyecatch_texture_count") else 0,
	}
