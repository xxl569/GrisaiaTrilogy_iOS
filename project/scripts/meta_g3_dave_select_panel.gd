extends Control
class_name MetaG3DaveSelectPanel
## 第三部《灰色的乐园》戴夫冲冲频道原生 720p 选篇面板（dave_select.fes，运行期严格 0 add_child）：
## 1. 承接 Go_DaveSelect (#540=301 + title) -> EndedToDaveSelect；
## 2. 原生 1280×720 画布，加载 sys_daveselect.hg3：底图(0)、前戏开关底框(299)与 2 开关(200/250, 201/251)、
##    8 篇特辑按钮(300..307 / 330..337 / 367)、8 枚已读章标(390..397)、悬停说明图(400..407 / 默认 410)、底部 3 系统键(100..102 / 110..112)；
## 3. 播 31 篇前戏（$999）与 8 篇特辑期间由 Rust 戴夫沙箱硬锁主线存读档与自动存档，退出原子清零回本选篇页。

signal episode_selected(script_name: String, prologue_enabled: bool)
signal prologue_play_requested
signal back_requested
signal title_requested
signal game_end_requested

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const EPISODE_POOL_SIZE := 8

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
var _bg_rect: TextureRect = null
var _switch_bg_rect: TextureRect = null
var _desc_text_rect: TextureRect = null
var _desc_default_tex: Texture2D = null
var _desc_default_pos := Vector2.ZERO
var _desc_default_sz := Vector2.ZERO

var _status_label: Label = null
var _play_prologue_btn: Button = null

var _episode_slots: Array[Dictionary] = [] # 8 篇特辑按钮 + 已读章标 + 悬停说明图缓存
var _switch_slots: Array[Dictionary] = [] # [0]=ON (200/250), [1]=OFF (201/251)
var _sys_slots: Dictionary = {}

var _prologue_enabled: bool = false
var _prologue_seen_count: int = 0
var _prologue_total: int = 31
var _raw_721: int = 0
var _assets_loaded: bool = false
var _runtime_add_child_count: int = 0


func _ready() -> void:
	name = "G3DaveSelectPanel"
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


func _make_slot_button(bname: String, label_txt: String, pos: Vector2, sz: Vector2, font_sz: int = 16) -> Dictionary:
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
	sb.bg_color = Color(0.12, 0.14, 0.24, 0.90)
	sb.border_color = Color(0.84, 0.72, 0.98, 0.78)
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
	lbl.add_theme_color_override("font_outline_color", Color(0.04, 0.05, 0.10, 0.95))
	lbl.add_theme_constant_override("outline_size", 2)
	btn.add_child(lbl)

	return {
		"btn": btn,
		"visual": vis,
		"fallback_panel": fp,
		"label": lbl,
		"tex_n": null,
		"tex_h": null,
		"tex_l": null,
		"hovered": false,
		"has_tex": false,
	}


