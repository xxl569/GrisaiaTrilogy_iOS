extends Control
class_name MetaShortStoryPanel
## 第二部《灰色的迷宫》33 篇短篇集选择面板（ShortStorySelect，静态预建 3×11 槽位池，运行期严格 0 add_child）：
## 1. 复刻原盘 ss_select.fes + EVB 汉化 ss_title.hg3（100 张 281×36 贴图：0..32 未读 / 100..132 悬停 / 200..232 已读 / 300 锁定）；
## 2. 精确联动 Rust get_short_stories()：$717(bit 0..30)+$718(bit 0..1) 已读标记 + 4 篇隐藏解锁条件
##    （29,30: $713>=100；31: $714>=100；32: $714>=100 && $711>=100）+ 无损全解锁预览开关；
## 3. 关窗立刻释放全部 33 格贴图引用，严守 iOS 显存预算与 0 RID 泄漏红线。

signal short_story_selected(script_name: String, story_id: int)
signal back_requested
signal title_requested
signal game_end_requested

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const SHORT_STORY_COUNT := 33
const COLS := 3
const ROWS := 11

const SYS_BTN_SPECS := [
	{"id": "back",     "label": "Back / 返回",   "n": 100, "h": 120, "fallback_x": 546.0},
	{"id": "title",    "label": "Title / 标题",  "n": 101, "h": 121, "fallback_x": 700.0},
	{"id": "game_end", "label": "GameEnd / 退出", "n": 102, "h": 122, "fallback_x": 854.0},
]

const LOCK_HINTS := {
	29: "解锁条件：松嶋满 After 通关 ($713 >= 100)",
	30: "解锁条件：松嶋满 After 通关 ($713 >= 100)",
	31: "解锁条件：入巢莳菜 After 通关 ($714 >= 100)",
	32: "解锁条件：入巢莳菜 & 榊由美子 After 双通关 ($714 >= 100 && $711 >= 100)",
}

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _logical_size := Vector2(1024.0, 576.0)

var _stage_root: Control = null
var _bg_layers: Array[TextureRect] = []
var _status_label: Label = null
var _story_slots: Array[Dictionary] = [] # 固定 33 槽
var _sys_slots: Dictionary = {}
var _runtime_add_child_count: int = 0


