extends Control
class_name MetaG3StartSelectPanel
## 第三部《灰色的乐园》原生 720p 开篇选择面板（startselect.fes，运行期严格 0 add_child）：
## 1. 原生 1280×720 画布，加载 sys_start.hg3 底图（10..=13 按 $525/$710 动态切换 + 0 叠层）；
## 2. 首周目（$525==0 且未开启一键全解锁）：显示 img_dummy(200) + 单键 btn_one(201/251) 直进正篇 bla_001A；
## 3. 通关或开启「设置 → System → 一键全解锁」：开放 4 栏入口（pro_001 / bla_001A / aft_001 / dav_op）；
## 4. 底部 3 系统键（100..102 / 110..112：Back / Title / GameEnd），全屏 MOUSE_FILTER_STOP 防穿透。

signal chapter_selected(script_name: String, is_dave: bool)
signal back_requested
signal title_requested
signal game_end_requested

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"

const CHAPTER_FALLBACKS := [
	{"idx": 0, "id": "pro", "script": "pro_001",  "label": "序章 (Prologue)",     "n": 300, "h": 350},
	{"idx": 1, "id": "bla", "script": "bla_001A", "label": "正篇 (Blanc Aile)",   "n": 301, "h": 351},
	{"idx": 2, "id": "aft", "script": "aft_001",  "label": "后日谈 (After)",      "n": 302, "h": 352},
	{"idx": 3, "id": "dav", "script": "dav_op",   "label": "戴夫冲冲频道 (Dave)", "n": 303, "h": 353},
]

const SYS_BTN_SPECS := [
	{"id": "back",     "label": "Back / 返回",   "n": 100, "h": 110, "fallback_x": 760.0},
	{"id": "title",    "label": "Title / 标题",  "n": 101, "h": 111, "fallback_x": 926.0},
	{"id": "game_end", "label": "GameEnd / 退出", "n": 102, "h": 112, "fallback_x": 1092.0},
]

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _logical_size := Vector2(1280.0, 720.0)

var _stage_root: Control = null
var _bg_main: TextureRect = null
var _bg_overlay: TextureRect = null
var _dummy_rect: TextureRect = null
var _status_bar: Panel = null
var _status_label: Label = null

var _single_slot: Dictionary = {} # 首周目单键 btn_one (201/251 -> bla_001A)
var _chapter_slots: Array[Dictionary] = [] # 4 栏 btn_sel[0..3]
var _sys_slots: Dictionary = {} # back / title / game_end

var _unlocked_all: bool = false
var _bg_entry_id: int = 10
var _assets_loaded: bool = false
var _runtime_add_child_count: int = 0


func _ready() -> void:
	name = "G3StartSelectPanel"
	mouse_filter = Control.MOUSE_FILTER_STOP
	visible = false
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	gui_input.connect(_on_blocker_gui_input)
	_font = load(FONT_PATH)
	_build_ui()


func _on_blocker_gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.pressed and mb.button_index == MOUSE_BUTTON_RIGHT:
			get_viewport().set_input_as_handled()
			back_requested.emit()
			return
		get_viewport().set_input_as_handled()
	elif event is InputEventScreenTouch:
		get_viewport().set_input_as_handled()


func _is_left_or_touch_press(event: InputEvent) -> bool:
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return false
		return mb.button_index == MOUSE_BUTTON_LEFT and mb.pressed
	if event is InputEventScreenTouch:
		return (event as InputEventScreenTouch).pressed
	return false


func _make_tex_rect(rname: String) -> TextureRect:
	var tr := TextureRect.new()
	tr.name = rname
	tr.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	tr.stretch_mode = TextureRect.STRETCH_SCALE
	tr.mouse_filter = Control.MOUSE_FILTER_IGNORE
	tr.visible = false
	return tr