func _build_ui() -> void:
	var dim := ColorRect.new()
	dim.name = "G3DaveBackdrop"
	dim.color = Color(0.05, 0.05, 0.10, 1.0)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_stage_root = Control.new()
	_stage_root.name = "G3DaveStage720"
	_stage_root.position = Vector2.ZERO
	_stage_root.size = Vector2(1280.0, 720.0)
	_stage_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_stage_root)

	_bg_rect = _make_tex_rect("DaveBg0")
	_stage_root.add_child(_bg_rect)

	_switch_bg_rect = _make_tex_rect("DaveSwitchBg299")
	_stage_root.add_child(_switch_bg_rect)

	# 底部居中信息与 31 篇前戏直达条（避让顶部原盘标题、左下 ON/OFF 开关与右下 3 系统键，0 遮挡）
	var top_bar := Panel.new()
	top_bar.name = "DaveTopInfoBar"
	top_bar.position = Vector2(364.0, 664.0)
	top_bar.size = Vector2(580.0, 40.0)
	top_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var tsb := StyleBoxFlat.new()
	tsb.bg_color = Color(0.06, 0.08, 0.15, 0.86)
	tsb.border_color = Color(0.82, 0.72, 1.0, 0.62)
	tsb.set_border_width_all(1)
	tsb.set_corner_radius_all(6)
	top_bar.add_theme_stylebox_override("panel", tsb)
	_stage_root.add_child(top_bar)

	_status_label = Label.new()
	_status_label.name = "DaveStatusLabel"
	_status_label.position = Vector2(12.0, 6.0)
	_status_label.size = Vector2(362.0, 28.0)
	_status_label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_status_label.clip_text = true
	_status_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_status_label.add_theme_font_override("font", _font)
	_status_label.add_theme_font_size_override("font_size", 14)
	_status_label.add_theme_color_override("font_color", Color(1.0, 0.94, 0.74, 1.0))
	top_bar.add_child(_status_label)

	_play_prologue_btn = Button.new()
	_play_prologue_btn.name = "DavePlayPrologueBtn"
	_play_prologue_btn.text = "▶ 播放随机前戏 (31篇)"
	_play_prologue_btn.position = Vector2(380.0, 5.0)
	_play_prologue_btn.size = Vector2(190.0, 30.0)
	_play_prologue_btn.mouse_filter = Control.MOUSE_FILTER_STOP
	_play_prologue_btn.focus_mode = Control.FOCUS_NONE
	if _font != null:
		_play_prologue_btn.add_theme_font_override("font", _font)
	_play_prologue_btn.add_theme_font_size_override("font_size", 14)
	_play_prologue_btn.add_theme_color_override("font_color", Color(1.0, 0.96, 0.80, 1.0))
	var psb := StyleBoxFlat.new()
	psb.bg_color = Color(0.28, 0.20, 0.48, 0.94)
	psb.border_color = Color(1.0, 0.86, 0.45, 0.90)
	psb.set_border_width_all(1)
	psb.set_corner_radius_all(5)
	_play_prologue_btn.add_theme_stylebox_override("normal", psb)
	_play_prologue_btn.add_theme_stylebox_override("hover", psb)
	_play_prologue_btn.add_theme_stylebox_override("pressed", psb)
	_play_prologue_btn.gui_input.connect(_on_play_prologue_gui_input)
	top_bar.add_child(_play_prologue_btn)

	# 1. 前戏开关 2 按钮（0=ON 200/250，1=OFF 201/251）
	var sw_defs := [
		{"idx": 0, "label": "前戏 ON", "n": 200, "h": 250, "pos": Vector2(40.0, 646.0)},
		{"idx": 1, "label": "前戏 OFF", "n": 201, "h": 251, "pos": Vector2(180.0, 646.0)},
	]
	for sw in sw_defs:
		var sidx: int = int(sw["idx"])
		var slot := _make_slot_button("DavePrologueSwitch_%d" % sidx, str(sw["label"]), sw["pos"], Vector2(126.0, 44.0), 15)
		slot["idx"] = sidx
		slot["entry_n"] = int(sw["n"])
		slot["entry_h"] = int(sw["h"])
		var sbtn: TextureButton = slot["btn"]
		sbtn.gui_input.connect(_on_switch_gui_input.bind(sidx))
		_stage_root.add_child(sbtn)
		_switch_slots.append(slot)

	# 2. 8 篇特辑按钮（300..307 / 330..337 / 367）+ 8 枚已读章标（390..397）
	for i in range(EPISODE_POOL_SIZE):
		var col := i % 4
		var row := int(i / 4)
		var fpos := Vector2(48.0 + float(col) * 304.0, 96.0 + float(row) * 212.0)
		var slot := _make_slot_button("DaveEpBtn_%d" % i, "戴夫特辑 %d" % (i + 1), fpos, Vector2(280.0, 184.0), 17)
		slot["idx"] = i
		slot["script"] = ""
		slot["title"] = ""
		slot["unlocked"] = true
		slot["is_read"] = false
		slot["entry_n"] = 300 + i
		slot["entry_h"] = 330 + i
		slot["entry_l"] = 367 if i == 7 else -1
		slot["read_entry"] = 390 + i
		slot["desc_entry"] = 400 + i
		slot["desc_tex"] = null
		slot["desc_pos"] = Vector2.ZERO
		slot["desc_sz"] = Vector2.ZERO

		var ebtn: TextureButton = slot["btn"]
		ebtn.mouse_entered.connect(_on_ep_hover.bind(i, true))
		ebtn.mouse_exited.connect(_on_ep_hover.bind(i, false))
		ebtn.gui_input.connect(_on_ep_gui_input.bind(i))
		_stage_root.add_child(ebtn)

		var read_icon := _make_tex_rect("DaveReadBadge_%d" % i)
		_stage_root.add_child(read_icon)
		slot["read_icon"] = read_icon
		_episode_slots.append(slot)

	# 3. 悬停说明图（400..407 / 默认 410）
	_desc_text_rect = _make_tex_rect("DaveDescText")
	_stage_root.add_child(_desc_text_rect)

	# 4. 底部 3 系统按钮（100..102 / 110..112）
	for sspec in SYS_BTN_SPECS:
		var sid: String = str(sspec["id"])
		var sslot := _make_slot_button("DaveSysBtn_%s" % sid, str(sspec["label"]), Vector2(float(sspec["fallback_x"]), 654.0), Vector2(154.0, 44.0), 16)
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