func _ready() -> void:
	name = "ShortStorySelectPanel"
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
	dim.name = "ShortStoryBackdrop"
	dim.color = Color(0.05, 0.06, 0.11, 1.0)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_stage_root = Control.new()
	_stage_root.name = "ShortStoryStage"
	_stage_root.position = Vector2.ZERO
	_stage_root.size = Vector2(1024.0, 576.0)
	_stage_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_stage_root)

	# 1. 预建 5 层背景（ss_select.hg3 0..4）
	for i in range(5):
		var bg := _make_tex_rect("SsBg_%d" % i)
		_stage_root.add_child(bg)
		_bg_layers.append(bg)

	# 2. 顶部状态栏（已读 / 解锁计数 + 隐藏解锁说明）
	_status_label = Label.new()
	_status_label.name = "SsStatusLabel"
	_status_label.position = Vector2(28.0, 12.0)
	_status_label.size = Vector2(968.0, 26.0)
	_status_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_status_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_status_label.add_theme_font_override("font", _font)
	_status_label.add_theme_font_size_override("font_size", 14)
	_status_label.add_theme_color_override("font_color", Color(1.0, 0.94, 0.72, 0.96))
	_status_label.add_theme_color_override("font_outline_color", Color(0.04, 0.05, 0.09, 0.95))
	_status_label.add_theme_constant_override("outline_size", 3)
	_stage_root.add_child(_status_label)

	# 3. 预建 3 列×11 行 = 33 固定短篇按钮槽（兜底坐标 281×36，打开时同步原盘 ss_select:200..232 精确坐标）
	for i in range(SHORT_STORY_COUNT):
		var col := int(i / ROWS)
		var row := i % ROWS
		var btn := TextureButton.new()
		btn.name = "ShortStoryBtn_%d" % i
		btn.position = Vector2(54.0 + float(col) * 316.0, 56.0 + float(row) * 41.0)
		btn.size = Vector2(281.0, 36.0)
		btn.ignore_texture_size = true
		btn.clip_contents = false
		btn.mouse_filter = Control.MOUSE_FILTER_STOP
		btn.focus_mode = Control.FOCUS_NONE

		var visual := TextureRect.new()
		visual.name = "VisualTex"
		visual.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		visual.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		visual.mouse_filter = Control.MOUSE_FILTER_IGNORE
		visual.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		btn.add_child(visual)

		var fp := Panel.new()
		fp.name = "FallbackPanel"
		fp.mouse_filter = Control.MOUSE_FILTER_IGNORE
		fp.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		var fsb := StyleBoxFlat.new()
		fsb.bg_color = Color(0.10, 0.14, 0.22, 0.88)
		fsb.border_color = Color(0.62, 0.72, 0.88, 0.65)
		fsb.set_border_width_all(1)
		fsb.set_corner_radius_all(4)
		fp.add_theme_stylebox_override("panel", fsb)
		btn.add_child(fp)

		var lbl := Label.new()
		lbl.name = "FallbackLabel"
		lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
		lbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		lbl.clip_text = true
		lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		lbl.position = Vector2(10.0, 0.0)
		lbl.size = Vector2(236.0, 36.0)
		if _font != null:
			lbl.add_theme_font_override("font", _font)
		lbl.add_theme_font_size_override("font_size", 14)
		lbl.add_theme_color_override("font_color", Color(0.96, 0.98, 1.0, 1.0))
		btn.add_child(lbl)

		var read_badge := Label.new()
		read_badge.name = "ReadBadge"
		read_badge.text = "已读"
		read_badge.position = Vector2(242.0, 8.0)
		read_badge.size = Vector2(36.0, 20.0)
		read_badge.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		read_badge.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		read_badge.visible = false
		read_badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			read_badge.add_theme_font_override("font", _font)
		read_badge.add_theme_font_size_override("font_size", 11)
		read_badge.add_theme_color_override("font_color", Color(0.55, 1.0, 0.72, 1.0))
		read_badge.add_theme_color_override("font_outline_color", Color(0.04, 0.08, 0.06, 0.95))
		read_badge.add_theme_constant_override("outline_size", 3)
		btn.add_child(read_badge)

		btn.mouse_entered.connect(_on_story_hover.bind(i, true))
		btn.mouse_exited.connect(_on_story_hover.bind(i, false))
		btn.gui_input.connect(_on_story_gui_input.bind(i))
		_stage_root.add_child(btn)

		_story_slots.append({
			"idx": i,
			"id": i,
			"script_name": "",
			"title": "",
			"unlocked": false,
			"is_read": false,
			"btn": btn,
			"visual": visual,
			"fallback_panel": fp,
			"label": lbl,
			"read_badge": read_badge,
			"tex_normal": null,
			"tex_hover": null,
			"hovered": false,
			"has_tex": false,
		})

	# 4. 底部 3 系统按钮（Back / Title / GameEnd）
	for sspec in SYS_BTN_SPECS:
		var sid: String = str(sspec["id"])
		var sbtn := TextureButton.new()
		sbtn.name = "SsSysBtn_%s" % sid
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


func open_panel() -> void:
	visible = true
	refresh_stories()


func close_panel() -> void:
	visible = false
	release_textures()


func release_textures() -> void:
	for bg in _bg_layers:
		bg.texture = null
		bg.visible = false
	for slot in _story_slots:
		(slot["visual"] as TextureRect).texture = null
		slot["tex_normal"] = null
		slot["tex_hover"] = null
		slot["has_tex"] = false
	for sid in _sys_slots.keys():
		var sslot: Dictionary = _sys_slots[sid]
		(sslot["visual"] as TextureRect).texture = null
		sslot["tex_n"] = null
		sslot["tex_h"] = null
		sslot["has_tex"] = false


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