func _make_slot_button(bname: String, label_txt: String, pos: Vector2, sz: Vector2, font_sz: int = 20) -> Dictionary:
	var btn := TextureButton.new()
	btn.name = bname
	btn.position = pos
	btn.size = sz
	btn.ignore_texture_size = true
	btn.clip_contents = false
	btn.mouse_filter = Control.MOUSE_FILTER_STOP
	btn.focus_mode = Control.FOCUS_NONE

	var vis := TextureRect.new()
	vis.name = "VisualTex"
	vis.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	vis.stretch_mode = TextureRect.STRETCH_SCALE
	vis.mouse_filter = Control.MOUSE_FILTER_IGNORE
	vis.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	btn.add_child(vis)

	var fp := Panel.new()
	fp.name = "FallbackPanel"
	fp.mouse_filter = Control.MOUSE_FILTER_IGNORE
	fp.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.10, 0.14, 0.24, 0.90)
	sb.border_color = Color(0.76, 0.84, 0.98, 0.78)
	sb.set_border_width_all(1)
	sb.set_corner_radius_all(6)
	fp.add_theme_stylebox_override("panel", sb)
	btn.add_child(fp)

	var lbl := Label.new()
	lbl.name = "FallbackLabel"
	lbl.text = label_txt
	lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	lbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lbl.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	if _font != null:
		lbl.add_theme_font_override("font", _font)
	lbl.add_theme_font_size_override("font_size", font_sz)
	lbl.add_theme_color_override("font_color", Color(0.98, 0.98, 1.0, 1.0))
	lbl.add_theme_color_override("font_outline_color", Color(0.04, 0.06, 0.12, 0.95))
	lbl.add_theme_constant_override("outline_size", 3)
	btn.add_child(lbl)

	return {
		"btn": btn,
		"visual": vis,
		"fallback_panel": fp,
		"label": lbl,
		"tex_n": null,
		"tex_h": null,
		"hovered": false,
		"has_tex": false,
	}


