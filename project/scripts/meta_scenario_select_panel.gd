extends Control
class_name MetaScenarioSelectPanel
## 第二部《灰色的迷宫》篇章选择面板（ScenarioSelect，静态预建节点池，运行期严格 0 add_child）：
## 1. 复刻原盘 scenario_select.fes 与 EVB 汉化 scenarioselect.hg3（5 层底图 + 提示条 + 雄二底框 + 8 大入口 + 底部 3 系统键）；
## 2. 8 入口精准映射：
##    0=yuj_001（卡普里斯的茧）、1=yum_001（由美子 After）、2=ama_001（天音 After）、
##    3=mic_001（满 After）、4=mak_001（莳菜 After）、5=sac_001（幸 After）、
##    6=dave_start（戴夫教授的冲冲频道）、7=ss_select（短篇集 Short Stories）；
## 3. 完整支持 1024×576 逻辑画布原厂坐标对齐与兜底网格回退，全屏 MOUSE_FILTER_STOP 防穿透。

signal scenario_selected(script_name: String)
signal short_stories_requested
signal back_requested
signal title_requested
signal game_end_requested

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"

const SCENARIO_ENTRIES := [
	{"idx": 0, "id": "yuj",  "script": "yuj_001",    "label": "卡普里斯的茧（雄二篇）", "n": 200, "h": 220, "p": 210},
	{"idx": 1, "id": "yum",  "script": "yum_001",    "label": "榊由美子 After",       "n": 201, "h": 221, "p": 211},
	{"idx": 2, "id": "ama",  "script": "ama_001",    "label": "周防天音 After",       "n": 202, "h": 222, "p": 212},
	{"idx": 3, "id": "mic",  "script": "mic_001",    "label": "松嶋满 After",         "n": 203, "h": 223, "p": 213},
	{"idx": 4, "id": "mak",  "script": "mak_001",    "label": "入巢莳菜 After",       "n": 204, "h": 224, "p": 214},
	{"idx": 5, "id": "sac",  "script": "sac_001",    "label": "小岭幸 After",         "n": 205, "h": 225, "p": 215},
	{"idx": 6, "id": "dave", "script": "dave_start", "label": "戴夫教授的冲冲频道",   "n": 206, "h": 226, "p": 216},
	{"idx": 7, "id": "sss",  "script": "ss_select",  "label": "短篇集 (33篇)",        "n": 207, "h": 227, "p": 217},
]

const SYS_BTN_SPECS := [
	{"id": "back",     "label": "Back / 返回",   "n": 100, "h": 120, "p": 110, "fallback_x": 546.0},
	{"id": "title",    "label": "Title / 标题",  "n": 101, "h": 121, "p": 111, "fallback_x": 700.0},
	{"id": "game_end", "label": "GameEnd / 退出", "n": 102, "h": 122, "p": 112, "fallback_x": 854.0},
]

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _logical_size := Vector2(1024.0, 576.0)

var _stage_root: Control = null
var _bg_layers: Array[TextureRect] = []
var _title_text_rect: TextureRect = null
var _yuj_back_rect: TextureRect = null
var _yuj_back_tex_n: Texture2D = null
var _yuj_back_tex_h: Texture2D = null

var _entry_slots: Array[Dictionary] = [] # [{btn, visual, label, script, tex_n, tex_h, tex_p, hovered, has_tex}]
var _sys_slots: Dictionary = {} # id -> {btn, visual, label, tex_n, tex_h, tex_p, hovered, has_tex}
var _assets_loaded: bool = false
var _runtime_add_child_count: int = 0


func _ready() -> void:
	name = "ScenarioSelectPanel"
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