func _bind_slot_textures(slot: Dictionary, entry_n: int, entry_h: int, entry_l: int = -1) -> void:
	var rn: Dictionary = _runtime.call("load_ui_hg3_entry", "sys_daveselect", entry_n)
	var rh: Dictionary = _runtime.call("load_ui_hg3_entry", "sys_daveselect", entry_h)
	var rl: Dictionary = _runtime.call("load_ui_hg3_entry", "sys_daveselect", entry_l) if entry_l >= 0 else {}
	var tn: Texture2D = rn.get("texture", null) if bool(rn.get("ok", false)) else null
	var th: Texture2D = rh.get("texture", null) if bool(rh.get("ok", false)) else null
	var tl: Texture2D = rl.get("texture", null) if bool(rl.get("ok", false)) else null
	slot["tex_n"] = tn
	slot["tex_h"] = th if th != null else tn
	slot["tex_l"] = tl if tl != null else tn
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
	_apply_entry_to_rect(_bg_rect, _runtime.call("load_ui_hg3_entry", "sys_daveselect", 0))
	_apply_entry_to_rect(_switch_bg_rect, _runtime.call("load_ui_hg3_entry", "sys_daveselect", 299))

	for sw in _switch_slots:
		_bind_slot_textures(sw, int(sw["entry_n"]), int(sw["entry_h"]))

	for slot in _episode_slots:
		_bind_slot_textures(slot, int(slot["entry_n"]), int(slot["entry_h"]), int(slot["entry_l"]))
		var rread: Dictionary = _runtime.call("load_ui_hg3_entry", "sys_daveselect", int(slot["read_entry"]))
		_apply_entry_to_rect(slot["read_icon"], rread)
		var rdesc: Dictionary = _runtime.call("load_ui_hg3_entry", "sys_daveselect", int(slot["desc_entry"]))
		if bool(rdesc.get("ok", false)):
			var dtex: Texture2D = rdesc.get("texture", null)
			slot["desc_tex"] = dtex
			if dtex != null:
				slot["desc_pos"] = Vector2(float(rdesc.get("offset_x", 0)), float(rdesc.get("offset_y", 0)))
				slot["desc_sz"] = Vector2(float(rdesc.get("width", dtex.get_width())), float(rdesc.get("height", dtex.get_height())))

	var rdef: Dictionary = _runtime.call("load_ui_hg3_entry", "sys_daveselect", 410)
	if bool(rdef.get("ok", false)):
		_desc_default_tex = rdef.get("texture", null)
		if _desc_default_tex != null:
			_desc_default_pos = Vector2(float(rdef.get("offset_x", 0)), float(rdef.get("offset_y", 0)))
			_desc_default_sz = Vector2(float(rdef.get("width", _desc_default_tex.get_width())), float(rdef.get("height", _desc_default_tex.get_height())))

	for sid in _sys_slots.keys():
		var sslot: Dictionary = _sys_slots[sid]
		_bind_slot_textures(sslot, int(sslot["entry_n"]), int(sslot["entry_h"]))