func _build_ui() -> void:
	var dim := ColorRect.new()
	dim.name = "G3StartBackdrop"
	dim.color = Color(0.04, 0.06, 0.11, 1.0)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_stage_root = Control.new()
	_stage_root.name = "G3StartStage720"
	_stage_root.position = Vector2.ZERO
	_stage_root.size = Vector2(1280.0, 720.0)
	_stage_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_stage_root)

	_bg_main = _make_tex_rect("StartBgMain")
	_stage_root.add_child(_bg_main)

	_bg_overlay = _make_tex_rect("StartBgOverlay")
	_stage_root.add_child(_bg_overlay)

	_dummy_rect = _make_tex_rect("StartLockedDummy")
	_stage_root.add_child(_dummy_rect)

	# 左下角轻量状态条（避让顶部 Scenario Select 原盘艺术字与右下 3 系统键，0 遮挡）
	_status_bar = Panel.new()
	_status_bar.name = "G3StartStatusBar"
	_status_bar.position = Vector2(24.0, 664.0)
	_status_bar.size = Vector2(880.0, 38.0)
	_status_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var ssb := StyleBoxFlat.new()
	ssb.bg_color = Color(0.05, 0.08, 0.14, 0.82)
	ssb.border_color = Color(0.75, 0.84, 0.98, 0.55)
	ssb.set_border_width_all(1)
	ssb.set_corner_radius_all(6)
	_status_bar.add_theme_stylebox_override("panel", ssb)
	_stage_root.add_child(_status_bar)

	_status_label = Label.new()
	_status_label.name = "G3StartStatusLabel"
	_status_label.position = Vector2(14.0, 6.0)
	_status_label.size = Vector2(852.0, 26.0)
	_status_label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_status_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_status_label.add_theme_font_override("font", _font)
	_status_label.add_theme_font_size_override("font_size", 15)
	_status_label.add_theme_color_override("font_color", Color(1.0, 0.94, 0.72, 1.0))
	_status_bar.add_child(_status_label)

	# 1. 首周目单线入口 btn_one（201 / 251 -> bla_001A）
	_single_slot = _make_slot_button("G3StartBtnOne", "开始正篇 · Blanc Aile（首周目）", Vector2(400.0, 230.0), Vector2(480.0, 220.0), 22)
	_single_slot["script"] = "bla_001A"
	_single_slot["entry_n"] = 201
	_single_slot["entry_h"] = 251
	var one_btn: TextureButton = _single_slot["btn"]
	one_btn.mouse_entered.connect(_on_single_hover.bind(true))
	one_btn.mouse_exited.connect(_on_single_hover.bind(false))
	one_btn.gui_input.connect(_on_single_gui_input)
	_stage_root.add_child(one_btn)

	# 2. 全解锁 4 栏入口 btn_sel[0..3]（300..303 / 350..353）
	for spec in CHAPTER_FALLBACKS:
		var idx: int = int(spec["idx"])
		var fallback_pos := Vector2(64.0 + float(idx) * 296.0, 180.0)
		var slot := _make_slot_button("G3StartBtnSel_%d" % idx, str(spec["label"]), fallback_pos, Vector2(268.0, 320.0), 20)
		slot["idx"] = idx
		slot["id"] = str(spec["id"])
		slot["script"] = str(spec["script"])
		slot["entry_n"] = int(spec["n"])
		slot["entry_h"] = int(spec["h"])
		slot["unlocked"] = (idx == 1)
		var cbtn: TextureButton = slot["btn"]
		cbtn.mouse_entered.connect(_on_chapter_hover.bind(idx, true))
		cbtn.mouse_exited.connect(_on_chapter_hover.bind(idx, false))
		cbtn.gui_input.connect(_on_chapter_gui_input.bind(idx))
		_stage_root.add_child(cbtn)
		_chapter_slots.append(slot)

	# 3. 底部 3 系统键（100..102 / 110..112）
	for sspec in SYS_BTN_SPECS:
		var sid: String = str(sspec["id"])
		var sslot := _make_slot_button("G3StartSysBtn_%s" % sid, str(sspec["label"]), Vector2(float(sspec["fallback_x"]), 654.0), Vector2(154.0, 44.0), 16)
		sslot["id"] = sid
		sslot["entry_n"] = int(sspec["n"])
		sslot["entry_h"] = int(sspec["h"])
		var sbtn: TextureButton = sslot["btn"]
		sbtn.mouse_entered.connect(_on_sys_hover.bind(sid, true))
		sbtn.mouse_exited.connect(_on_sys_hover.bind(sid, false))
		sbtn.gui_input.connect(_on_sys_gui_input.bind(sid))
		_stage_root.add_child(sbtn)
		_sys_slots[sid] = sslot


func setup(runtime_node: Node, logical_w: int, logical_h: int, audio_mgr: Node) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_logical_size = Vector2(float(maxi(logical_w, 320)), float(maxi(logical_h, 180)))
	if _stage_root != null:
		_stage_root.scale = Vector2(_logical_size.x / 1280.0, _logical_size.y / 720.0)
	_assets_loaded = false


func _apply_entry_to_rect(rect: TextureRect, res: Dictionary) -> bool:
	if rect == null:
		return false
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


func _bind_slot_textures(slot: Dictionary, asset_name: String, entry_n: int, entry_h: int) -> void:
	var rn: Dictionary = _runtime.call("load_ui_hg3_entry", asset_name, entry_n)
	var rh: Dictionary = _runtime.call("load_ui_hg3_entry", asset_name, entry_h)
	var tn: Texture2D = rn.get("texture", null) if bool(rn.get("ok", false)) else null
	var th: Texture2D = rh.get("texture", null) if bool(rh.get("ok", false)) else null
	slot["tex_n"] = tn
	slot["tex_h"] = th if th != null else tn
	slot["has_tex"] = (tn != null)
	if tn != null:
		var btn: TextureButton = slot["btn"]
		btn.position = Vector2(float(rn.get("offset_x", btn.position.x)), float(rn.get("offset_y", btn.position.y)))
		btn.size = Vector2(maxf(float(rn.get("width", tn.get_width())), 1.0), maxf(float(rn.get("height", tn.get_height())), 1.0))
		(slot["fallback_panel"] as Control).visible = false
		(slot["label"] as Control).visible = false
	else:
		(slot["fallback_panel"] as Control).visible = true
		(slot["label"] as Control).visible = true