func _build_ui() -> void:
	var dim := ColorRect.new()
	dim.name = "ScenarioBackdrop"
	dim.color = Color(0.05, 0.07, 0.12, 1.0)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_stage_root = Control.new()
	_stage_root.name = "ScenarioStage"
	_stage_root.position = Vector2.ZERO
	_stage_root.size = Vector2(1024.0, 576.0)
	_stage_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_stage_root)

	# 1. 预建 5 层底图（scenarioselect.hg3 0..4）
	for i in range(5):
		var bg := _make_tex_rect("ScenarioBg_%d" % i)
		_stage_root.add_child(bg)
		_bg_layers.append(bg)

	# 2. 顶部提示条（entry 10）与雄二背景高亮底框（entry 300/320）
	_title_text_rect = _make_tex_rect("ScenarioTitleText")
	_stage_root.add_child(_title_text_rect)

	_yuj_back_rect = _make_tex_rect("ScenarioYujBack")
	_stage_root.add_child(_yuj_back_rect)

	# 3. 预建 8 个固定篇章入口按钮（优先挂载 EVB 汉化 scenarioselect.hg3 200..207 / 220..227）
	for spec in SCENARIO_ENTRIES:
		var idx: int = int(spec["idx"])
		var btn := TextureButton.new()
		btn.name = "ScenarioEntryBtn_%d" % idx
		btn.ignore_texture_size = true
		btn.clip_contents = false
		btn.mouse_filter = Control.MOUSE_FILTER_STOP
		btn.focus_mode = Control.FOCUS_NONE

		# 兜底规整坐标（若 VFS 加载原盘坐标成功则会被精确覆盖）
		if idx == 0:
			btn.position = Vector2(540.0, 268.0)
			btn.size = Vector2(440.0, 200.0)
		elif idx >= 1 and idx <= 5:
			btn.position = Vector2(48.0, 74.0 + float(idx - 1) * 80.0)
			btn.size = Vector2(440.0, 68.0)
		else:
			btn.position = Vector2(540.0, 74.0 + float(idx - 6) * 88.0)
			btn.size = Vector2(440.0, 74.0)

		var visual := TextureRect.new()
		visual.name = "VisualTex"
		visual.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		visual.stretch_mode = TextureRect.STRETCH_SCALE
		visual.mouse_filter = Control.MOUSE_FILTER_IGNORE
		visual.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		btn.add_child(visual)

		var fallback_panel := Panel.new()
		fallback_panel.name = "FallbackPanel"
		fallback_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
		fallback_panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		var fsb := StyleBoxFlat.new()
		fsb.bg_color = Color(0.10, 0.15, 0.24, 0.88)
		fsb.border_color = Color(0.75, 0.84, 0.98, 0.72)
		fsb.set_border_width_all(1)
		fsb.set_corner_radius_all(6)
		fallback_panel.add_theme_stylebox_override("panel", fsb)
		btn.add_child(fallback_panel)

		var lbl := Label.new()
		lbl.name = "FallbackLabel"
		lbl.text = str(spec["label"])
		lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		lbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		lbl.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		if _font != null:
			lbl.add_theme_font_override("font", _font)
		lbl.add_theme_font_size_override("font_size", 18)
		lbl.add_theme_color_override("font_color", Color(0.98, 0.98, 1.0, 1.0))
		lbl.add_theme_color_override("font_outline_color", Color(0.05, 0.06, 0.10, 0.95))
		lbl.add_theme_constant_override("outline_size", 3)
		btn.add_child(lbl)

		btn.mouse_entered.connect(_on_entry_hover.bind(idx, true))
		btn.mouse_exited.connect(_on_entry_hover.bind(idx, false))
		btn.gui_input.connect(_on_entry_gui_input.bind(idx))
		_stage_root.add_child(btn)

		_entry_slots.append({
			"idx": idx,
			"id": str(spec["id"]),
			"script": str(spec["script"]),
			"label_text": str(spec["label"]),
			"entry_n": int(spec["n"]),
			"entry_h": int(spec["h"]),
			"entry_p": int(spec["p"]),
			"btn": btn,
			"visual": visual,
			"fallback_panel": fallback_panel,
			"label": lbl,
			"tex_n": null,
			"tex_h": null,
			"tex_p": null,
			"hovered": false,
			"has_tex": false,
		})

	# 4. 预建底部 3 系统按钮（Back / Title / GameEnd）
	for sspec in SYS_BTN_SPECS:
		var sid: String = str(sspec["id"])
		var sbtn := TextureButton.new()
		sbtn.name = "ScenarioSysBtn_%s" % sid
		sbtn.position = Vector2(float(sspec["fallback_x"]), 524.0)
		sbtn.size = Vector2(142.0, 38.0)
		sbtn.ignore_texture_size = true
		sbtn.clip_contents = false
		sbtn.mouse_filter = Control.MOUSE_FILTER_STOP
		sbtn.focus_mode = Control.FOCUS_NONE

		var svis := TextureRect.new()
		svis.name = "VisualTex"
		svis.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		svis.stretch_mode = TextureRect.STRETCH_SCALE
		svis.mouse_filter = Control.MOUSE_FILTER_IGNORE
		svis.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		sbtn.add_child(svis)

		var spanel := Panel.new()
		spanel.name = "FallbackPanel"
		spanel.mouse_filter = Control.MOUSE_FILTER_IGNORE
		spanel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		var ssb := StyleBoxFlat.new()
		ssb.bg_color = Color(0.11, 0.15, 0.23, 0.90)
		ssb.border_color = Color(0.65, 0.74, 0.88, 0.72)
		ssb.set_border_width_all(1)
		ssb.set_corner_radius_all(4)
		spanel.add_theme_stylebox_override("panel", ssb)
		sbtn.add_child(spanel)

		var slbl := Label.new()
		slbl.name = "FallbackLabel"
		slbl.text = str(sspec["label"])
		slbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		slbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		slbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		slbl.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		if _font != null:
			slbl.add_theme_font_override("font", _font)
		slbl.add_theme_font_size_override("font_size", 14)
		slbl.add_theme_color_override("font_color", Color(0.96, 0.98, 1.0, 1.0))
		sbtn.add_child(slbl)

		sbtn.mouse_entered.connect(_on_sys_hover.bind(sid, true))
		sbtn.mouse_exited.connect(_on_sys_hover.bind(sid, false))
		sbtn.gui_input.connect(_on_sys_gui_input.bind(sid))
		_stage_root.add_child(sbtn)

		_sys_slots[sid] = {
			"id": sid,
			"entry_n": int(sspec["n"]),
			"entry_h": int(sspec["h"]),
			"entry_p": int(sspec["p"]),
			"btn": sbtn,
			"visual": svis,
			"fallback_panel": spanel,
			"label": slbl,
			"tex_n": null,
			"tex_h": null,
			"hovered": false,
			"has_tex": false,
		}