func open_panel() -> void:
	var cat: Dictionary = _runtime.call("get_g3_dave_catalog") if (_runtime != null and _runtime.has_method("get_g3_dave_catalog")) else {}
	_prologue_enabled = bool(cat.get("prologue_enabled", _prologue_enabled))
	_prologue_seen_count = int(cat.get("prologue_seen_count", 0))
	_prologue_total = int(cat.get("prologue_total", 31))
	_raw_721 = int(cat.get("raw_721", 0))
	var eps: Array = cat.get("episodes", [])
	for i in range(mini(eps.size(), _episode_slots.size())):
		if eps[i] is Dictionary:
			var ep: Dictionary = eps[i]
			var slot: Dictionary = _episode_slots[i]
			slot["script"] = str(ep.get("script_name", ""))
			slot["title"] = str(ep.get("title", ""))
			slot["unlocked"] = bool(ep.get("unlocked", true))
			slot["is_read"] = bool(ep.get("is_read", false))
			slot["entry_n"] = int(ep.get("btn_entry_normal", 300 + i))
			slot["entry_h"] = int(ep.get("btn_entry_hover", 330 + i))
			slot["entry_l"] = int(ep.get("btn_entry_locked", -1))
			slot["read_entry"] = int(ep.get("read_badge_entry", 390 + i))
			slot["desc_entry"] = int(ep.get("desc_text_entry", 400 + i))
			(slot["label"] as Label).text = str(slot["title"]) if bool(slot["unlocked"]) else ("🔒 %s" % str(slot["title"]))

	_load_assets_if_needed()
	_refresh_all_visuals()
	_show_desc_for_episode(-1)
	visible = true


func close_panel() -> void:
	visible = false
	release_textures()


func release_textures() -> void:
	_assets_loaded = false
	if _bg_rect != null:
		_bg_rect.texture = null
		_bg_rect.visible = false
	if _switch_bg_rect != null:
		_switch_bg_rect.texture = null
		_switch_bg_rect.visible = false
	if _desc_text_rect != null:
		_desc_text_rect.texture = null
		_desc_text_rect.visible = false
	_desc_default_tex = null
	for sw in _switch_slots:
		(sw["visual"] as TextureRect).texture = null
		sw["tex_n"] = null
		sw["tex_h"] = null
		sw["has_tex"] = false
	for slot in _episode_slots:
		(slot["visual"] as TextureRect).texture = null
		(slot["read_icon"] as TextureRect).texture = null
		(slot["read_icon"] as TextureRect).visible = false
		slot["tex_n"] = null
		slot["tex_h"] = null
		slot["tex_l"] = null
		slot["desc_tex"] = null
		slot["has_tex"] = false
		slot["hovered"] = false
	for sid in _sys_slots.keys():
		var sslot: Dictionary = _sys_slots[sid]
		(sslot["visual"] as TextureRect).texture = null
		sslot["tex_n"] = null
		sslot["tex_h"] = null
		sslot["has_tex"] = false
		sslot["hovered"] = false


func _refresh_all_visuals() -> void:
	var read_cnt := 0
	for i in range(_episode_slots.size()):
		var slot: Dictionary = _episode_slots[i]
		slot["hovered"] = false
		if bool(slot["is_read"]):
			read_cnt += 1
		_refresh_ep_visual(i)
		var r_icon: TextureRect = slot["read_icon"]
		r_icon.visible = bool(slot["is_read"]) and (r_icon.texture != null)

	_refresh_switch_visuals()
	for sid in _sys_slots.keys():
		_sys_slots[sid]["hovered"] = false
		_refresh_sys_visual(sid)

	if _status_label != null:
		_status_label.text = "特辑 %d/8 | 前戏 %d/%d | 前戏开关:%s" % [
			read_cnt,
			_prologue_seen_count,
			_prologue_total,
			"ON" if _prologue_enabled else "OFF",
		]


func _refresh_switch_visuals() -> void:
	# 原盘 dave_select.fes: $999==1 时 btn_switch[0]=active(1), btn_switch[1]=normal(0)
	for i in range(_switch_slots.size()):
		var sw: Dictionary = _switch_slots[i]
		var is_active := (_prologue_enabled and i == 0) or ((not _prologue_enabled) and i == 1)
		var vis: TextureRect = sw["visual"]
		if bool(sw["has_tex"]):
			vis.texture = sw["tex_h"] if is_active else sw["tex_n"]
			vis.visible = true
		else:
			vis.texture = null
			vis.visible = false
			(sw["fallback_panel"] as Control).modulate = Color(1.22, 1.15, 0.80, 1.0) if is_active else Color(0.75, 0.78, 0.86, 0.85)