func _load_assets_if_needed() -> void:
	if _assets_loaded or _runtime == null or not _runtime.has_method("load_ui_hg3_entry"):
		return
	_assets_loaded = true
	_apply_entry_to_rect(_bg_main, _runtime.call("load_ui_hg3_entry", "sys_start", _bg_entry_id))
	_apply_entry_to_rect(_bg_overlay, _runtime.call("load_ui_hg3_entry", "sys_start", 0))
	_apply_entry_to_rect(_dummy_rect, _runtime.call("load_ui_hg3_entry", "sys_start", 200))
	_bind_slot_textures(_single_slot, "sys_start", int(_single_slot["entry_n"]), int(_single_slot["entry_h"]))
	for slot in _chapter_slots:
		_bind_slot_textures(slot, "sys_start", int(slot["entry_n"]), int(slot["entry_h"]))
	for sid in _sys_slots.keys():
		var sslot: Dictionary = _sys_slots[sid]
		_bind_slot_textures(sslot, "sys_start", int(sslot["entry_n"]), int(sslot["entry_h"]))


func open_panel() -> void:
	var info: Dictionary = _runtime.call("get_g3_start_select_info") if (_runtime != null and _runtime.has_method("get_g3_start_select_info")) else {}
	_unlocked_all = bool(info.get("unlocked", false))
	var preview_all := bool(info.get("preview_unlock_all", false))
	var new_bg_id := int(info.get("title_bg_entry", 10))
	if new_bg_id != _bg_entry_id:
		_bg_entry_id = new_bg_id
		_assets_loaded = false

	var chapters: Array = info.get("chapters", [])
	for i in range(mini(chapters.size(), _chapter_slots.size())):
		if chapters[i] is Dictionary:
			var ch: Dictionary = chapters[i]
			_chapter_slots[i]["id"] = str(ch.get("id", _chapter_slots[i]["id"]))
			_chapter_slots[i]["script"] = str(ch.get("script_name", _chapter_slots[i]["script"]))
			_chapter_slots[i]["unlocked"] = bool(ch.get("unlocked", _unlocked_all))
			_chapter_slots[i]["entry_n"] = int(ch.get("btn_entry_normal", _chapter_slots[i]["entry_n"]))
			_chapter_slots[i]["entry_h"] = int(ch.get("btn_entry_hover", _chapter_slots[i]["entry_h"]))
			(_chapter_slots[i]["label"] as Label).text = str(ch.get("label", ""))

	_load_assets_if_needed()

	# 首周目严格按原版 startselect.fes：仅开放单键 btn_one (bla_001A)，隐藏 4 栏
	_dummy_rect.visible = (not _unlocked_all) and (_dummy_rect.texture != null)
	(_single_slot["btn"] as Control).visible = not _unlocked_all
	_single_slot["hovered"] = false
	_refresh_slot_visual(_single_slot)

	for i in range(_chapter_slots.size()):
		var slot: Dictionary = _chapter_slots[i]
		(slot["btn"] as Control).visible = _unlocked_all
		slot["hovered"] = false
		_refresh_slot_visual(slot)

	for sid in _sys_slots.keys():
		var sslot: Dictionary = _sys_slots[sid]
		sslot["hovered"] = false
		_refresh_slot_visual(sslot)

	if _status_label != null:
		if not _unlocked_all:
			_status_label.text = "首周目流程：仅开放正篇（通关或前往「环境设置 → System」开启『一键全解锁』后开放全部 4 篇章）"
		elif preview_all:
			_status_label.text = "一键全解锁已启用：已开放序章 / 正篇 / 后日谈 / 戴夫冲冲频道（绝不篡改真实通关记录）"
		else:
			_status_label.text = "全部 4 篇章已解锁：请选择序章 / 正篇 / 后日谈 / 戴夫冲冲频道"

	visible = true


func close_panel() -> void:
	visible = false
	release_textures()