func refresh_stories() -> void:
	if _runtime == null or not _runtime.has_method("get_short_stories"):
		return
	release_textures()

	var has_ui_loader := _runtime.has_method("load_ui_hg3_entry")
	if has_ui_loader:
		# 1. 背景图层 0..4
		for i in range(_bg_layers.size()):
			_apply_entry_to_rect(_bg_layers[i], _runtime.call("load_ui_hg3_entry", "ss_select", i))
		# 2. 底部 3 系统键
		for sid in _sys_slots.keys():
			var sslot: Dictionary = _sys_slots[sid]
			var rn: Dictionary = _runtime.call("load_ui_hg3_entry", "ss_select", int(sslot["entry_n"]))
			var rh: Dictionary = _runtime.call("load_ui_hg3_entry", "ss_select", int(sslot["entry_h"]))
			var tn: Texture2D = rn.get("texture", null) if bool(rn.get("ok", false)) else null
			var th: Texture2D = rh.get("texture", null) if bool(rh.get("ok", false)) else null
			sslot["tex_n"] = tn
			sslot["tex_h"] = th if th != null else tn
			sslot["has_tex"] = (tn != null)
			sslot["hovered"] = false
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

	# 3. 加载 33 篇短篇数据与 EVB 汉化 ss_title.hg3 贴图
	var stories: Array = _runtime.call("get_short_stories")
	var locked_tex_cache: Texture2D = null
	var unlocked_cnt := 0
	var read_cnt := 0

	for i in range(SHORT_STORY_COUNT):
		var slot: Dictionary = _story_slots[i]
		var btn: TextureButton = slot["btn"]
		slot["hovered"] = false
		if i >= stories.size() or not (stories[i] is Dictionary):
			btn.visible = false
			continue
		var st: Dictionary = stories[i]
		var sid_num := int(st.get("id", i))
		var sc_name := str(st.get("script_name", ""))
		var title := str(st.get("title", sc_name))
		var unlocked := bool(st.get("unlocked", false))
		var is_read := bool(st.get("is_read", false))
		var asset := str(st.get("btn_hg3_asset", "ss_title"))
		var eid_n := int(st.get("btn_entry_normal", i))
		var eid_h := int(st.get("btn_entry_hover", 100 + i))
		var eid_r := int(st.get("btn_entry_read", 200 + i))
		var eid_l := int(st.get("btn_entry_locked", 300))

		if unlocked:
			unlocked_cnt += 1
		if is_read:
			read_cnt += 1

		slot["id"] = sid_num
		slot["script_name"] = sc_name
		slot["title"] = title
		slot["unlocked"] = unlocked
		slot["is_read"] = is_read
		btn.visible = true
		btn.disabled = not unlocked
		btn.tooltip_text = title if unlocked else str(LOCK_HINTS.get(sid_num, "尚未解锁"))

		# 尝试对齐原盘 ss_select:200+i 的精确锚点坐标
		if has_ui_loader:
			var pos_res: Dictionary = _runtime.call("load_ui_hg3_entry", "ss_select", 200 + i)
			if bool(pos_res.get("ok", false)):
				var px := float(pos_res.get("offset_x", btn.position.x))
				var py := float(pos_res.get("offset_y", btn.position.y))
				var pw := maxf(float(pos_res.get("width", 281)), 120.0)
				var ph := maxf(float(pos_res.get("height", 36)), 24.0)
				btn.position = Vector2(px, py)
				btn.size = Vector2(pw, ph)

		var tn: Texture2D = null
		var th: Texture2D = null
		if has_ui_loader and not asset.is_empty():
			if unlocked:
				var target_eid := eid_r if is_read else eid_n
				var rn: Dictionary = _runtime.call("load_ui_hg3_entry", asset, target_eid)
				if bool(rn.get("ok", false)):
					tn = rn.get("texture", null)
				var rh: Dictionary = _runtime.call("load_ui_hg3_entry", asset, eid_h)
				if bool(rh.get("ok", false)):
					th = rh.get("texture", null)
			else:
				if locked_tex_cache == null:
					var rl: Dictionary = _runtime.call("load_ui_hg3_entry", asset, eid_l)
					if bool(rl.get("ok", false)):
						locked_tex_cache = rl.get("texture", null)
				tn = locked_tex_cache
				th = locked_tex_cache

		slot["tex_normal"] = tn
		slot["tex_hover"] = th if th != null else tn
		slot["has_tex"] = (tn != null)

		var read_badge: Label = slot["read_badge"]
		read_badge.visible = unlocked and is_read
		if tn != null:
			(slot["fallback_panel"] as Control).visible = false
			(slot["label"] as Control).visible = false
		else:
			(slot["fallback_panel"] as Control).visible = true
			(slot["label"] as Control).visible = true
			(slot["label"] as Label).text = ("%02d. %s" % [i + 1, title]) if unlocked else ("%02d. 🔒 未解锁" % (i + 1))

		_refresh_story_visual(i)

	var prefs: Dictionary = _runtime.call("get_preferences") if _runtime.has_method("get_preferences") else {}
	var preview := bool(prefs.get("preview_unlock_all", false))
	var tag := "【全解锁预览已开启】" if preview else ""
	_status_label.text = "%s短篇集：已读 %d / %d  |  已解锁 %d / %d" % [tag, read_cnt, SHORT_STORY_COUNT, unlocked_cnt, SHORT_STORY_COUNT]