func _refresh_ep_visual(idx: int) -> void:
	var slot: Dictionary = _episode_slots[idx]
	var vis: TextureRect = slot["visual"]
	var unlocked := bool(slot["unlocked"])
	if bool(slot["has_tex"]):
		if not unlocked:
			vis.texture = slot["tex_l"]
		elif bool(slot["hovered"]):
			vis.texture = slot["tex_h"]
		else:
			vis.texture = slot["tex_n"]
		vis.visible = true
	else:
		vis.texture = null
		vis.visible = false
		var fp: Panel = slot["fallback_panel"]
		if not unlocked:
			fp.modulate = Color(0.55, 0.56, 0.62, 0.85)
		elif bool(slot["hovered"]):
			fp.modulate = Color(1.18, 1.12, 0.88, 1.0)
		else:
			fp.modulate = Color(1.0, 1.0, 1.0, 1.0)


func _show_desc_for_episode(idx: int) -> void:
	if _desc_text_rect == null:
		return
	var tex: Texture2D = _desc_default_tex
	var pos: Vector2 = _desc_default_pos
	var sz: Vector2 = _desc_default_sz
	if idx >= 0 and idx < _episode_slots.size():
		var slot: Dictionary = _episode_slots[idx]
		if bool(slot["unlocked"]) and slot["desc_tex"] != null:
			tex = slot["desc_tex"]
			pos = slot["desc_pos"]
			sz = slot["desc_sz"]
	if tex != null:
		_desc_text_rect.texture = tex
		_desc_text_rect.position = pos
		_desc_text_rect.size = sz
		_desc_text_rect.visible = true
	else:
		_desc_text_rect.texture = null
		_desc_text_rect.visible = false


func _on_ep_hover(idx: int, hovered: bool) -> void:
	if idx < 0 or idx >= _episode_slots.size():
		return
	_episode_slots[idx]["hovered"] = hovered
	_refresh_ep_visual(idx)
	_show_desc_for_episode(idx if hovered else -1)


func _on_ep_gui_input(event: InputEvent, idx: int) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	if idx < 0 or idx >= _episode_slots.size():
		return
	var slot: Dictionary = _episode_slots[idx]
	if not bool(slot["unlocked"]):
		return
	var sname := str(slot["script"])
	if not sname.is_empty():
		episode_selected.emit(sname, _prologue_enabled)


func _on_switch_gui_input(event: InputEvent, sw_idx: int) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	_prologue_enabled = (sw_idx == 0)
	if _runtime != null and _runtime.has_method("set_global_var"):
		_runtime.call("set_global_var", 999, 1 if _prologue_enabled else 0)
	_refresh_all_visuals()


func _on_play_prologue_gui_input(event: InputEvent) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	prologue_play_requested.emit()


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


func get_episode_btn_global_rect(idx: int) -> Rect2:
	if not visible or idx < 0 or idx >= _episode_slots.size():
		return Rect2()
	return (_episode_slots[idx]["btn"] as Control).get_global_rect()


func get_switch_btn_global_rect(sw_idx: int) -> Rect2:
	if not visible or sw_idx < 0 or sw_idx >= _switch_slots.size():
		return Rect2()
	return (_switch_slots[sw_idx]["btn"] as Control).get_global_rect()


func get_play_prologue_btn_global_rect() -> Rect2:
	if not visible or _play_prologue_btn == null:
		return Rect2()
	return _play_prologue_btn.get_global_rect()


func get_sys_btn_global_rect(sid: String) -> Rect2:
	if not visible or not _sys_slots.has(sid):
		return Rect2()
	return (_sys_slots[sid]["btn"] as Control).get_global_rect()


func get_debug_stats() -> Dictionary:
	var tex_cnt := 0
	for slot in _episode_slots:
		if bool(slot["has_tex"]):
			tex_cnt += 1
	return {
		"visible": visible,
		"episode_count": _episode_slots.size(),
		"textured_episodes": tex_cnt,
		"prologue_enabled": _prologue_enabled,
		"prologue_seen_count": _prologue_seen_count,
		"raw_721": _raw_721,
		"stage_size": _stage_root.size if _stage_root != null else Vector2.ZERO,
		"runtime_add_child_count": _runtime_add_child_count,
	}


func _exit_tree() -> void:
	release_textures()