func setup(runtime_node: Node, logical_w: int, logical_h: int, audio_mgr: Node) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_logical_size = Vector2(float(maxi(logical_w, 320)), float(maxi(logical_h, 180)))
	if _stage_root != null:
		_stage_root.scale = Vector2(_logical_size.x / 1024.0, _logical_size.y / 576.0)
	_assets_loaded = false


func _load_assets_if_needed() -> void:
	if _assets_loaded or _runtime == null or not _runtime.has_method("load_ui_hg3_entry"):
		return
	_assets_loaded = true

	# 1. 背景图层 0..4
	for i in range(_bg_layers.size()):
		var res: Dictionary = _runtime.call("load_ui_hg3_entry", "scenarioselect", i)
		_apply_entry_to_rect(_bg_layers[i], res)

	# 2. 顶部文字（10）与雄二背景底框（300 / 320）
	_apply_entry_to_rect(_title_text_rect, _runtime.call("load_ui_hg3_entry", "scenarioselect", 10))
	var yuj_n: Dictionary = _runtime.call("load_ui_hg3_entry", "scenarioselect", 300)
	if _apply_entry_to_rect(_yuj_back_rect, yuj_n):
		_yuj_back_tex_n = yuj_n.get("texture", null)
	var yuj_h: Dictionary = _runtime.call("load_ui_hg3_entry", "scenarioselect", 320)
	if bool(yuj_h.get("ok", false)):
		_yuj_back_tex_h = yuj_h.get("texture", null)

	# 3. 8 个篇章入口按钮（200..207 / 220..227 / 210..217，优先取 200+i 的真实 offset 与尺寸）
	for slot in _entry_slots:
		var rn: Dictionary = _runtime.call("load_ui_hg3_entry", "scenarioselect", int(slot["entry_n"]))
		var rh: Dictionary = _runtime.call("load_ui_hg3_entry", "scenarioselect", int(slot["entry_h"]))
		var rp: Dictionary = _runtime.call("load_ui_hg3_entry", "scenarioselect", int(slot["entry_p"]))
		var tn: Texture2D = rn.get("texture", null) if bool(rn.get("ok", false)) else null
		var th: Texture2D = rh.get("texture", null) if bool(rh.get("ok", false)) else null
		var tp: Texture2D = rp.get("texture", null) if bool(rp.get("ok", false)) else null
		slot["tex_n"] = tn
		slot["tex_h"] = th if th != null else tn
		slot["tex_p"] = tp if tp != null else slot["tex_h"]
		slot["has_tex"] = (tn != null)
		if tn != null:
			var btn: TextureButton = slot["btn"]
			var ox := float(rn.get("offset_x", btn.position.x))
			var oy := float(rn.get("offset_y", btn.position.y))
			var w := maxf(float(rn.get("width", tn.get_width())), 40.0)
			var h := maxf(float(rn.get("height", tn.get_height())), 28.0)
			btn.position = Vector2(ox, oy)
			btn.size = Vector2(w, h)
			(slot["fallback_panel"] as Control).visible = false
			(slot["label"] as Control).visible = false
		else:
			(slot["fallback_panel"] as Control).visible = true
			(slot["label"] as Control).visible = true
		_refresh_entry_visual(int(slot["idx"]))

	# 4. 底部 3 系统按钮（100..102 / 120..122）
	for sid in _sys_slots.keys():
		var sslot: Dictionary = _sys_slots[sid]
		var rn: Dictionary = _runtime.call("load_ui_hg3_entry", "scenarioselect", int(sslot["entry_n"]))
		var rh: Dictionary = _runtime.call("load_ui_hg3_entry", "scenarioselect", int(sslot["entry_h"]))
		var tn: Texture2D = rn.get("texture", null) if bool(rn.get("ok", false)) else null
		var th: Texture2D = rh.get("texture", null) if bool(rh.get("ok", false)) else null
		sslot["tex_n"] = tn
		sslot["tex_h"] = th if th != null else tn
		sslot["has_tex"] = (tn != null)
		if tn != null:
			var sbtn: TextureButton = sslot["btn"]
			sbtn.position = Vector2(float(rn.get("offset_x", sbtn.position.x)), float(rn.get("offset_y", sbtn.position.y)))
			sbtn.size = Vector2(maxf(float(rn.get("width", tn.get_width())), 48.0), maxf(float(rn.get("height", tn.get_height())), 24.0))
			(sslot["fallback_panel"] as Control).visible = false
			(sslot["label"] as Control).visible = false
		else:
			(sslot["fallback_panel"] as Control).visible = true
			(sslot["label"] as Control).visible = true
		_refresh_sys_visual(sid)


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