func _on_story_hover(idx: int, hovered: bool) -> void:
	if idx < 0 or idx >= _story_slots.size():
		return
	_story_slots[idx]["hovered"] = hovered
	_refresh_story_visual(idx)


func _refresh_story_visual(idx: int) -> void:
	var slot: Dictionary = _story_slots[idx]
	var vis: TextureRect = slot["visual"]
	var unlocked := bool(slot["unlocked"])
	if bool(slot["has_tex"]):
		vis.texture = slot["tex_hover"] if (unlocked and bool(slot["hovered"])) else slot["tex_normal"]
		vis.modulate = Color(1.0, 1.0, 1.0, 1.0) if unlocked else Color(0.68, 0.72, 0.80, 0.85)
		vis.visible = true
	else:
		vis.texture = null
		vis.visible = false
		var fp: Panel = slot["fallback_panel"]
		fp.modulate = Color(1.15, 1.12, 0.92, 1.0) if (unlocked and bool(slot["hovered"])) else (Color(1.0, 1.0, 1.0, 1.0) if unlocked else Color(0.65, 0.68, 0.76, 0.78))


func _on_story_gui_input(event: InputEvent, idx: int) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	if idx < 0 or idx >= _story_slots.size():
		return
	var slot: Dictionary = _story_slots[idx]
	if not bool(slot["unlocked"]):
		return
	var sc_name: String = str(slot["script_name"])
	if not sc_name.is_empty():
		short_story_selected.emit(sc_name, int(slot["id"]))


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


func get_story_button_global_rect(idx: int) -> Rect2:
	if not visible or idx < 0 or idx >= _story_slots.size():
		return Rect2()
	return (_story_slots[idx]["btn"] as Control).get_global_rect()


func get_sys_btn_global_rect(sid: String) -> Rect2:
	if not visible or not _sys_slots.has(sid):
		return Rect2()
	return (_sys_slots[sid]["btn"] as Control).get_global_rect()


func get_debug_stats() -> Dictionary:
	var unlocked_cnt := 0
	var read_cnt := 0
	var tex_cnt := 0
	for slot in _story_slots:
		if bool(slot["unlocked"]):
			unlocked_cnt += 1
		if bool(slot["is_read"]):
			read_cnt += 1
		if bool(slot["has_tex"]):
			tex_cnt += 1
	return {
		"visible": visible,
		"total_stories": _story_slots.size(),
		"unlocked_count": unlocked_cnt,
		"read_count": read_cnt,
		"textured_stories": tex_cnt,
		"runtime_add_child_count": _runtime_add_child_count,
	}


func _exit_tree() -> void:
	release_textures()