func release_textures() -> void:
	_assets_loaded = false
	if _bg_main != null:
		_bg_main.texture = null
		_bg_main.visible = false
	if _bg_overlay != null:
		_bg_overlay.texture = null
		_bg_overlay.visible = false
	if _dummy_rect != null:
		_dummy_rect.texture = null
		_dummy_rect.visible = false
	_clear_slot_tex(_single_slot)
	for slot in _chapter_slots:
		_clear_slot_tex(slot)
	for sid in _sys_slots.keys():
		_clear_slot_tex(_sys_slots[sid])


func _clear_slot_tex(slot: Dictionary) -> void:
	if slot.is_empty():
		return
	(slot["visual"] as TextureRect).texture = null
	slot["tex_n"] = null
	slot["tex_h"] = null
	slot["has_tex"] = false
	slot["hovered"] = false


func _refresh_slot_visual(slot: Dictionary) -> void:
	var vis: TextureRect = slot["visual"]
	if bool(slot["has_tex"]):
		vis.texture = slot["tex_h"] if bool(slot["hovered"]) else slot["tex_n"]
		vis.visible = true
	else:
		vis.texture = null
		vis.visible = false
		(slot["fallback_panel"] as Control).modulate = Color(1.16, 1.12, 0.90, 1.0) if bool(slot["hovered"]) else Color(1.0, 1.0, 1.0, 1.0)


func _on_single_hover(hovered: bool) -> void:
	_single_slot["hovered"] = hovered
	_refresh_slot_visual(_single_slot)


func _on_single_gui_input(event: InputEvent) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	chapter_selected.emit(str(_single_slot["script"]), false)


func _on_chapter_hover(idx: int, hovered: bool) -> void:
	if idx < 0 or idx >= _chapter_slots.size():
		return
	_chapter_slots[idx]["hovered"] = hovered
	_refresh_slot_visual(_chapter_slots[idx])


func _on_chapter_gui_input(event: InputEvent, idx: int) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	if idx < 0 or idx >= _chapter_slots.size():
		return
	var slot: Dictionary = _chapter_slots[idx]
	if not bool(slot.get("unlocked", false)):
		return
	chapter_selected.emit(str(slot["script"]), str(slot["id"]) == "dav")


func _on_sys_hover(sid: String, hovered: bool) -> void:
	if not _sys_slots.has(sid):
		return
	_sys_slots[sid]["hovered"] = hovered
	_refresh_slot_visual(_sys_slots[sid])


func _on_sys_gui_input(event: InputEvent, sid: String) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	match sid:
		"back":
			back_requested.emit()
		"title":
			title_requested.emit()
		"game_end":
			game_end_requested.emit()


func get_single_btn_global_rect() -> Rect2:
	if not visible or _unlocked_all:
		return Rect2()
	return (_single_slot["btn"] as Control).get_global_rect()


func get_chapter_btn_global_rect(idx: int) -> Rect2:
	if not visible or not _unlocked_all or idx < 0 or idx >= _chapter_slots.size():
		return Rect2()
	return (_chapter_slots[idx]["btn"] as Control).get_global_rect()


func get_sys_btn_global_rect(sid: String) -> Rect2:
	if not visible or not _sys_slots.has(sid):
		return Rect2()
	return (_sys_slots[sid]["btn"] as Control).get_global_rect()


func get_debug_stats() -> Dictionary:
	var tex_cnt := 0
	for slot in _chapter_slots:
		if bool(slot["has_tex"]):
			tex_cnt += 1
	return {
		"visible": visible,
		"unlocked_all": _unlocked_all,
		"bg_entry_id": _bg_entry_id,
		"single_btn_visible": (_single_slot["btn"] as Control).visible,
		"chapter_slot_count": _chapter_slots.size(),
		"textured_chapters": tex_cnt,
		"single_textured": bool(_single_slot["has_tex"]),
		"stage_size": _stage_root.size if _stage_root != null else Vector2.ZERO,
		"runtime_add_child_count": _runtime_add_child_count,
	}


func _exit_tree() -> void:
	release_textures()