func open_panel() -> void:
	_load_assets_if_needed()
	for i in range(_entry_slots.size()):
		_entry_slots[i]["hovered"] = false
		_refresh_entry_visual(i)
	for sid in _sys_slots.keys():
		_sys_slots[sid]["hovered"] = false
		_refresh_sys_visual(sid)
	if _yuj_back_rect != null and _yuj_back_tex_n != null:
		_yuj_back_rect.texture = _yuj_back_tex_n
	visible = true


func close_panel() -> void:
	visible = false
	release_textures()


## 离场主动释放贴图引用，确保跑剧情期间显存 0 残留且退出 0 RID 泄漏。
func release_textures() -> void:
	_assets_loaded = false
	for bg in _bg_layers:
		bg.texture = null
		bg.visible = false
	if _title_text_rect != null:
		_title_text_rect.texture = null
		_title_text_rect.visible = false
	if _yuj_back_rect != null:
		_yuj_back_rect.texture = null
		_yuj_back_rect.visible = false
	_yuj_back_tex_n = null
	_yuj_back_tex_h = null
	for slot in _entry_slots:
		(slot["visual"] as TextureRect).texture = null
		slot["tex_n"] = null
		slot["tex_h"] = null
		slot["tex_p"] = null
		slot["has_tex"] = false
	for sid in _sys_slots.keys():
		var sslot: Dictionary = _sys_slots[sid]
		(sslot["visual"] as TextureRect).texture = null
		sslot["tex_n"] = null
		sslot["tex_h"] = null
		sslot["has_tex"] = false


func _on_entry_hover(idx: int, hovered: bool) -> void:
	if idx < 0 or idx >= _entry_slots.size():
		return
	_entry_slots[idx]["hovered"] = hovered
	_refresh_entry_visual(idx)
	if idx == 0 and _yuj_back_rect != null:
		var ytex: Texture2D = _yuj_back_tex_h if (hovered and _yuj_back_tex_h != null) else _yuj_back_tex_n
		if ytex != null:
			_yuj_back_rect.texture = ytex


func _refresh_entry_visual(idx: int) -> void:
	var slot: Dictionary = _entry_slots[idx]
	var vis: TextureRect = slot["visual"]
	if bool(slot["has_tex"]):
		vis.texture = slot["tex_h"] if bool(slot["hovered"]) else slot["tex_n"]
		vis.visible = true
	else:
		vis.texture = null
		vis.visible = false
		var fp: Panel = slot["fallback_panel"]
		fp.modulate = Color(1.15, 1.12, 0.92, 1.0) if bool(slot["hovered"]) else Color(1.0, 1.0, 1.0, 1.0)


func _on_entry_gui_input(event: InputEvent, idx: int) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	if idx < 0 or idx >= _entry_slots.size():
		return
	var script_name: String = str(_entry_slots[idx]["script"])
	if script_name == "ss_select":
		short_stories_requested.emit()
	else:
		scenario_selected.emit(script_name)


func _on_sys_hover(sid: String, hovered: bool) -> void:
	if not _sys_slots.has(sid):
		return
	_sys_slots[sid]["hovered"] = hovered
	_refresh_sys_visual(sid)


func _refresh_sys_visual(sid: String) -> void:
	var sslot: Dictionary = _sys_slots[sid]
	var vis: TextureRect = sslot["visual"]
	if bool(sslot["has_tex"]):
		vis.texture = sslot["tex_h"] if bool(sslot["hovered"]) else sslot["tex_n"]
		vis.visible = true
	else:
		vis.texture = null
		vis.visible = false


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


func get_entry_global_rect(idx: int) -> Rect2:
	if not visible or idx < 0 or idx >= _entry_slots.size():
		return Rect2()
	return (_entry_slots[idx]["btn"] as Control).get_global_rect()


func get_sys_btn_global_rect(sid: String) -> Rect2:
	if not visible or not _sys_slots.has(sid):
		return Rect2()
	return (_sys_slots[sid]["btn"] as Control).get_global_rect()


func get_debug_stats() -> Dictionary:
	var tex_loaded := 0
	for slot in _entry_slots:
		if bool(slot["has_tex"]):
			tex_loaded += 1
	return {
		"visible": visible,
		"entry_count": _entry_slots.size(),
		"textured_entries": tex_loaded,
		"runtime_add_child_count": _runtime_add_child_count,
	}


func _exit_tree() -> void:
	release_textures()
